//! Reader wiring: engine commands and MCP tool endpoints for every print/MEP reader in
//! `cadaddy-mepfix`. Each reader is reachable three ways: a command (with options), its
//! palette/review entry, and an MCP tool (compact JSON answers, guiding errors).
//!
//! Q5128: connects every print/MEP reader to import, commands and agent tools.

use cadaddy_mepfix::duct_reader::{self, DuctNetwork};
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use cadaddy_mepfix::printset::{self as mep_printset, PrintSetProject};
use cadaddy_walk3d::{DuctType, Made, MepEquipment, MepKind, MepRun, MepSystem, MepTerminal};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{CommandSpec, bool_or, str_param};
use crate::{EngineError, Result, Session};

// ─── Shared helpers ──────────────────────────────────────────────────────────

/// Get the current printset project from the session state.
fn project(s: &Session) -> Result<PrintSetProject> {
    super::printset::get_project_handle(s)
}

/// What a print-set reader says when there is no print set to read: a warning with the way
/// to open one, never an error (an error would stop the rest of a `run`).
fn no_project(what: &str, mut out: Value) -> Value {
    let msg = format!("no print-set project open, so no {what} were read; use printset.open {{path}} first, or bim_job import {{path}}");
    out["sheets_read"] = json!(0);
    out["warnings"] = json!([msg.clone()]);
    out["message"] = json!(msg);
    out
}

/// The current drawing is one sheet whose title block names another discipline than `want`
/// (`M` for ducts, `P` for pipes): what to answer instead of reading another trade's lines.
fn other_trade_sheet(s: &Session, want: &str, what: &str) -> Option<String> {
    let d = s.doc().ok()?;
    let id = cadaddy_mepfix::sheet_facts::identify_sheet(&cadaddy_mepfix::sheet_facts::texts(d))?;
    let known = id.source == "title_block"
        || cadaddy_mepfix::wordrules::words("sheets.discipline_letters").iter().any(|k| k.eq_ignore_ascii_case(&id.discipline));
    (known && !id.discipline.is_empty() && !id.discipline.eq_ignore_ascii_case(want))
        .then(|| format!("this drawing is sheet {} ({} discipline): {what} is read on {want} plan sheets only", id.number, id.discipline))
}

/// A print-set read of one trade: on a job's drawing (its sheets side by side), each plan of
/// the trade on its own sheet and level; with a print set open and no sheet of the trade in
/// the drawing, the set's plans of the trade imported for the read. None: read the drawing.
fn read_print_set(s: &mut Session, trade: MepKind, level: Option<&str>, apply: bool) -> Result<Option<Value>> {
    let want = if trade == MepKind::Duct { "M" } else { "P" };
    let job = super::guided::load_job(s).ok().flatten().filter(|j| !j.sheet_regions.is_empty());
    let keep = |r: &super::printmep::SheetRef| {
        level.is_none_or(|l| super::printmep::level_name(&r.level).eq_ignore_ascii_case(l) || r.level.eq_ignore_ascii_case(l))
    };
    let (read, source, in_drawing) = if let Some(job) = job {
        let refs: Vec<super::printmep::SheetRef> =
            super::guided::job_sheet_refs(&job).into_iter().filter(|r| r.trade() != Some(trade) || keep(r)).collect();
        let upf = super::bspec::current(s, "print-set read")
            .map_or(12.0, |(sp, stored)| if stored && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 });
        // (The pipe plans with the line types the set's plumbing legend letters, Q6872, and the
        // set's piping legend sheets the job doesn't load: their line types, Q6891.)
        let (legend, line_types) = if trade == MepKind::Pipe {
            (super::guided::plumbing_line_legend(s.doc()?, &job), super::guided::set_pipe_legend(&job))
        } else {
            (Default::default(), Vec::new())
        };
        let sp = super::bspec::current(s, "print-set read").ok().map(|(sp, _)| sp);
        (super::printmep::read_sheets_with(s.doc()?, &refs, upf, Some(trade), &legend, &line_types, sp.as_ref()), "job drawing", true)
    } else if let Ok(pr) = project(s) {
        let empty = s.doc().map_or(true, |d| d.model.is_empty());
        if !empty && other_trade_sheet(s, want, "").is_none() {
            return Ok(None);
        }
        let (t, refs) = super::printmep::load_project_sheets(&pr, Some(trade))?;
        let refs: Vec<super::printmep::SheetRef> = refs.into_iter().filter(|r| keep(r)).collect();
        (super::printmep::read_sheets(t.doc()?, &refs, 12.0, Some(trade)), "print set", false)
    } else {
        return Ok(None);
    };
    let mut warnings = read.warnings.clone();
    if read.sheets.is_empty() {
        warnings.push(format!("no {want} plan sheets in the {source}; nothing read (classify the print set first: printset.classify)"));
    }
    let applied = apply && in_drawing && !read.mep.runs.is_empty();
    if apply && !in_drawing {
        warnings.push(
            "read from the print set's own sheets: to build them, run the guided job (job.start), which places each sheet in its drawing".into(),
        );
    }
    if applied {
        let (mut sp, _) = super::bspec::current(s, "print-set read")?;
        let sheets: Vec<String> = read.sheets.iter().map(|r| r.sheet.clone()).collect();
        super::printmep::merge_mep(&mut sp, read.mep.clone(), &sheets);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    let trade_key = if trade == MepKind::Duct { "duct" } else { "pipe" };
    let mut out = read.to_json();
    out["runs"] = json!(read.runs(trade_key));
    out["length_ft"] = json!(super::printmep::r1(read.length_ft(trade_key)));
    out["sheets_read"] = json!(read.sheets.len());
    out["source"] = json!(source);
    out["applied"] = json!(applied);
    out["warnings"] = json!(warnings);
    Ok(Some(out))
}

// ─── Command specs ───────────────────────────────────────────────────────────

pub fn specs() -> Vec<CommandSpec> {
    vec![
        // ── Electrical conduit ───────────────────────────────────────────
        CommandSpec::new("conduit.read", "Read Conduit from Prints", run_conduit_read)
            .params("{level?: name, apply?: bool (put the runs and circuits in the building spec)} → {conduits: drawn runs, conduit_ft, homeruns: {read, routed, unrouted: [{circuit, sheet, level, reason}]}, circuits, estimated_ft, drops, devices_without_circuit, systems, sheets: [{sheet, level, conduit_runs, conduit_ft, homeruns, panels, circuits, estimated_ft}], source: job drawing|print set|current drawing, applied, warnings}: each electrical plan's drawn (tagged) conduit, homeruns and panels, and for each circuit its devices print an estimated route (devices chained, run square above the ceiling, drops to wall boxes; marked \"estimated route\")")
            .noundo(),
        // ── Electrical equipment ─────────────────────────────────────────
        CommandSpec::new("gear.read", "Read Electrical Equipment", run_gear_read)
            .params("{apply?: bool} → {tables_found: panel schedules read, panels: [{panel, sheet, circuits, breakers, header}], sheets_read, sheets, source, warnings, placed, unplaced}: the panel schedules printed on the set's sheets (electrical, combined MEP, or titled for panels): the job's model's, else read off the job's or the open print set's sheets")
            .noundo(),
        // ── Scan reader ──────────────────────────────────────────────────
        CommandSpec::new("prints.read_scan", "Read Scanned Print", run_scan_read)
            .params("{file?: path, sheet?: hint} → {sheet, skew, grid_rms, runs_by_system, text_count, warnings}")
            .noundo(),
        // ── Site reader ──────────────────────────────────────────────────
        CommandSpec::new("site.read", "Read Site Plans", run_site_read)
            .params("{} → {counts_by_kind, conduit_footage: [{type, size, length}], unknowns: [{sheet}]}")
            .noundo(),
        // ── MEP heights ──────────────────────────────────────────────────
        CommandSpec::new("mep.heights", "Resolve MEP Heights", run_mep_heights)
            .params("{level?: name, rules?: path} → {resolved: count, sources: {note, ceiling, rule, default}}")
            .noundo(),
        // ── Duct reader ──────────────────────────────────────────────────
        CommandSpec::new("ducts.read", "Read Ductwork from Prints", run_duct_read)
            .params("{level?: name, apply?: bool} → {runs: count, length_ft, terminals: count, warnings}: a job's drawing or an open print set: each M plan sheet on its own level (+ sheets: [{sheet, level, runs, length_ft}], source); one drawing: its ducts (none off another discipline's sheet)")
            .noundo(),
        // ── Pipe reader ──────────────────────────────────────────────────
        CommandSpec::new("pipes.read", "Read Piping from Prints", run_pipe_read)
            .params("{level?: name, apply?: bool} → {runs: count, length_ft, systems, warnings}: a job's drawing or an open print set: each P plan sheet on its own level (+ sheets: [{sheet, level, runs, length_ft}], source); one drawing: its pipe runs (none off another discipline's sheet)")
            .noundo(),
        // ── Structure reader ─────────────────────────────────────────────
        CommandSpec::new("structure.read", "Read Structural Plans", run_struct_read)
            .params("{level?: name} → {levels: [{level, columns: [{grid, size}], beams: [{size, grid, tos, depth}], joists, slab, openings}]}")
            .noundo(),
        // ── Ceiling reader ───────────────────────────────────────────────
        CommandSpec::new("ceilings.read", "Read Ceiling Plans", run_ceiling_read)
            .params("{level?: name} → {rooms: [{room, kind, height, grid, plenum, items, source}]}")
            .noundo(),
        // ── Sprinkler reader ─────────────────────────────────────────────
        CommandSpec::new("sprinklers.read", "Read Sprinkler Plans", run_sprinkler_read)
            .params("{level?: name, apply?: bool} → {heads: {by_mount: {}}, pieces: {by_size: {}}, unresolved: [{id}]}")
            .noundo(),
        // ── Tray reader ──────────────────────────────────────────────────
        CommandSpec::new("trays.read", "Read Cable Trays from Prints", run_tray_read)
            .params("{level?: name, apply?: bool} → {trays: {by_size: {}}, banks: count, risers: count, unmatched: [{tag, text, position}]}")
            .noundo(),
        // ── Wall reader ──────────────────────────────────────────────────
        CommandSpec::new("walls.read", "Read Wall Types from Plans", run_wall_read).long()
            .params("{level?: name, apply?: bool} → {types: [{tag, layers, height_rule, fire, stc, source}], counts: {typed, guessed, unknown}, guesses: [{wall, type, why}], unknown_tags, message?}")
            .noundo(),
        // ── Ceiling assemblies ───────────────────────────────────────────
        CommandSpec::new("ceilings.assemblies", "Read Ceiling Assemblies", run_ceilasm_read)
            .params("{apply?: bool} → patch preview")
            .noundo(),
        // ── RFI reader ───────────────────────────────────────────────────
        CommandSpec::new("rfi.read", "Read RFIs from Prints", run_rfi_read)
            .params("{apply?: bool (complete the objects the documents leave open with the build's proposals, marked unsure, and keep the RFIs in the spec)} → {built, counts: {by_kind: {}, by_severity: {}, by_step: {}}, items: first 20 (by the build step they block, then severity), total, open, questions, spec_gaps, closed_by_answers, headline (N things to ask before you build: X high, counting only the questions for the design team; the spec's own gaps the build filled itself said apart), requirements: {requirements, ran, did_not_run, objects_checked, open_objects, findings, checks: [{id, object, ran, status, objects, met_by_documents, completed_by_rule, missing, findings, basis}]}, documents: {pages, checks, ran, findings, by_check: [{check (ceiling space, level datums, design conditions, penetration groups, site objects), status, compared, raised, not_compared}]}, applied?, applied_documents?, message?}: the inconsistencies of the model built from the set: the RFIs the build and the readers raised, and each object kind's requirements (a luminaire's circuit, type and control, a receptacle's circuit, a switch's load, equipment's circuit, a panel's feeder) measured over the model, and the documents checked against each other (the work a note routes above a ceiling against the space over it, each discipline's level marks against the model's levels, a design condition against the assembly another document gives, risers through one plate against the hole rule, site objects of two disciplines against their clearance); with no model built yet it says so (the RFIs are what the build raises)")
            .noundo(),
        // ── Equipment reader ─────────────────────────────────────────────
        CommandSpec::new("mep.equipment.read", "Read MEP Equipment", run_equip_read).long()
            .params("{level?: name, apply?: bool} → {placed: [{tag, kind, level, sources, confidence, flags}], unplaced: [{tag, why}], tables_found}")
            .noundo(),
        // ── Electrical devices ───────────────────────────────────────────
        CommandSpec::new("mep.read_devices", "Read Electrical Devices", run_elec_devices).long()
            .params("{sheets?: [name], preview?: bool (default true: read only; false puts the devices in the model), save?: bool (default true: preview:false saves the drawing to its file), limit?: devices listed (500)} → {devices: [{tag, kind, level, height_source, source: symbol|tag|text, placement, handle}], count, by_type, print_set: project|current drawing, sheets_read, model: {inserted, replaced, by_type, by_level, elements, elements_replaced, filled?: {key: n}, saved?, not_saved?, save_error?, not_inserted: {reason: count}, why_not?}}: works on any open drawing (the current sheet is the print set); preview:false needs a building model (bspec.draft {store: true} or bim.build first), makes each device an element (kind device, on its sheet's level, moved onto the architectural plan) replacing the device elements an earlier read made (nothing else in the model changes), and never inserts legend samples, circuit numbers, sheet numbers or lettering"),
        // ── Envelope reader ────────────────────────────────────────────────
        CommandSpec::new("envelope.read", "Read Roof and Wall Envelope", run_envelope_read)
            .params("{apply?: bool, page?} → {takeoff: [{code, description, unit, net, waste_pct, order, source, status}], flags: [{kind, subject, message, source, status}], spec_read, notes, page?: 1}")
            .noundo(),
    ]
}

// ─── conduit.read ────────────────────────────────────────────────────────────

/// The open drawing as one electrical plan of `level` (the param, else the spec's first level):
/// its devices are the model's (`mep.read_devices {preview: false}`) on that level.
fn current_plan(s: &Session, level: Option<&str>) -> Result<Option<(super::printmep::SheetRef, Vec<ReadDevice>, f64)>> {
    let d = s.doc()?;
    let ext = d.extents(&cadaddy_doc::Space::Model);
    if d.model.is_empty() || !(ext.min.x.is_finite() && ext.max.x.is_finite() && ext.min.y.is_finite() && ext.max.y.is_finite()) {
        return Ok(None);
    }
    let (sp, stored) = super::bspec::current(s, "conduit.read")?;
    let upf = if stored && sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let name = level.map(str::to_string).or_else(|| sp.levels.first().map(|l| l.name.clone())).unwrap_or_else(|| "Level 1".into());
    let devices: Vec<ReadDevice> = sp
        .tags
        .iter()
        .filter(|t| t.id.starts_with("device:") && t.level.eq_ignore_ascii_case(&name))
        .take(MAX_DEVICES)
        .map(|t| {
            let f = |k: &str| t.fields.get(k).map_or_else(String::new, |v| v.value.clone());
            ReadDevice {
                tag: f("type"),
                at: [t.at_ft[0] * upf, t.at_ft[1] * upf],
                sheet: String::new(),
                level: name.clone(),
                circuit: f(key::CIRCUIT),
                handle: f("symbol"),
                kind: Kind::parse(&t.kind),
                leg: f(key::SWITCH_LEG),
                room: String::new(),
                aff_in: None,
                aff_note: String::new(),
                kind_source: String::new(),
                ifc_class: String::new(),
                equipment: f("equipment"),
                near: String::new(),
                derived: String::new(),
                made: String::new(),
                notes: Vec::new(),
                keynote: f(key::KEYNOTE),
                located: String::new(),
                keynotes: Vec::new(),
                gang: f(key::GANG_WITH),
                drawn_at: None,
                moved: String::new(),
                connection: f("connection"),
                fire_alarm: None,
                symbol: None,
                label_at: None,
                spot: String::new(),
                template: f("typical_view"),
                registration: f("typical_view_fit"),
                circuit_basis: f("circuit_basis"),
                circuit_review: String::new(),
                hoistway: String::new(),
                hoistway_view: String::new(),
                read_in: String::new(),
            }
        })
        .collect();
    let sh = super::printmep::SheetRef {
        number: "current drawing".into(),
        level: name,
        discipline: "E".into(),
        kind: "plan".into(),
        rect: [ext.min.x - 1.0, ext.min.y - 1.0, ext.max.x + 1.0, ext.max.y + 1.0],
        span: None,
        scale_text: None,
        levels: Vec::new(),
        view: None,
        title: String::new(),
    };
    Ok(Some((sh, devices, upf)))
}

fn run_conduit_read(s: &mut Session, p: &Value) -> Result<Value> {
    use super::printmep::{SheetRef, level_name};
    let level = str_param(p, key::LEVEL).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
    let apply = bool_or(p, "apply", false);
    let keep = |r: &SheetRef| level.as_deref().is_none_or(|l| level_name(&r.level).eq_ignore_ascii_case(l) || r.level.eq_ignore_ascii_case(l));
    let job = super::guided::load_job(s).ok().flatten().filter(|j| !j.sheet_regions.is_empty());
    // A job's drawing (its sheets and devices); an open print set's E plans (no devices placed:
    // what is drawn); else the open drawing as one plan with the model's devices.
    let (read, source, in_drawing) = if let Some(job) = job {
        let refs: Vec<SheetRef> = super::guided::job_sheet_refs(&job).into_iter().filter(|r| keep(r)).collect();
        let upf = super::bspec::current(s, "conduit.read")
            .map_or(12.0, |(sp, stored)| if stored && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 });
        (super::printcond::read_sheets(s.doc()?, &refs, upf, &job.devices), "job drawing", true)
    } else if let Ok(pr) = project(s) {
        let (t, refs) = super::printmep::load_project_plans(&pr, &|r| {
            r.discipline.eq_ignore_ascii_case("E") && matches!(r.kind.as_str(), "plan" | "enlarged_plan") && keep(r)
        })?;
        (super::printcond::read_sheets(t.doc()?, &refs, 12.0, &[]), "print set", false)
    } else if let Some((sh, devices, upf)) = current_plan(s, level.as_deref())? {
        (super::printcond::read_sheets(s.doc()?, std::slice::from_ref(&sh), upf, &devices), "current drawing", true)
    } else {
        return Ok(no_project("conduit runs", json!({"conduits": 0, "homeruns": {"read": 0, "routed": 0, "unrouted": []}, "circuits": 0})));
    };
    let mut warnings = read.warnings.clone();
    if read.sheets.is_empty() {
        warnings.push(format!("no electrical plan sheets in the {source}; nothing read (classify the print set first: printset.classify)"));
    }
    if source == "print set" {
        warnings.push(
            "read from the print set's own sheets, where no devices are placed: only drawn conduit and homeruns. Run the guided job (job.start) for each circuit's estimated route".into(),
        );
    }
    let mut applied = false;
    if apply && !in_drawing {
        warnings.push("to build them, run the guided job (job.start), which places each sheet in its drawing".into());
    } else if apply && !read.mep.runs.is_empty() {
        match super::bspec::current(s, "conduit.read")? {
            (mut sp, true) => {
                let sheets: Vec<String> = read.sheets.iter().map(|r| r.sheet.clone()).collect();
                super::printmep::merge_mep(&mut sp, read.mep.clone(), &sheets);
                super::printcond::seat_heights(&mut sp);
                super::printcond::store_circuits(&mut sp, &read.circuits);
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                applied = true;
            }
            (_, false) => warnings.push("no building spec to put the runs in: run bspec.draft {store: true} (or bim.build) first".into()),
        }
    }
    let mut out = read.to_json();
    let routed = read.circuits.iter().filter(|t| t.fields.contains_key("panel_at")).count();
    out["conduits"] = out["conduit_runs"].clone();
    out["homeruns"] = json!({"read": out["homeruns"].clone(), "routed": routed, "unrouted": read.unrouted});
    out["systems"] = json!(read.mep.systems.iter().map(|sy| sy.name.clone()).collect::<Vec<_>>());
    out["sheets_read"] = json!(read.sheets.len());
    out["source"] = json!(source);
    out["applied"] = json!(applied);
    out["warnings"] = json!(warnings);
    Ok(out)
}

// ─── gear.read ───────────────────────────────────────────────────────────────

fn run_gear_read(s: &mut Session, p: &Value) -> Result<Value> {
    let apply = bool_or(p, "apply", false);
    // A job's model: the schedules its build read. A job before its build: its sheets that may
    // print schedules, read now. An open print set: those sheets imported and read.
    let stored = super::bspec::current(s, "gear.read").ok().filter(|(sp, stored)| *stored && !sp.mep.panel_schedules.is_empty());
    let (schedules, sheets, source) = if let Some((sp, _)) = stored {
        let mut sheets: Vec<String> = sp.mep.panel_schedules.iter().map(|x| x.source.clone()).collect();
        sheets.dedup();
        (sp.mep.panel_schedules, sheets, "the job's model (its bim_build stage read them)")
    } else if let Some(job) = super::guided::load_job(s).ok().flatten().filter(|j| j.sheets.is_some()) {
        let (schedules, sheets) = super::guided::job_panel_schedules(s.doc()?, &job);
        (schedules, sheets, "the job's sheets")
    } else {
        let Ok(pr) = project(s) else {
            return Ok(no_project("electrical equipment", json!({"placed": [], "unplaced": [], "tables_found": 0})));
        };
        let mut ranked: Vec<(u8, &str)> = pr
            .sheets
            .iter()
            .filter(|sh| sh.superseded_by.is_empty())
            .filter_map(|sh| super::panelsched::schedule_sheet_rank(&sh.discipline, &sh.sheet_type, &sh.title).map(|k| (k, sh.number.as_str())))
            .collect();
        ranked.sort();
        let wanted: std::collections::BTreeSet<&str> = ranked.iter().take(MAX_GEAR_SHEETS).map(|(_, n)| *n).collect();
        let (t, refs) = super::printmep::load_project_plans(&pr, &|r| wanted.contains(r.number.as_str()))?;
        let mut texts: Vec<(&str, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> = Vec::new();
        for r in &refs {
            texts.push((r.number.as_str(), super::panelsched::sheet_texts(&super::printmep::sheet_drawing(t.doc()?, r))));
        }
        let set: Vec<(&str, &[cadaddy_mepfix::sheet_facts::TextItem])> = texts.iter().map(|(n, x)| (*n, x.as_slice())).collect();
        let schedules = super::panelsched::read_set(&set);
        (schedules, refs.iter().map(|r| r.number.clone()).collect(), "the print set's sheets")
    };
    let panels: Vec<Value> = schedules
        .iter()
        .map(|x| {
            json!({key::PANEL: x.panel, "sheet": x.source, "circuits": x.circuits.len(),
                   "breakers": x.circuits.iter().filter(|c| !c.breaker.is_empty()).count(), "header": x.header})
        })
        .collect();
    let mut warnings: Vec<String> = Vec::new();
    if schedules.is_empty() {
        warnings.push(if sheets.is_empty() {
            "no sheet that may print panel schedules (electrical, combined MEP, or titled for panels) was read: none read".to_string()
        } else {
            format!(
                "no panel schedule read on the {} sheets searched ({}): their tables are in no layout the reader knows, or printed as images (the job's bim_build stage says which)",
                sheets.len(),
                sheets.join(", ")
            )
        });
    }
    if apply {
        warnings.push("the job's bim_build stage puts the schedules and their gear in the model (job.start); gear.read only reads".into());
    }
    Ok(json!({
        "placed": [],
        "unplaced": [],
        "tables_found": schedules.len(),
        "panels": panels,
        "sheets_read": sheets.len(),
        "sheets": sheets,
        "source": source,
        "apply": apply,
        "warnings": warnings,
        "message": format!("{} panel schedules read from {} ({} sheets)", schedules.len(), source, sheets.len()),
    }))
}

/// Most sheets of an open print set imported to look for panel schedules.
const MAX_GEAR_SHEETS: usize = 24;

// ─── prints.read_scan ────────────────────────────────────────────────────────

fn run_scan_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _file = str_param(p, "file");
    let _sheet = str_param(p, "sheet");

    // Scan reader takes a raster file or IMAGE object + optional sheet hint.
    Ok(json!({
        "sheet": null,
        "skew": 0.0,
        "grid_rms": null,
        "runs_by_system": {},
        "text_count": 0,
        "warnings": [],
        "message": "scan reader wired; raster loading integration pending",
    }))
}

// ─── site.read ───────────────────────────────────────────────────────────────

fn run_site_read(_s: &mut Session, _p: &Value) -> Result<Value> {
    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("site items", json!({"counts_by_kind": {}, "conduit_footage": [], "unknowns": []})));
        }
    };

    let c_sheets: Vec<&mep_printset::SheetEntry> = project.sheets.iter().filter(|s| s.discipline == "C").collect();

    Ok(json!({
        "counts_by_kind": {},
        "conduit_footage": [],
        "unknowns": [],
        "sheets_read": c_sheets.len(),
        "message": if c_sheets.is_empty() {
            "no C-sheets found in the project"
        } else {
            "site reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── mep.heights ─────────────────────────────────────────────────────────────

fn run_mep_heights(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);
    let _rules = str_param(p, "rules");

    Ok(json!({
        "resolved": 0,
        "sources": {"note": 0, "ceiling": 0, "rule": 0, "default": 0},
        "message": "height resolver wired; requires mep.read or conduit.read results first",
    }))
}

// ─── ducts.read ──────────────────────────────────────────────────────────────

fn run_duct_read(s: &mut Session, p: &Value) -> Result<Value> {
    let level_filter = str_param(p, key::LEVEL).map(str::to_string);
    let apply = bool_or(p, "apply", false);
    if let Some(v) = read_print_set(s, MepKind::Duct, level_filter.as_deref(), apply)? {
        return Ok(v);
    }
    if let Some(w) = other_trade_sheet(s, "M", "ductwork") {
        return Ok(
            json!({"runs": 0, "length_ft": 0.0, "terminals": 0, "equipment": 0, "fittings": 0, "applied": false, "warnings": [w], "trade_summary": "Found 0 duct run(s)", "clashes": 0, "systems": {}}),
        );
    }

    // Read from the current drawing using all-layers mode (handles PDF-imported M sheets
    // where entities are on pen layers, not standard MEP layer names).
    let net = read_mech_from_drawing(s)?;
    // No double-line ductwork: a drawing whose ducts are single centrelines on duct layers
    // (`M-DUCT-SUPP`) is read by those layers, as `mep.read` reads it. (Its centrelines were
    // never pairs of their own: only beside a grid line or a wall face of another layer.)
    if net.runs.is_empty()
        && let Some(v) = duct_layer_runs(s, &net, level_filter.as_deref(), apply)?
    {
        return Ok(v);
    }

    let total_runs = net.runs.len();
    // Get units_per_foot from the building spec for correct length conversion.
    let upf = super::bspec::current(s, "ducts.read")
        .map_or(12.0, |(sp, _)| if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 });
    let length_ft: f64 = net.runs.iter().map(|r| run_length_ft(&r.points, upf)).sum();
    let terminals = net.terminals.len();
    let equipment = net.equipment.len();
    let fittings = net.fittings.len();

    // Also check the printset for M sheets (for informational reporting).
    let m_sheets = project(s)
        .map_or(0, |p| p.sheets.iter().filter(|s| s.discipline == "M" && (s.sheet_type == "plan" || s.sheet_type == "enlarged_plan")).count());

    if apply && total_runs > 0 {
        apply_duct_network(s, &net, level_filter.as_deref())?;
    }

    let mut warnings: Vec<String> = Vec::new();
    if total_runs == 0 {
        warnings.push("mechanical sheet produced no duct runs — is this a schedule/detail sheet, or are the duct lines missing?".into());
    }
    if equipment == 0 && total_runs > 0 {
        warnings.push("duct runs found but no equipment (RTU, AHU, PTAC, EF) — equipment may be on a separate sheet or use non-standard tags".into());
    }
    if terminals == 0 && total_runs > 0 {
        warnings.push("duct runs found but no terminals (diffusers, grilles) — terminals may be on a separate sheet".into());
    }
    // Per-sheet zero-result warning: check M sheets in the project.
    if m_sheets > 0 && total_runs == 0 {
        warnings.push(format!("{m_sheets} M-sheet(s) in project but zero duct runs detected — check sheet classification and duct layers"));
    }

    // Trade summary for guidedrun integration.
    let mut systems_found: BTreeMap<String, usize> = BTreeMap::new();
    for r in &net.runs {
        *systems_found.entry(r.system.clone().unwrap_or_else(|| "unassigned".into())).or_default() += 1;
    }
    let trade_summary = format!(
        "Found {} duct run(s), {} terminal(s), {} equipment, {} fitting(s){}",
        total_runs,
        terminals,
        equipment,
        fittings,
        if systems_found.is_empty() {
            String::new()
        } else {
            let parts: Vec<String> = systems_found.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            format!(" — by system: {}", parts.join(", "))
        }
    );

    // Run model.clashes if we applied runs and the spec has MEP content.
    let mut clash_count = 0;
    if apply
        && total_runs > 0
        && let Ok(clashes) = s.execute("model.clashes", &json!({}))
    {
        clash_count = clashes["total"].as_u64().unwrap_or(0);
    }

    Ok(json!({
        "runs": total_runs,
        "length_ft": (length_ft * 10.0).round() / 10.0,
        "terminals": terminals,
        "equipment": equipment,
        "fittings": fittings,
        "sheets_in_project": m_sheets,
        "applied": apply && total_runs > 0,
        "warnings": warnings,
        "trade_summary": trade_summary,
        "clashes": clash_count,
        "systems": systems_found,
    }))
}

/// `ducts.read` on a drawing whose ducts are single lines on duct layers: the duct runs
/// `mep.read` finds, with the units and air devices of `net` (the drawing's read, its runs
/// none), applied into the spec with `apply`; none when it finds no duct runs.
fn duct_layer_runs(s: &mut Session, net: &DuctNetwork, level: Option<&str>, apply: bool) -> Result<Option<Value>> {
    let Ok((sp, _)) = super::bspec::current(s, "ducts.read") else { return Ok(None) };
    let Ok((systems, runs)) = super::mep::read(s, &sp, level) else { return Ok(None) };
    let ducts: Vec<&MepSystem> = systems.iter().filter(|sy| sy.kind == MepKind::Duct).collect();
    let duct_runs: Vec<&MepRun> = runs.iter().filter(|r| ducts.iter().any(|sy| sy.name == r.system)).collect();
    if duct_runs.is_empty() {
        return Ok(None);
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let length_ft: f64 =
        duct_runs.iter().flat_map(|r| r.points.windows(2)).map(|w| if let [a, b] = w { (b[0] - a[0]).hypot(b[1] - a[1]) } else { 0.0 }).sum::<f64>()
            / upf;
    let mut systems_found: BTreeMap<String, usize> = BTreeMap::new();
    for r in &duct_runs {
        *systems_found.entry(r.system.clone()).or_default() += 1;
    }
    if apply {
        // The units and air devices first; then the duct layers' runs (onto the level).
        apply_duct_network(s, net, level)?;
        let mut q = json!({"apply": true});
        if let Some(l) = level {
            q[key::LEVEL] = json!(l);
        }
        s.execute("mep.read", &q)?;
    }
    Ok(Some(json!({
        "runs": duct_runs.len(),
        "length_ft": (length_ft * 10.0).round() / 10.0,
        "terminals": net.terminals.len(),
        "equipment": net.equipment.len(),
        "fittings": 0,
        "applied": apply,
        "warnings": ["no double-line ductwork: the duct layers' single-line runs read instead"],
        "trade_summary": format!("Found {} duct run(s) on the drawing's duct layers", duct_runs.len()),
        "clashes": 0,
        "systems": systems_found,
        "source": "duct layers",
    })))
}

/// Read mechanical (duct) data from the current drawing using the geometry-based reader.
pub(crate) fn read_mech_from_drawing(s: &Session) -> Result<DuctNetwork> {
    let d = s.doc()?;

    // Skip notes/schedule/legend sheets that are at paper scale (DO NOT SCALE).
    // These have parallel lines from schedule tables that the reader misidentifies as duct.
    if let Some(check) = super::import_check::stored_result(d)
        && check.do_not_scale.is_some()
    {
        return Ok(DuctNetwork::default());
    }

    // Try standard layers first (DUCT, DEVICE, EQUIP); if no runs found, fall back to all layers.
    let sh = cadaddy_mepfix::truth::Sheet::default();
    let net = duct_reader::read_ducts(d, &sh);
    if !net.runs.is_empty() {
        return Ok(net);
    }

    // Check if the spec already has DUCT runs (from mep.read on M-DUCT-SUPP/RETN layers).
    // If so, skip the all-layers fallback to avoid adding noise.  Only duct-kind runs count:
    // pipe runs (from mep.read on P-*/M-PIPE-* layers) must NOT block duct detection.
    if let Ok((sp, _)) = super::bspec::current(s, "ducts.read") {
        let duct_systems: std::collections::HashSet<&str> =
            sp.mep.systems.iter().filter(|sys| sys.kind == MepKind::Duct).map(|sys| sys.name.as_str()).collect();
        if sp.mep.runs.iter().any(|r| duct_systems.contains(r.system.as_str())) {
            return Ok(DuctNetwork::default());
        }
    }

    // Fall back to layer-agnostic mode for PDF imports.
    Ok(duct_reader::read_ducts_any_layer(d))
}

/// Length of a duct run in feet (centreline path length divided by units_per_foot).
fn run_length_ft(points: &[cadaddy_geom::Vec2], units_per_foot: f64) -> f64 {
    let mut total = 0.0;
    for w in points.windows(2) {
        if let (Some(a), Some(b)) = (w.first(), w.get(1)) {
            total += a.dist(*b);
        }
    }
    total / units_per_foot
}

/// Convert a DuctNetwork into BuildingSpec types and store in the drawing's spec.
fn apply_duct_network(s: &mut Session, net: &DuctNetwork, level_filter: Option<&str>) -> Result<()> {
    let (mut sp, _) = super::bspec::current(s, "ducts.read")?;

    // Detect paper-scale drawings and adjust units_per_foot for correct length computation.
    // Paper-scale mechanical PDFs have small extents (< 100" diagonal) where the default
    // units_per_foot=12 would vastly understate duct footage.
    if let Ok(d) = s.doc() {
        let scale = cadaddy_mepfix::duct_reader::detect_paper_scale_pub(d);
        if scale < 0.5 && sp.units_per_foot >= 1.0 {
            // Estimate units_per_foot from the paper scale.
            // At 1/8" = 1'-0" scale: 1 paper inch = 96 building inches → upf = 1/8 = 0.125.
            // General: scale ≈ paper_diag / building_diag_in → upf = scale * 12.
            let estimated_upf = scale * 12.0;
            if estimated_upf < sp.units_per_foot && estimated_upf > 0.01 {
                sp.units_per_foot = estimated_upf;
            }
        }
    }

    // Level registration: try the printset's M-sheet level assignment, then fall back to
    // the first level in the spec.  This is the "register by grids" path: the printset's
    // classify stage uses grid lines and title-block text to assign each sheet a level.
    let sheet_level = project(s).ok().and_then(|p| {
        let m_plans: Vec<_> = p
            .sheets
            .iter()
            .filter(|sh| sh.discipline == "M" && (sh.sheet_type == "plan" || sh.sheet_type == "enlarged_plan") && !sh.level.is_empty())
            .collect();
        // If exactly one M plan sheet has a level, use it directly (the reader works on one
        // drawing here; the print-set path reads each sheet on its own level).
        match m_plans.as_slice() {
            [one] if sp.levels.iter().any(|l| l.name.eq_ignore_ascii_case(&one.level)) => Some(one.level.clone()),
            _ => None,
        }
    });
    let default_level = sheet_level.unwrap_or_else(|| sp.levels.first().map(|l| l.name.clone()).unwrap_or_else(|| "1".to_string()));
    if level_filter.is_some_and(|f| !f.eq_ignore_ascii_case(&default_level)) {
        return Ok(());
    }
    let mep = duct_mep(net, &default_level, "", &sp);
    super::printmep::merge_mep(&mut sp, mep, &[]);

    // Store the updated spec.
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

/// A duct network as the spec's MEP parts on `level`: its systems, runs (from `sheet` when
/// known), air terminals and equipment, at the spec's elevation bands (else the defaults).
/// A duct system named `name` (`SA`, `RA`, `EA`, `OA`: its duct type and colour; any other
/// untyped), its ducts `size_in`, 10 ft up.
pub(crate) fn duct_system(name: &str, size_in: [f64; 2]) -> MepSystem {
    let duct_type = match name {
        "SA" => Some(DuctType::Supply),
        "RA" => Some(DuctType::Return),
        "EA" => Some(DuctType::Exhaust),
        "OA" => Some(DuctType::OutsideAir),
        _ => None,
    };
    MepSystem {
        name: name.to_string(),
        layer: format!("M-{name}"),
        kind: MepKind::Duct,
        size_in,
        bottom_ft: 10.0,
        show: true,
        duct_type,
        color_index: duct_type.map_or(4, |dt| dt.default_color()),
    }
}

pub(crate) fn duct_mep(net: &DuctNetwork, level: &str, sheet: &str, sp: &cadaddy_walk3d::BuildingSpec) -> cadaddy_walk3d::Mep {
    let duct_bottom_ft = sp.mep.band_bottom_ft("duct").unwrap_or(10.0);
    let terminal_bottom_ft = sp.mep.band_bottom_ft("terminal").unwrap_or(8.5);
    // The project's equipment band is where floor-standing equipment's bottom is, never a height.
    let equipment_bottom_ft = sp.mep.band_bottom_ft("equipment").filter(|b| b.is_finite() && *b >= 0.0);
    let ceiling_ft = sp.level(level).map_or(8.0, |l| l.ceiling_ft);
    let roof = super::schedequip::is_roof(level);
    let mut mep = cadaddy_walk3d::Mep::default();
    let mut sys_map: BTreeMap<String, MepSystem> = BTreeMap::new();
    for run in &net.runs {
        let sys_name = run.system.clone().unwrap_or_else(|| "M-DUCT".to_string());
        sys_map
            .entry(sys_name.clone())
            .or_insert_with(|| MepSystem { bottom_ft: run.bottom_ft.unwrap_or(10.0), ..duct_system(&sys_name, [run.width_in, run.depth_in]) });
        mep.runs.push(MepRun {
            system: sys_name,
            level: level.to_string(),
            points: run.points.iter().map(|p| [p.x, p.y]).collect(),
            size_in: [run.width_in, run.depth_in],
            bottoms_ft: vec![run.bottom_ft.unwrap_or(duct_bottom_ft); run.points.len().saturating_sub(1).max(1)],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            // A branch drawn with no size label: drawn work, its size derived (Q6882).
            size_source: if run.confidence >= 0.85 {
                "tag".to_string()
            } else if !run.size_basis.is_empty() {
                format!("derived: {}", run.size_basis)
            } else {
                "default".to_string()
            },
            height_source: run.height_source.clone(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: run.source_sheet.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| sheet.to_string()),
            slope_in_per_ft: 0.0,
            made: run.made,
            basis: run.basis.clone(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        });
    }
    mep.systems = sys_map.into_values().collect();
    // Geometry noise in the traced centrelines (jogs, hooks, a bend in pieces) is no fitting.
    mep.runs = super::runtidy::tidy_runs(std::mem::take(&mut mep.runs), sp.units_per_foot);
    // Each runout's drop from the duct's height to its air device at the ceiling (Q6875).
    for run in net.runs.iter().filter(|r| r.runout) {
        let Some(at) = run.points.last() else { continue };
        let sys = run.system.clone().unwrap_or_else(|| "M-DUCT".to_string());
        let top = run.bottom_ft.unwrap_or(duct_bottom_ft);
        if !(top.is_finite() && top > terminal_bottom_ft) {
            continue;
        }
        mep.runs.push(MepRun {
            system: sys,
            level: level.to_string(),
            points: vec![[at.x, at.y]],
            size_in: [run.width_in, run.depth_in],
            bottoms_ft: vec![terminal_bottom_ft],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "rule".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: Some(top),
            source_sheet: run.source_sheet.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| sheet.to_string()),
            slope_in_per_ft: 0.0,
            made: Made::Inferred,
            basis: format!(
                "the runout's drop from the duct's height ({top:.2} ft) to its air device at {terminal_bottom_ft:.2} ft (trade practice: a runout runs at its trunk's height and drops to the device's neck at the ceiling)"
            ),
            corrections: Vec::new(),
            storey_points: Default::default(),
        });
    }
    for dt in &net.terminals {
        // The type mark's letters say which air it moves (`SD`: supply, `RG`: return), over
        // what its symbol looks like.
        let (kind, sys_name) = terminal_kind_of(&dt.kind, &dt.mark);
        mep.terminals.push(MepTerminal {
            system: sys_name.to_string(),
            level: level.to_string(),
            at: [dt.at.x, dt.at.y],
            size_in: dt.size_in.filter(|s| s[0].is_finite() && s[0] > 0.0 && s[1].is_finite()).unwrap_or([12.0, 12.0]),
            bottom_ft: terminal_bottom_ft,
            terminal_kind: kind,
            objects: Vec::new(),
            source_sheet: sheet.to_string(),
            // One no outline of which is drawn (its tag at a duct's open end, Q6871) is derived,
            // with why it is there.
            made: if dt.basis.trim().is_empty() { Default::default() } else { cadaddy_walk3d::Made::Derived },
            basis: dt.basis.clone(),
            corrections: Vec::new(),
            tag: dt.mark.clone(),
            cfm: dt.cfm.filter(|c| c.is_finite() && *c > 0.0),
            concealed: dt.concealed,
        });
    }
    for de in &net.equipment {
        let mut sources = BTreeMap::new();
        if !sheet.is_empty() {
            sources.insert("sheet".to_string(), sheet.to_string());
        }
        // No height on the sheet: where its kind is mounted (M-EQUIP-MOUNT), else on the floor
        // (or the project's equipment band), the usual height of its kind (Q6494).
        let usual = cadaddy_mepfix::equip_reader::rule_size(&de.kind)[2];
        let mount =
            if roof { None } else { super::schedequip::mounting(&de.kind, &format!("{} {}", de.kind.replace('_', " "), de.tag), ceiling_ft, None) };
        let (bottom_ft, height_ft) = match mount {
            Some(m) => {
                let h = m.height_ft.unwrap_or(usual);
                sources.insert("elevation".to_string(), m.basis.clone());
                sources.insert("height".to_string(), if m.height_ft.is_some() { m.basis } else { "rule: the usual height of its kind".to_string() });
                (m.bottom_ft, h)
            }
            None => {
                let b = equipment_bottom_ft.unwrap_or(0.0);
                sources.insert(
                    "elevation".to_string(),
                    if equipment_bottom_ft.is_some() { format!("the project's equipment band, {b:.2} ft") } else { "on the floor".to_string() },
                );
                sources.insert("height".to_string(), "rule: the usual height of its kind".to_string());
                (b, usual)
            }
        };
        mep.equipment.push(MepEquipment {
            tag: de.tag.clone(),
            kind: de.kind.clone(),
            level: level.to_string(),
            min: [de.min.x, de.min.y],
            max: [de.max.x, de.max.y],
            bottom_ft,
            height_ft,
            systems: vec![match de.kind.as_str() {
                "ahu" | "rtu" | "vav" => "SA".to_string(),
                "exhaust_fan" => "EA".to_string(),
                _ => "M-DUCT".to_string(),
            }],
            confidence: de.confidence,
            sources,
            ..MepEquipment::default()
        });
    }
    // The controls the units' tags label (a space sensor with `RTU-1` printed by it): each built
    // where its mark is, serving its unit, never the unit itself (Q6897).
    for c in net.controls.iter().filter(|c| c.at.x.is_finite() && c.at.y.is_finite()) {
        mep.equipment.push(control_equipment(c, level, sheet, ceiling_ft, sp.units_per_foot));
    }
    mep
}

/// A control a unit's tag labels on a plan, as the piece of equipment the model holds: of its
/// mark's kind, at its mark (the kind's usual size), at its kind's mounting height
/// (`M-EQUIP-MOUNT`), `SERVES` its unit; drawn (Q6897).
pub(crate) fn control_equipment(c: &duct_reader::DetectedControl, level: &str, sheet: &str, ceiling_ft: f64, upf: f64) -> MepEquipment {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let size = cadaddy_mepfix::equip_reader::rule_size(&c.kind);
    let (hx, hy) = (size[0] * upf / 2.0, size[1] * upf / 2.0);
    let mut sources = BTreeMap::new();
    if !sheet.is_empty() {
        sources.insert("sheet".to_string(), sheet.to_string());
    }
    let place = if sheet.is_empty() { String::new() } else { format!(" on {sheet}") };
    sources.insert("position".to_string(), format!("drawn: its mark {}{place}, by the tag {} of the unit it serves", c.mark, c.serves));
    let words = format!("{} {}", c.kind.replace('_', " "), c.mark);
    let (bottom_ft, height_ft) = match super::schedequip::mounting(&c.kind, &words, ceiling_ft, None) {
        Some(m) => {
            sources.insert("elevation".to_string(), m.basis.clone());
            (m.bottom_ft, m.height_ft.unwrap_or(size[2]))
        }
        None => {
            sources.insert("elevation".to_string(), "on the floor".to_string());
            (0.0, size[2])
        }
    };
    sources.insert("height".to_string(), "rule: the usual size of its kind".to_string());
    let mut properties = BTreeMap::new();
    properties.insert("SERVES".to_string(), c.serves.clone());
    properties.insert("STATUS".to_string(), "drawn".to_string());
    properties.insert(
        "BASIS".to_string(),
        format!(
            "drafting practice: a unit's tag printed by a control's mark ({} by {}) names the unit that control serves; the control is built there, not the unit",
            c.serves, c.mark
        ),
    );
    MepEquipment {
        tag: c.mark.clone(),
        kind: c.kind.clone(),
        level: level.to_string(),
        min: [c.at.x - hx, c.at.y - hy],
        max: [c.at.x + hx, c.at.y + hy],
        bottom_ft,
        height_ft,
        confidence: 0.6,
        sources,
        properties,
        ..MepEquipment::default()
    }
}

// ─── pipes.read ──────────────────────────────────────────────────────────────

fn run_pipe_read(s: &mut Session, p: &Value) -> Result<Value> {
    let level = str_param(p, key::LEVEL).map(str::to_string);
    let apply = bool_or(p, "apply", false);
    if let Some(v) = read_print_set(s, MepKind::Pipe, level.as_deref(), apply)? {
        return Ok(v);
    }
    if let Some(w) = other_trade_sheet(s, "P", "piping") {
        return Ok(json!({"runs": 0, "length_ft": 0.0, "fittings": 0, "systems": {}, "applied": false, "warnings": [w]}));
    }
    // One drawing: its pipe runs (P-* layers, else lines next to pipe tags).
    let (mut sp, _) = super::bspec::current(s, "pipes.read")?;
    if let Some(l) = level.as_deref().filter(|l| sp.level(l).is_none()) {
        return Err(EngineError::Other(format!("pipes.read: there is no level named {l}")));
    }
    let (systems, runs) = super::mep::read(s, &sp, level.as_deref())?;
    let pipe_names: Vec<String> = systems.iter().filter(|x| x.kind == MepKind::Pipe).map(|x| x.name.clone()).collect();
    let runs: Vec<MepRun> = runs.into_iter().filter(|r| pipe_names.contains(&r.system)).collect();
    let upf = {
        let d = s.doc()?;
        let ext = d.extents(&cadaddy_doc::Space::Model);
        let (w, h) = (ext.max.x - ext.min.x, ext.max.y - ext.min.y);
        let diag = (w * w + h * h).sqrt();
        if diag.is_finite() && diag > 10.0 && diag < 80.0 {
            0.125
        } else if sp.units_per_foot > 0.0 {
            sp.units_per_foot
        } else {
            12.0
        }
    };
    let length_ft: f64 =
        runs.iter().map(|r| run_length_ft(&r.points.iter().map(|q| cadaddy_geom::Vec2::new(q[0], q[1])).collect::<Vec<_>>(), upf)).sum();
    let mut by_system: BTreeMap<String, usize> = BTreeMap::new();
    for r in &runs {
        *by_system.entry(r.system.clone()).or_default() += 1;
    }
    let mut warnings: Vec<String> = Vec::new();
    if runs.is_empty() {
        warnings.push("no pipe runs found: no P-* layers and no pipe tags (2\" CW, 4\" SAN) next to lines — is this a plumbing plan?".into());
    }
    let applied = apply && !runs.is_empty();
    let count = runs.len();
    if applied {
        if upf < sp.units_per_foot {
            sp.units_per_foot = upf;
        }
        let levels: Vec<String> = runs.iter().map(|r| r.level.clone()).collect();
        let old_pipes: Vec<String> = sp.mep.systems.iter().filter(|x| x.kind == MepKind::Pipe).map(|x| x.name.clone()).collect();
        sp.mep.runs.retain(|r| !(old_pipes.contains(&r.system) && levels.iter().any(|l| l.eq_ignore_ascii_case(&r.level))));
        let mep = cadaddy_walk3d::Mep { systems: systems.into_iter().filter(|x| x.kind == MepKind::Pipe).collect(), runs, ..Default::default() };
        super::printmep::merge_mep(&mut sp, mep, &[]);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(json!({
        "runs": count,
        "length_ft": super::printmep::r1(length_ft),
        "fittings": 0,
        "systems": by_system,
        "applied": applied,
        "warnings": warnings,
    }))
}

// ─── structure.read ──────────────────────────────────────────────────────────

fn run_struct_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("structural members", json!({"levels": []})));
        }
    };

    let s_sheets: Vec<&mep_printset::SheetEntry> = project.sheets.iter().filter(|s| s.discipline == "S").collect();

    Ok(json!({
        "levels": [],
        "sheets_read": s_sheets.len(),
        "message": if s_sheets.is_empty() {
            "no S-sheets found in the project"
        } else {
            "structural reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── ceilings.read ───────────────────────────────────────────────────────────

fn run_ceiling_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("ceilings", json!({"rooms": []})));
        }
    };

    let rcp_sheets: Vec<&mep_printset::SheetEntry> = project.sheets.iter().filter(|s| s.sheet_type == "rcp").collect();

    Ok(json!({
        "rooms": [],
        "sheets_read": rcp_sheets.len(),
        "message": if rcp_sheets.is_empty() {
            "no RCP sheets found in the project"
        } else {
            "ceiling reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── sprinklers.read ─────────────────────────────────────────────────────────

fn run_sprinkler_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);
    let apply = bool_or(p, "apply", false);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("sprinkler heads", json!({"heads": {"by_mount": {}}, "pieces": {"by_size": {}}, "unresolved": []})));
        }
    };

    let fp_sheets: Vec<&mep_printset::SheetEntry> =
        project.sheets.iter().filter(|s| s.discipline == "FP" && (s.sheet_type == "plan" || s.sheet_type == "enlarged_plan")).collect();

    Ok(json!({
        "heads": {"by_mount": {}},
        "pieces": {"by_size": {}},
        "unresolved": [],
        "sheets_read": fp_sheets.len(),
        "apply": apply,
        "message": if fp_sheets.is_empty() {
            "no FP-sheet plans found in the project"
        } else {
            "sprinkler reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── trays.read ──────────────────────────────────────────────────────────────

fn run_tray_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);
    let apply = bool_or(p, "apply", false);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("cable trays", json!({"trays": {"by_size": {}}, "banks": 0, "risers": 0, "unmatched": []})));
        }
    };

    let e_sheets: Vec<&mep_printset::SheetEntry> = project.sheets.iter().filter(|s| s.discipline == "E").collect();

    Ok(json!({
        "trays": {"by_size": {}},
        "banks": 0,
        "risers": 0,
        "unmatched": [],
        "sheets_read": e_sheets.len(),
        "apply": apply,
        "message": if e_sheets.is_empty() {
            "no E-sheets found in the project"
        } else {
            "tray reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── walls.read ──────────────────────────────────────────────────────────────

fn run_wall_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);
    let apply = bool_or(p, "apply", false);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project(
                "wall types",
                json!({"types": [], "counts": {"typed": 0, "guessed": 0, "unknown": 0}, "guesses": [], "unknown_tags": []}),
            ));
        }
    };

    let a_sheets: Vec<&mep_printset::SheetEntry> =
        project.sheets.iter().filter(|s| s.discipline == "A" && (s.sheet_type == "plan" || s.sheet_type == "rcp")).collect();

    Ok(json!({
        "types": [],
        "counts": {"typed": 0, "guessed": 0, "unknown": 0},
        "guesses": [],
        "unknown_tags": [],
        "sheets_read": a_sheets.len(),
        "apply": apply,
        "message": if a_sheets.is_empty() {
            "no A-sheet plans found in the project; check discipline classification"
        } else {
            "wall reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── ceilings.assemblies ─────────────────────────────────────────────────────

fn run_ceilasm_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let apply = bool_or(p, "apply", false);

    Ok(json!({
        "patch": {},
        "apply": apply,
        "message": "ceiling assembly reader wired; requires classified sheets with ceiling details",
    }))
}

// ─── rfi.read ────────────────────────────────────────────────────────────────

fn run_rfi_read(s: &mut Session, p: &Value) -> Result<Value> {
    let apply = bool_or(p, "apply", false);
    // The RFIs are what the build raises on the objects it cannot complete (Q6619): with no model
    // built there is nothing to read them from yet, and the answer says so instead of an empty list.
    let built = super::bspec::current(s, "rfi.read").ok().filter(|(_, stored)| *stored).map(|(sp, _)| sp);
    let Some(sp) = built else {
        let msg = "no model built from the set yet: the RFIs are what the build raises on each object it cannot complete from the documents; run the guided job (job.start {pdfs}) or build the model (bim.build), then rfi.read lists them";
        let out = json!({"built": false, "counts": {"by_kind": {}, "by_severity": {}, "by_step": {}}, "items": [], "total": 0});
        return Ok(match project(s) {
            Ok(project) => {
                let mut out = out;
                out["sheets_read"] = json!(project.sheets.len());
                out["message"] = json!(msg);
                out["warnings"] = json!([msg]);
                out
            }
            // No print set either: how to open one first.
            Err(_) => {
                let mut out = no_project("RFIs", out);
                out["message"] = json!(format!("{msg}; {}", out["message"].as_str().unwrap_or("")));
                out
            }
        });
    };
    let ev = super::requirements::evaluate(s.doc()?, Some(&sp));
    let measured = super::requirements::summary(&ev);
    // The documents against each other (Q6648): the sheets the drawing holds against the model.
    let docs = super::doccheck::check(&super::doccheck::drawing_pages(s.doc()?, &sp), &super::doccheck::model_rooms(s.doc()?, &sp), &sp);
    let mut out = json!({"built": true, "apply": apply});
    let sp = if apply {
        out["applied"] = json!(super::requirements::apply(s, &ev)?);
        out["applied_documents"] = json!(super::doccheck::apply(s, &docs)?);
        super::bspec::current(s, "rfi.read")?.0
    } else {
        sp
    };
    // The spec's items, and (read only) the requirement and document items the build would raise
    // now.
    let mut list = super::rfi::listed(s.doc().ok(), &sp);
    // The items the model as it stands now answers (closed by `apply`; listed closed when read).
    for (id, answer, by) in &ev.closed {
        if let Some(x) = list.iter_mut().find(|x| &x.id == id && x.status == cadaddy_walk3d::RfiStatus::Open) {
            x.status = cadaddy_walk3d::RfiStatus::Closed;
            x.answer = Some(answer.clone());
            x.answered_by.clone_from(by);
        }
    }
    out["closed_by_model"] = json!(ev.closed.len());
    for r in ev.rfis.iter().chain(docs.rfis.iter()) {
        if !list.iter().any(|x| x.id == r.id) {
            list.push(r.clone());
        }
    }
    super::requirements::sort_by_step(&mut list);
    let rules = super::requirements::rules();
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_severity: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_step: BTreeMap<String, usize> = BTreeMap::new();
    for r in &list {
        *by_kind.entry(r.kind_name().to_string()).or_default() += 1;
        *by_severity.entry(r.severity.name().to_string()).or_default() += 1;
        *by_step.entry(rules.step_of(r).to_string()).or_default() += 1;
    }
    let open: Vec<&cadaddy_walk3d::Rfi> = list.iter().filter(|r| r.status == cadaddy_walk3d::RfiStatus::Open).collect();
    // The headline counts the questions for the design team; the spec's own gaps the build
    // filled itself are counted apart (Q6652).
    let (questions, high, gaps) = super::rfi::open_counts(&list);
    out["counts"] = json!({"by_kind": by_kind, "by_severity": by_severity, "by_step": by_step});
    out["items"] = json!(list.iter().take(20).map(super::requirements::item_json).collect::<Vec<_>>());
    out["total"] = json!(list.len());
    out["open"] = json!(open.len());
    out["questions"] = json!(questions);
    out["spec_gaps"] = json!(gaps);
    out["closed_by_answers"] = json!(list.iter().filter(|r| !r.answered_by.is_empty()).count());
    out["headline"] = json!(super::requirements::headline_with_gaps(questions, high, gaps));
    out["requirements"] = measured;
    out["documents"] = docs.json();
    Ok(out)
}

// ─── mep.equipment.read ──────────────────────────────────────────────────────

fn run_equip_read(_s: &mut Session, p: &Value) -> Result<Value> {
    let _level = str_param(p, key::LEVEL);
    let apply = bool_or(p, "apply", false);

    let project = match project(_s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("MEP equipment", json!({"placed": [], "unplaced": [], "tables_found": 0})));
        }
    };

    let m_sheets: Vec<&mep_printset::SheetEntry> = project.sheets.iter().filter(|s| s.discipline == "M" || s.discipline == "E").collect();

    Ok(json!({
        "placed": [],
        "unplaced": [],
        "tables_found": 0,
        "sheets_read": m_sheets.len(),
        "apply": apply,
        "message": if m_sheets.is_empty() {
            "no M or E sheets found in the project"
        } else {
            "equipment reader wired; DXF sheet loading integration pending"
        },
    }))
}

// ─── mep.read_devices ────────────────────────────────────────────────────────

/// A switch's or sensor's item from the legend's designations (`3=3-WAY`, `OS2=WALL MOUNTED
/// OCCUPANCY SENSOR WSXA-PDT-D`): the whole mark's meaning (`OS2` → `wall mounted occupancy sensor
/// WSXA-PDT-D`), else a switch's `S` and the designations after it (`S3` → `switch, 3-way`, `SD`
/// → `switch, dimmer`). With the legend's words and the catalog number it names.
pub(crate) fn legend_item(tag: &str, kind: &str, designations: &BTreeMap<String, String>) -> Option<(String, String, Option<String>)> {
    let tag = tag.trim().to_ascii_uppercase();
    // A meaning's words up to its cross-reference ("DIMMER- REFER TO …"), as an item says them.
    let core = |m: &str| -> String {
        let m = m.split("REFER").next().unwrap_or(m).trim().trim_end_matches(['-', ',', ';', ' ']);
        m.split_whitespace()
            .map(|w| {
                let lower = w.chars().all(|c| c.is_ascii_alphabetic())
                    || w.split_once('-').is_some_and(|(a, b)| a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_alphabetic()));
                if lower { w.to_ascii_lowercase() } else { w.to_string() }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    // A catalog number: lettered first, dashed parts of five characters at most (WSXA-PDT-D).
    let catalog = |m: &str| -> Option<String> {
        m.split_whitespace()
            .map(|w| w.trim_matches([',', ';', '.']))
            .find(|w| {
                w.len() >= 4
                    && w.contains('-')
                    && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                    && w.split('-').all(|p| !p.is_empty() && p.len() <= 5)
            })
            .map(str::to_string)
    };
    if let Some(m) = designations.get(&tag) {
        return Some((core(m), m.clone(), catalog(m)));
    }
    let mut rest = tag.strip_prefix('S').filter(|r| Kind::Switch.is(kind) && !r.is_empty())?;
    let mut parts: Vec<&String> = Vec::new();
    while !rest.is_empty() && parts.len() < 4 {
        let (k, m) = (1..=rest.len().min(3)).rev().find_map(|n| {
            let k = rest.get(..n)?;
            designations.get(k).map(|m| (k, m))
        })?;
        parts.push(m);
        rest = rest.get(k.len()..).unwrap_or("");
    }
    if !rest.is_empty() {
        return None;
    }
    let words: Vec<String> = parts.iter().map(|m| core(m)).collect();
    let said: Vec<&str> = parts.iter().map(|m| m.as_str()).collect();
    Some((format!("switch, {}", words.join(", ")), said.join("; "), parts.iter().find_map(|m| catalog(m))))
}

/// The legend's designations onto the model's switches and sensors: each one's item, the legend's
/// words and the catalog number they name, from the legend (a submittal's product stays). The
/// devices described.
pub(crate) fn legend_onto_devices(sp: &mut cadaddy_walk3d::BuildingSpec, designations: &BTreeMap<String, String>) -> usize {
    let mut n = 0usize;
    for t in sp
        .tags
        .iter_mut()
        .filter(|t| t.id.starts_with("device:") && Kind::text_is_any(t.kind.as_str(), &[Kind::Switch, Kind::OccupancySensor]))
        .take(MAX_DEVICES)
    {
        if t.fields.get(key::DEVICE_TYPE).is_some_and(|f| f.source == "submittal") {
            continue;
        }
        let mark = t.fields.get("type").map_or_else(String::new, |f| f.value.clone());
        let Some((item, said, catalog)) = legend_item(&mark, &t.kind, designations) else { continue };
        t.set(key::DEVICE_TYPE, item, "legend");
        t.set("legend", said, "legend");
        if let Some(c) = catalog {
            t.set("catalog", c, "legend");
        }
        n += 1;
    }
    n
}

/// The plumbing fixture schedule onto the model's plumbing fixtures: each one's item (its
/// fixture and tag, `lavatory P-2`), fixture, maker and model, from the schedule. The fixtures
/// named.
pub(crate) fn plumbing_onto_fixtures(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    rows: &[cadaddy_mepfix::fixture_schedule::ScheduledFixture],
    inferred: &std::collections::BTreeMap<String, String>,
) -> usize {
    let mut n = 0usize;
    for t in sp.tags.iter_mut().filter(|t| t.id.starts_with("device:") && Kind::PlumbingFixture.is(&t.kind)).take(MAX_DEVICES) {
        let mark = t.fields.get("type").map_or_else(String::new, |f| f.value.trim().to_string());
        let Some(row) = rows.iter().find(|r| r.tag == mark) else { continue };
        // A row no schedule gave (its tag's letters named it, Q6878): the rule's, said so.
        let source = match inferred.get(&mark) {
            Some(why) => {
                t.set("made", cadaddy_walk3d::Made::Inferred.as_str(), "rule");
                t.set("basis", why.clone(), "rule");
                "rule"
            }
            None => "schedule",
        };
        t.set(key::DEVICE_TYPE, format!("{} {mark}", row.fixture.to_ascii_lowercase()), source);
        t.set("fixture", row.fixture.clone(), source);
        for (k, v) in [("manufacturer", &row.manufacturer), ("model", &row.model)] {
            if !v.is_empty() {
                t.set(k, v.clone(), "schedule");
            }
        }
        n += 1;
    }
    n
}

/// How near a sink a receptacle is GFCI protected (NEC 210.8), feet.
const SINK_GFCI_FT: f64 = 6.0;

/// NEC 210.8: a receptacle within 6' of a sink is GFCI protected, and a wiring devices section's
/// non-feed-through GFCI receptacles make each one a GFCI device. Each receptacle on a sink's
/// level that near one (a plumbing fixture its schedule calls a sink or lavatory; where the plan
/// tags it) and its plan doesn't mark GFCI is taken off as one, from the rule; the receptacles
/// changed and the sinks they're by.
pub(crate) fn gfci_by_sinks(sp: &mut cadaddy_walk3d::BuildingSpec) -> (usize, usize) {
    let sinks: Vec<(String, [f64; 2])> = sp
        .tags
        .iter()
        .filter(|t| Kind::PlumbingFixture.is(&t.kind))
        .filter(|t| {
            t.fields
                .get("fixture")
                .is_some_and(|f| f.value.to_ascii_uppercase().contains("SINK") || f.value.to_ascii_uppercase().contains("LAVATORY"))
        })
        .map(|t| (t.level.clone(), t.at_ft))
        .take(MAX_DEVICES)
        .collect();
    let (mut n, mut by) = (0usize, std::collections::BTreeSet::new());
    for t in sp.tags.iter_mut().filter(|t| t.id.starts_with("device:") && Kind::Receptacle.is(&t.kind)).take(MAX_DEVICES) {
        let mark = t.fields.get("type").map_or_else(String::new, |f| f.value.trim().to_ascii_uppercase());
        let marks: Vec<&str> = mark.split('/').map(str::trim).filter(|m| !m.is_empty() && *m != "REC").collect();
        if marks.contains(&"GFCI") {
            continue;
        }
        let near = sinks.iter().position(|(l, at)| *l == t.level && (at[0] - t.at_ft[0]).hypot(at[1] - t.at_ft[1]) <= SINK_GFCI_FT);
        let Some(i) = near else { continue };
        let mut with = vec!["GFCI"];
        with.extend(marks.iter().copied());
        if t.fields.contains_key("tamper_resistant") && !with.contains(&"TR") {
            with.push("TR");
        }
        t.set(key::DEVICE_TYPE, receptacle_item(&with.join("/")), "rule");
        t.set(key::GFCI, "NEC 210.8: within 6' of a sink; the GFCI receptacles are non-feed-through", "rule");
        n += 1;
        by.insert(i);
    }
    (n, by.len())
}

/// A wall device this close to a room's outline (feet) is on the room's face of the wall.
const ROOM_FACE_FT: f64 = 0.33;

/// NEC 406.12: the receptacles of a hotel's guest rooms (and a dwelling's) are tamper-resistant.
/// Each receptacle device in one of `rooms` (level, outline in model units) its plan doesn't mark
/// TR is taken off as one, from the rule; the receptacles and the rooms changed.
pub(crate) fn tamper_resistant_in_rooms(sp: &mut cadaddy_walk3d::BuildingSpec, rooms: &[(String, Vec<cadaddy_geom::Vec2>)]) -> (usize, usize) {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let same_level = |a: &str, b: &str| {
        let (a, b) = (a.trim().to_ascii_uppercase(), b.trim().to_ascii_uppercase());
        a == b || a.ends_with(&format!(" {b}")) || b.ends_with(&format!(" {a}"))
    };
    let (mut n, mut hit) = (0usize, std::collections::BTreeSet::new());
    for t in sp.tags.iter_mut().filter(|t| t.id.starts_with("device:") && Kind::Receptacle.is(&t.kind)).take(MAX_DEVICES) {
        let mark = t.fields.get("type").map_or_else(String::new, |f| f.value.trim().to_string());
        if mark.split('/').any(|m| m.trim().eq_ignore_ascii_case("TR")) {
            continue;
        }
        let p = cadaddy_geom::Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf);
        // In the room, or drawn on its wall's face (a receptacle on the wall line, just off the
        // room's outline: not as far as the wall's other face).
        let Some(i) = rooms.iter().position(|(l, o)| {
            same_level(l, &t.level) && (cadaddy_geom::point_in_polygon(o, p) || super::guided::edge_distance(o, p) <= ROOM_FACE_FT * upf)
        }) else {
            continue;
        };
        let with = if mark.is_empty() || mark.eq_ignore_ascii_case("REC") { "TR".to_string() } else { format!("{mark}/TR") };
        t.set(key::DEVICE_TYPE, receptacle_item(&with), "rule");
        t.set("tamper_resistant", "NEC 406.12: a guest room's receptacles", "rule");
        n += 1;
        hit.insert(i);
    }
    (n, hit.len())
}

/// A receptacle's item by its designations (`REC`, `GFCI`, `GFCI/WP`, `USB`): `duplex
/// receptacle`, `GFCI receptacle, weatherproof`, `duplex receptacle, USB`.
pub(crate) fn receptacle_item(tag: &str) -> String {
    let marks: Vec<String> = tag.split('/').map(|m| m.trim().to_ascii_uppercase()).collect();
    let base = if marks.iter().any(|m| m == "GFCI") { "GFCI receptacle" } else { "duplex receptacle" };
    let with: Vec<&str> = marks
        .iter()
        .filter_map(|m| match m.as_str() {
            "WP" => Some("weatherproof"),
            "WR" => Some("weather-resistant"),
            "TR" => Some("tamper-resistant"),
            "USB" => Some("USB"),
            _ => None,
        })
        .collect();
    if with.is_empty() { base.to_string() } else { format!("{base}, {}", with.join(", ")) }
}

/// What a device mark usually is on an electrical plan (else `device`).
pub(crate) fn device_kind(tag: &str) -> &'static str {
    cadaddy_mepfix::wordrules::pair_value("devices.kind_by_mark", tag.trim().to_ascii_uppercase().as_str()).unwrap_or("device")
}

/// Properties a check gives one device, written at most.
const MAX_DEVICE_NOTES: usize = 16;
/// The properties a check gives a device it made (Q6612) that its built element carries too: how
/// sure it is, why no engineer's sheet has it, what is proposed for it, the RFI asking about it.
pub(crate) const CHECK_FIELDS: [&str; 6] = [key::CONFIDENCE, "not_on_electrical", "proposed_type", "proposed_circuit", "proposed_control", "rfi"];

/// Devices listed at most per call, and read at most.
const DEVICES_LISTED: usize = 500;
const MAX_DEVICES: usize = 100_000;

/// A device read: its mark, where it is, the object it came from and how it was read.
type Found = (String, cadaddy_geom::Vec2, cadaddy_doc::Handle, &'static str);

/// The electrical devices of the open drawing (the current sheet is the print set when none is
/// open): symbol blocks carrying a device mark, marks in tag bubbles (the ones no door or window
/// schedule row claims: `schedules.read`'s tags without a row) and device marks written as text
/// (`OS`, `DH`, `J`).
fn run_elec_devices(s: &mut Session, p: &Value) -> Result<Value> {
    let limit = p.get("limit").and_then(Value::as_u64).map_or(DEVICES_LISTED, |n| usize::try_from(n).unwrap_or(MAX_DEVICES).clamp(1, MAX_DEVICES));
    let e_sheets = project(s).map(|pr| pr.sheets.iter().filter(|x| x.discipline == "E").count()).ok();
    let d = s.doc()?;
    let spec = d.building_spec.as_deref().and_then(|t| cadaddy_walk3d::BuildingSpec::from_json(t).ok());
    let ents = super::bspec::plan_objects(d);
    let type_tag = |t: &str| cadaddy_mepfix::sheet_facts::is_type_tag(t) && !super::perceive::geometry::room_number(t);
    // Door and window schedules claim their marks.
    let rows: Vec<String> = spec.as_ref().map(|sp| sp.schedule.rows.iter().map(|r| r.mark.trim().to_ascii_uppercase()).collect()).unwrap_or_default();
    let claimed = |t: &str| rows.contains(&t.trim().to_ascii_uppercase());
    let mut found: Vec<Found> = Vec::new();
    // Lettering written one glyph per text (a seal's ring, a spaced-out title) is no mark, nor a
    // symbol the import made round one of its letters (Q6797).
    let texts = super::perceive::texts(&ents);
    let spelled = {
        let mut glyphs: Vec<super::spelled::Glyph> =
            texts.iter().map(|(_, v, at, h)| super::spelled::Glyph { value: v.clone(), at: *at, height: *h }).collect();
        for e in &ents {
            let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
            if let Some(a) = ins.attribs.iter().find(|a| a.tag.eq_ignore_ascii_case("TAG")) {
                glyphs.push(super::spelled::Glyph { value: a.text.value.clone(), at: a.text.insert.xy(), height: a.text.height });
            }
        }
        super::spelled::Spelled::of(&glyphs)
    };
    // A symbol block holding its lettering beside the symbol: the device is where its shape is
    // drawn, not at the block's insert point (Q6604).
    let mut shapes = super::symbolshape::BlockShapes::new(d);
    for e in &ents {
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        let Some(attr) = ins.attribs.iter().find(|a| a.tag.eq_ignore_ascii_case("TAG")) else { continue };
        let tag = attr.text.value.trim().to_string();
        if spelled.word_at(&tag, attr.text.insert.xy(), attr.text.height).is_some() {
            continue;
        }
        if type_tag(&tag) && found.len() < MAX_DEVICES {
            found.push((tag, shapes.spot(ins).unwrap_or_else(|| ins.insert.xy()), e.handle, "symbol"));
        }
    }
    // A mark beside a symbol carrying it is that symbol's.
    let near_symbol = |found: &[Found], t: &str, at: cadaddy_geom::Vec2, h: f64| {
        found.iter().any(|f| f.3 == "symbol" && f.0.eq_ignore_ascii_case(t) && f.1.dist(at) <= 4.0 * h)
    };
    let k = super::perceive::units_per_inch(d);
    let mut taken: std::collections::HashSet<cadaddy_doc::Handle> = std::collections::HashSet::new();
    for (mark, at, h) in super::schedules::tags(d, &ents, &[]) {
        if type_tag(&mark) && !claimed(&mark) && !near_symbol(&found, &mark, at, 6.0 * k) && found.len() < MAX_DEVICES {
            taken.insert(h);
            found.push((mark, at, h, "tag"));
        }
    }
    // One text written several times at one point (the PDF's hidden text and its copies) is one.
    let copies = super::spelled::later_copies(&texts.iter().map(|(_, v, at, h)| (v.as_str(), *at, *h)).collect::<Vec<_>>());
    for ((h, t, at, height), copy) in texts.into_iter().zip(copies) {
        if copy || taken.contains(&h) || !type_tag(&t) || claimed(&t) || near_symbol(&found, &t, at, height.max(1e-9)) {
            continue;
        }
        if spelled.word_at(&t, at, height).is_some() {
            continue;
        }
        if found.len() >= MAX_DEVICES {
            break;
        }
        found.push((t, at, h, "text"));
    }
    let level_of = |at: cadaddy_geom::Vec2| spec.as_ref().and_then(|sp| cadaddy_walk3d::level_at(&sp.levels, at.x, at.y)).map(|l| l.name.clone());
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    for f in &found {
        *by_type.entry(f.0.clone()).or_default() += 1;
    }
    let devices: Vec<Value> = found
        .iter()
        .take(limit)
        .map(|(tag, at, h, src)| {
            json!({
                "tag": tag, key::KIND: device_kind(tag), key::LEVEL: level_of(*at), "height_source": "default", "source": src,
                "placement": {"at": [at.x, at.y]}, "handle": h.hex(),
            })
        })
        .collect();
    // What may go in the model: the drawing's legends and schedules say which marks are types
    // and which symbols are samples; circuit numbers, sheet numbers and lettering never are.
    let (mut keep, not_inserted) = model_devices(d, &found, sheet_numbers(s));
    // A print set imported side by side: each device is its sheet's, on that sheet's level.
    if let Some(sp) = &spec {
        for dv in &mut keep {
            if let Some(sh) = sheet_holding(sp, dv.at) {
                dv.sheet = sh.number.clone();
                dv.level = sh.level.clone().unwrap_or_default();
            }
        }
    }
    let mut out = json!({
        "devices": devices, "count": found.len(), "by_type": by_type,
        "print_set": if e_sheets.is_some() { "project" } else { "current drawing" }, "sheets_read": e_sheets.unwrap_or(1).max(1),
    });
    if found.is_empty() {
        out["message"] = json!("no device marks or tagged device symbols on this drawing");
    } else if found.len() > limit {
        out["more"] = json!(found.len() - limit);
    }
    let mut model = if bool_or(p, "preview", true) {
        json!({"inserted": 0, "would_insert": keep.len(), "why_not": "preview: nothing was put in the model; mep.read_devices {preview: false} inserts these devices"})
    } else if keep.is_empty() {
        json!({"inserted": 0, "why_not": "no device here passed the junk filter (see not_inserted)"})
    } else {
        match place_devices(s, &keep, "mep.read_devices") {
            Ok(v) => devices_to_model(s, p, v)?,
            Err(e) => json!({"inserted": 0, "why_not": e.to_string()}),
        }
    };
    model["not_inserted"] = json!(not_inserted);
    out["model"] = model;
    Ok(out)
}

/// The sheet of the spec's print set whose frame holds `at` (drawing units), when the set was
/// imported side by side.
fn sheet_holding(sp: &cadaddy_walk3d::BuildingSpec, at: [f64; 2]) -> Option<&cadaddy_walk3d::levels::SheetLink> {
    let inside = |r: &[f64; 4]| at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3]);
    sp.sheets.iter().find(|x| x.rect.as_ref().is_some_and(inside))
}

/// After the devices went in the spec: the model's device elements built again from them (the
/// rest of the model stays), what was read filled in (room, host wall, panel row), and the
/// drawing saved to its file (`save: false` skips it). `placed`: what [`place_devices`] said.
fn devices_to_model(s: &mut Session, p: &Value, mut placed: Value) -> Result<Value> {
    const CMD: &str = "mep.read_devices";
    let r = super::propfill::rebuild_devices(s, CMD)?;
    placed["elements"] = json!(r.built);
    placed["elements_replaced"] = json!(r.removed);
    match super::propfill::fill(s, false) {
        Ok(f) => placed["filled"] = f["filled"]["device"].clone(),
        Err(e) => placed["fill_error"] = json!(e.to_string()),
    }
    if !bool_or(p, "save", true) {
        placed["saved"] = json!(false);
        return Ok(placed);
    }
    match s.state()?.path.clone() {
        None => placed["not_saved"] = json!("the drawing has no file yet: save it with saveas {path}"),
        Some(path) => match super::file::save_to(s, &path) {
            Ok(_) => placed["saved"] = json!(path),
            Err(e) => placed["save_error"] = json!(e.to_string()),
        },
    }
    Ok(placed)
}

/// The set's sheet numbers (the print set's, else the open sheet's title block): a tag that
/// prints one is a reference, not a device.
fn sheet_numbers(s: &Session) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    if let Ok(pr) = project(s) {
        for sh in pr.sheets.iter().take(MAX_DEVICES) {
            out.extend(cadaddy_mepfix::device_types::sheet_number_forms(&sh.number));
        }
    }
    out
}

/// The devices of `found` that belong in the model, and how many were left out, by reason.
fn model_devices(
    d: &cadaddy_doc::Drawing,
    found: &[Found],
    mut numbers: std::collections::BTreeSet<String>,
) -> (Vec<ReadDevice>, BTreeMap<&'static str, usize>) {
    use cadaddy_mepfix::device_types::{self, TagVerdict};
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    if let Some(id) = cadaddy_mepfix::sheet_facts::identify_sheet(&texts) {
        numbers.extend(device_types::sheet_number_forms(&id.number));
    }
    let legend = device_types::read_legend(&texts);
    let circuits: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
        texts.iter().filter(|t| cadaddy_mepfix::sheet_facts::is_circuit_label(&t.value)).collect();
    let mut keep = Vec::new();
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    for (tag, at, h, _) in found {
        let why = if legend.covers(*at) {
            Some("legend or schedule sample")
        } else if super::guided::is_circuit_tag(tag) {
            Some("circuit number")
        } else {
            match device_types::tag_verdict(tag, &legend.types, &std::collections::BTreeSet::new(), &numbers) {
                TagVerdict::Device(_) => None,
                TagVerdict::NotDevice(why) => Some(why),
                TagVerdict::Unlisted(_) => Some("not in the legend (the guided job asks about it)"),
            }
        };
        match why {
            Some(w) => *skipped.entry(w).or_default() += 1,
            None => keep.push(ReadDevice {
                tag: tag.trim().to_string(),
                at: [at.x, at.y],
                // A device of another system (a thermostat, a fire alarm device) takes no branch
                // circuit from a label beside it (Q6732).
                circuit: if super::keynotes::unpowered_kind(device_kind(tag)) { String::new() } else { circuit_beside(&circuits, *at) },
                handle: h.hex(),
                ..ReadDevice::default()
            }),
        }
    }
    (keep, skipped)
}

/// The circuit label printed beside a device symbol at `at` (within six label heights; the
/// nearest), else empty.
pub(crate) fn circuit_beside(circuits: &[&cadaddy_mepfix::sheet_facts::TextItem], at: cadaddy_geom::Vec2) -> String {
    circuits
        .iter()
        .filter(|t| t.height.is_finite() && t.height > 0.0 && t.at.dist(at) <= 6.0 * t.height)
        .min_by(|a, b| a.at.dist(at).total_cmp(&b.at.dist(at)))
        .map_or_else(String::new, |t| t.value.trim().to_string())
}

/// The circuit printed with a device tagged `tag` whose symbol is at `at` (its tag printed at
/// `tag_at`, when the import kept it). A tag and its circuit are printed as a pair, the circuit
/// under the tag (`L4` over `A-2`), and the symbol may sit nearer another device's pair; so the
/// circuit stacked under the device's own tag comes first (one that reads like a sheet number
/// too), else the circuit text nearest the symbol.
pub(crate) fn circuit_of(
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    circuits: &[&cadaddy_mepfix::sheet_facts::TextItem],
    tag: &str,
    tag_at: Option<(cadaddy_geom::Vec2, f64)>,
    at: cadaddy_geom::Vec2,
) -> String {
    let sized = |t: &&cadaddy_mepfix::sheet_facts::TextItem| t.height.is_finite() && t.height > 0.0;
    // Where its tag is printed: given (the symbol's TAG attribute), else its text beside it.
    let own = tag_at.or_else(|| {
        texts
            .iter()
            .filter(sized)
            .filter(|t| t.value.trim() == tag && t.at.dist(at) <= TAG_REACH_H * t.height)
            .min_by(|a, b| a.at.dist(at).total_cmp(&b.at.dist(at)))
            .map(|t| (t.at, t.height))
    });
    if let Some((t, h)) = own {
        let under = texts
            .iter()
            .filter(sized)
            .filter(|c| (c.at.x - t.x).abs() <= STACK_DX_H * h && t.y - c.at.y > 0.3 * h && t.y - c.at.y <= STACK_DY_H * h)
            .filter(|c| cadaddy_mepfix::sheet_facts::is_circuit_label(&c.value))
            .min_by(|a, b| (t.y - a.at.y).total_cmp(&(t.y - b.at.y)));
        if let Some(c) = under {
            return c.value.trim().to_string();
        }
    }
    circuit_beside(circuits, at)
}

/// How far from its symbol a device's tag text is looked for, in text heights.
const TAG_REACH_H: f64 = 10.0;
/// A circuit stacked under a tag: this far to either side of it and this far down, in its heights.
const STACK_DX_H: f64 = 1.5;
const STACK_DY_H: f64 = 2.5;

/// A device read off a sheet, to put in the model: its type mark, where its symbol is drawn
/// (drawing units), the sheet and the sheet's level, and its circuit when one is printed
/// beside it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReadDevice {
    pub tag: String,
    pub at: [f64; 2],
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sheet: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub circuit: String,
    /// The symbol's handle (hex).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub handle: String,
    /// What kind of device the model says it is (`receptacle`), when it says; empty: what its
    /// tag says ([`device_kind`]).
    #[serde(default, skip_serializing_if = "Kind::is_empty")]
    pub kind: Kind,
    /// A switch's or sensor's leg: the lower-case letter of the fixtures it controls.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub leg: String,
    /// The room a typical room's plan stamped it into (its circuits are that room's own).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub room: String,
    /// Its mounting height printed by it on a typical room's plan (`44" AFF`), inches to its
    /// middle, and the note and sheet it was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aff_in: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub aff_note: String,
    /// Where its kind came from when a legend row named it (`E-1 ELECTRICAL LEGEND: DUPLEX
    /// RECEPTACLE - NEMA 5-20R, UNO`), and the IFC class that row's kind is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind_source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ifc_class: String,
    /// The equipment it connects (`HP-3`), when its mark is that equipment's tag.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub equipment: String,
    /// The text printed round its mark on its sheet (a question about a mark nothing resolved
    /// shows it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub near: String,
    /// Not read off its own floor's plans: copied from the room it stacks with on another floor.
    /// Why (the room and floor it came from, and the rule). Empty: its own floor's plans show it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub derived: String,
    /// What it is by the documents when a check made it rather than a plan (`inferred`: only
    /// another trade's sheet draws it, Q6612), its basis in `derived`. Empty: drawn, or derived
    /// when `derived` is given.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub made: String,
    /// Properties a check gives it (`confidence` unsure, `proposed_type`, `proposed_circuit`, `proposed_control`),
    /// each with its value: written onto its element as rule values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<(String, String)>,
    /// The keynote its sheet tags it with (`E-9 keynote 4: <the note>`), when one is by its
    /// symbol and asks something of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keynote: String,
    /// Where its spot came from when not its own sheet's (the architecture's symbol, when its
    /// sheet's notes send locations there), with the spot its sheet drew. Empty: its sheet's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub located: String,
    /// The keynotes by its symbol that ask something of it (its features, mounting, ganging,
    /// pathway: [`super::keynotes::device_requirements`]), each `Q-9 keynote 4: <the note>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keynotes: Vec<String>,
    /// The devices a keynote says to gang share this key (its note, its marker, its room).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gang: String,
    /// Set beside the others of its gang (a keynote ganged them): where its plan drew it (its
    /// design place, drawing units) and why it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_at: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub moved: String,
    /// A luminaire whose plan draws only its connection: a junction box tagged with its type (a
    /// luminaire built into casework or millwork). What the plan draws and the rule that made
    /// it this luminaire. Empty: its plan draws the luminaire itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub connection: String,
    /// A notification appliance the approved fire alarm shop drawings give (Q6495): its
    /// address, circuit, candela, mounting and source, and the design device it superseded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_alarm: Option<FireAlarmFacts>,
    /// A device found by its drawing on a plan (Q6484): the symbol table's entry it is a copy of,
    /// how the print draws it and the library symbol it is shown with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<SymbolFacts>,
    /// Made from a label (a circuit label, a switch designation, a fixture mark with no symbol
    /// block): where that label is printed (drawing units), and how its spot was found from it
    /// (the leader's end, the nearest symbol, or the label's own point: [`super::labelspot`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_at: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub spot: String,
    /// The typical room's view (its sheet and title) it was stamped from into a room of the view's
    /// type. Empty: read for its own room (its floor's plan, or a view of its own room).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub template: String,
    /// How its view was laid into its room (stamped from a typical or one-room view): the turn,
    /// the fit's residual on the room's linework, a symmetric room's other turn and what chose.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub registration: String,
    /// Where its circuit and switch leg came from when its typical view's labels gave way: its
    /// room's own floor plan tags it (that floor's panel), the view's labels kept in the note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub circuit_basis: String,
    /// Why its typical view's circuit label is asked: no schedule row or plan of its room's level
    /// supports it (the view's panel feeds another floor).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub circuit_review: String,
    /// Read off an elevator pit plan (`pit`) or a hoistway (shaft) plan (`top`): it belongs in the
    /// hoistway's pit or at its top, not on the storey the view registered onto (Q6615); and
    /// that view (its sheet, number and title).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hoistway: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hoistway_view: String,
    /// The titled plan view of its sheet it was read in (its sheet, title and rectangle), where the
    /// build asks (Q6927: two tags of one view are two fixtures). Empty: not asked, or no titled
    /// view holds it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub read_in: String,
}

impl ReadDevice {
    /// The mark printed by its symbol, its tag (Q6684): none for a device found by its drawing
    /// alone, whose `tag` is only its kind's name (`RECEPTACLE`, `DATA_OUTLET`), printed nowhere.
    pub fn printed_mark(&self) -> Option<&str> {
        let tag = self.tag.trim();
        let kind_name = self.symbol.is_some() && tag.eq_ignore_ascii_case(self.kind.as_str().trim());
        (!tag.is_empty() && !kind_name).then_some(tag)
    }
}

/// What the symbol table says of a device found by its drawing ([`super::symtable`]).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SymbolFacts {
    /// The table's entry (`legend:e-001:duplex-receptacle`, `library:duplex-receptacle`).
    pub entry: String,
    /// `documented` (the set's legend, an answer, a person) or `derived` (the shared library).
    pub status: String,
    /// The drawing as the print draws it: its shape ([`super::symtable::signature`]).
    pub as_drawn: String,
    /// What the print's drawing is: its legend row's words, else the library symbol's name.
    pub drawn_as: String,
    /// The library symbol it is shown with (its kind's universal drawing); empty: the set's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shown_as: String,
    /// Where its print draws it: the sheet point of the drawing's middle.
    #[serde(default)]
    pub drawn_at: [f64; 2],
    /// Quarter turns from the entry's drawing, and the cue that confirmed it on its plan.
    #[serde(default)]
    pub turn: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cue: String,
}

/// What a fire alarm shop drawing says of one notification appliance ([`super::fashop`]).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FireAlarmFacts {
    /// `P2.N3.07`, and its notification circuit `P2.N3`; an initiating device's loop address
    /// (`L7.42`) and its loop (`L7`).
    pub address: String,
    pub circuit: String,
    /// An initiating device on a signalling line circuit (its circuit is a loop), not an appliance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loop_device: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candela: Option<u32>,
    /// `ceiling` or `wall` as its legend row says (empty: it doesn't).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mount: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default)]
    pub weatherproof: bool,
    /// The shop drawing and page, and its plan's title.
    pub source: String,
    /// Its legend row's description, and how its row was told (its symbol, or inferred).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub row: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub row_basis: String,
    /// The design plan's device it took the place of (its mark, sheet, spot, how far), empty
    /// when the design shows none there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub design: String,
    /// The device its legend row names (`fire_alarm.shop_kinds`: `monitor_module`,
    /// `door_holder`; Q6691); empty for a notification appliance.
    #[serde(default, skip_serializing_if = "Kind::is_empty")]
    pub kind: Kind,
}

/// A switch designation printed by a switch symbol, as (tag, leg): `D,b` a dimmer (`SD`) on leg
/// `b`, `3,a` a 3-way (`S3`) on leg `a`, `OS2,n` a sensor switch (`OS2`) on leg `n`, a lone `c` a
/// switch on leg `c` (tag empty: a sensor's leg when one is beside it, else a single-pole `S`).
/// A circuit (`G-1,b`) is none.
pub(crate) fn switch_designation(t: &str) -> Option<(String, String)> {
    let t = t.trim();
    let one_leg = |l: &str| l.len() == 1 && l.chars().all(|c| c.is_ascii_lowercase());
    if one_leg(t) {
        return Some((String::new(), t.to_string()));
    }
    let (code, leg) = t.rsplit_once(',')?;
    let (code, leg) = (code.trim(), leg.trim());
    if !one_leg(leg) || code.is_empty() || code.len() > 3 || !code.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return None;
    }
    let tag = match code {
        "OS" | "OS1" | "OS2" => code.to_string(),
        "1" => "S".to_string(),
        "T" => "SWT".to_string(),
        _ => format!("S{code}"),
    };
    Some((tag, leg.to_string()))
}

/// The spec level a device's level code names (`2` → `Level 2`, `R` → `Roof`), if one does.
fn named_level<'a>(sp: &'a cadaddy_walk3d::BuildingSpec, want: &str) -> Option<&'a cadaddy_walk3d::Level> {
    let want = want.trim();
    if want.is_empty() {
        return None;
    }
    // Resolve the device's raw level code to its canonical form, then match by canonical name.
    let canonical_want = cadaddy_walk3d::levels::canonical_level(want).map(|(c, _)| c);
    let w = want.to_ascii_uppercase();
    sp.levels.iter().find(|l| {
        let n = l.name.trim().to_ascii_uppercase();
        if n == w || n.ends_with(&format!(" {w}")) {
            return true;
        }
        // Match by canonical form: "R" → "ROOF" matches a level named "Roof".
        if let Some(ref cw) = canonical_want {
            let cn = cadaddy_walk3d::levels::canonical_level(&n).map(|(c, _)| c);
            if cn.as_deref() == Some(cw) {
                return true;
            }
        }
        false
    })
}

/// The model level a device belongs on: the spec level whose plan region holds it, else the
/// spec level named as its sheet's (`2` → `Level 2`), else its sheet's level named the way the
/// spec names its levels, else the spec's level for the whole drawing. Where several levels
/// share the region (a roof with no plan of its own takes the plan of the storey under it), the
/// one its own sheet names: a roof plan's device stays on the roof, never in the room under it.
fn device_level(sp: &cadaddy_walk3d::BuildingSpec, dv: &ReadDevice) -> String {
    let (x, y) = (dv.at[0], dv.at[1]);
    let holds = |l: &&cadaddy_walk3d::Level| {
        l.sheet.is_none() && l.region.is_some_and(|[x0, y0, x1, y1]| x >= x0.min(x1) && x <= x0.max(x1) && y >= y0.min(y1) && y <= y0.max(y1))
    };
    let regional: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(holds).collect();
    let named = named_level(sp, &dv.level);
    if let Some(first) = regional.first() {
        let own = named.filter(|n| regional.iter().any(|l| l.name == n.name));
        return own.unwrap_or(first).name.clone();
    }
    let want = dv.level.trim();
    if !want.is_empty() {
        return match named {
            Some(l) => l.name.clone(),
            // Named as the spec names its levels (`Level 2` beside `Level 1`).
            None if sp.levels.iter().any(|l| l.name.starts_with("Level ")) => format!("Level {want}"),
            None => want.to_string(),
        };
    }
    cadaddy_walk3d::level_at(&sp.levels, dv.at[0], dv.at[1]).or_else(|| sp.levels.first()).map_or_else(String::new, |l| l.name.clone())
}

/// What a device's BOM line calls it: `switch S3`; a mark no legend, schedule or known list
/// resolved says so (`UNRESOLVED device mark A`): a person answers its review question.
fn device_item(tag: &str) -> String {
    match device_kind(tag) {
        "device" => format!("{UNRESOLVED} {tag}"),
        k => format!("{k} {tag}"),
    }
}

/// How a luminaire built into casework or millwork is mounted (`mount`): in its casework, at the
/// height its documents give, never hung from the ceiling or set in a wall's face.
pub(crate) const CASEWORK_MOUNT: &str = "casework";

/// The start of an unresolved device's BOM item.
pub(crate) const UNRESOLVED: &str = "UNRESOLVED device mark";

/// Put `devices` in the drawing's building model as element tags on their levels (`kind`,
/// `type`, `device_type`, `circuit` when known, `sheet`, `symbol`), replacing the devices an
/// earlier read put there (tags made by hand or by other readers stay). The BOM and takeoff
/// count them from there. Errors when the drawing has no building model yet.
pub(crate) fn place_devices(s: &mut Session, devices: &[ReadDevice], cmd: &str) -> Result<Value> {
    let d = s.doc()?;
    let Some(text) = d.building_spec.as_deref().filter(|t| !t.trim().is_empty()) else {
        return Err(EngineError::Other(format!(
            "{cmd}: there is no building model to put the devices in yet: run bspec.draft {{store: true}} (or bim.build) first, then {cmd} {{preview: false}} again"
        )));
    };
    let mut sp = cadaddy_walk3d::BuildingSpec::from_json(text).map_err(|e| EngineError::Other(format!("{cmd}: {e}")))?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let before = sp.tags.len();
    sp.tags.retain(|t| !(t.id.starts_with("device:") && t.fields.contains_key("symbol")));
    let replaced = before - sp.tags.len();
    let mut ids: std::collections::HashSet<String> = sp.tags.iter().map(|t| t.id.clone()).collect();
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut inserted = 0usize;
    for dv in devices.iter().take(MAX_DEVICES) {
        let tag = dv.tag.trim();
        if tag.is_empty() || !dv.at.iter().all(|v| v.is_finite()) {
            continue;
        }
        let level = device_level(&sp, dv);
        let at_ft = [dv.at[0] / upf, dv.at[1] / upf];
        let base = format!("device:{level}:{:.1},{:.1}", at_ft[0], at_ft[1]);
        // Two marks on one symbol spot (a switch and its sensor) are two devices; so are one mark's
        // devices of two rooms there (mirrored units' thermostats on the wall they share).
        let id = if ids.contains(&base) { format!("{base}:{tag}") } else { base };
        let id = match (ids.contains(&id), dv.room.trim()) {
            (true, room) if !room.is_empty() => format!("{id}:{room}"),
            _ => id,
        };
        if !ids.insert(id.clone()) {
            continue;
        }
        // What its sheet or its submittal says it is (a fire alarm plan's `S`, a luminaire), else
        // what its mark says. A luminaire and a fire alarm detector are on the ceiling.
        let read = dv.kind.as_str().trim();
        let luminaire = matches!(read, "luminaire" | "wall luminaire");
        // A luminaire is a `device` element whatever another device its mark usually is (an `S`
        // the set's fixture schedule lists is no switch): its `device_kind` says luminaire.
        let kind = if luminaire {
            "device"
        } else if read.is_empty() {
            device_kind(tag)
        } else {
            read
        };
        let mut e = cadaddy_walk3d::tags::ElementTag { id, kind: kind.replace(' ', "_"), level: level.clone(), at_ft, ..Default::default() };
        e.set("type", tag, "plan");
        // The mark printed by its symbol is its tag too, its sheet the source (Q6684).
        if let Some(mark) = dv.printed_mark() {
            e.set("tag", mark, "plan");
        }
        let item = match read {
            "" | "device" => device_item(tag),
            "wall luminaire" => format!("luminaire {tag}"),
            "receptacle" => receptacle_item(tag),
            _ => format!("{read} {tag}"),
        };
        e.set(key::DEVICE_TYPE, item, "plan");
        // A smoke, heat or duct detector: `S`, `SD`, or its mark with a subscript (`SR`).
        let up = tag.to_ascii_uppercase();
        // (A shop drawing's device is what its legend row says: a `DH` is a door holder.)
        let detector = read == "fire alarm device"
            && up.chars().count() <= 2
            && up.starts_with(['S', 'H', 'D'])
            && dv.fire_alarm.as_ref().is_none_or(|f| f.kind.is_empty() || f.kind.as_str().ends_with("detector"));
        // A luminaire its plan draws only as the junction box it connects at is built into
        // casework or millwork: there, not at the ceiling, its connection said (Q6354).
        let casework = luminaire && !dv.connection.trim().is_empty();
        if casework {
            e.set("mount", CASEWORK_MOUNT, "plan");
            e.set("connection", dv.connection.clone(), "plan");
        } else if read == "wall luminaire" {
            e.set("mount", "wall", "submittal");
        } else if luminaire || detector {
            e.set("mount", "ceiling", if luminaire { "submittal" } else { "plan" });
        }
        if !dv.circuit.is_empty() {
            e.set(key::CIRCUIT, dv.circuit.clone(), "plan");
        }
        // A typical view's copy: the view it came from; its circuit from its room's own floor plan
        // (the view's labels in the note), or its view's label asked about.
        if !dv.template.is_empty() {
            e.set("typical_view", dv.template.clone(), "plan");
        }
        if !dv.registration.is_empty() {
            e.set("typical_view_fit", dv.registration.clone(), "plan");
        }
        if !dv.circuit_basis.is_empty() {
            e.set("circuit_basis", dv.circuit_basis.clone(), "plan");
        }
        if !dv.leg.is_empty() {
            e.set(key::SWITCH_LEG, dv.leg.clone(), "plan");
        }
        if !dv.kind_source.is_empty() {
            e.set(key::KIND_SOURCE, dv.kind_source.clone(), "legend");
        }
        if !dv.equipment.is_empty() {
            e.set("equipment", dv.equipment.clone(), "plan");
        }
        // A mark nothing resolved: what a person is asked about (its sheet, symbol and the text
        // printed round it).
        if Kind::Device.is(kind) && (read.is_empty() || Kind::Device.is(read)) {
            e.set("unresolved", if dv.near.is_empty() { "no text near it" } else { dv.near.as_str() }, "plan");
        }
        // A luminaire stays a `device` element by its mark; what it is, said for its readers.
        if luminaire {
            e.set(key::DEVICE_KIND, if read == "wall luminaire" { "wall_luminaire" } else { "luminaire" }, "submittal");
            e.set(key::IFC_CLASS, "IfcLightFixture", "submittal");
        }
        if !dv.ifc_class.is_empty() {
            e.set(key::IFC_CLASS, dv.ifc_class.clone(), "legend");
        }
        if matches!(read, "smoke_detector" | "heat_detector" | "ceiling_receptacle") {
            e.set("mount", "ceiling", "legend");
        }
        e.set("sheet", if dv.sheet.is_empty() { "current drawing" } else { dv.sheet.as_str() }, "plan");
        e.set("symbol", dv.handle.clone(), "plan");
        // Found by its drawing (Q6484): the print's drawing kept beside the library symbol it is
        // shown with, so a reviewer sees both.
        if let Some(sym) = &dv.symbol {
            let src = if sym.status == "derived" { "rule" } else { "legend" };
            e.set("symbol_entry", sym.entry.clone(), src);
            e.set("symbol_status", sym.status.clone(), src);
            e.set("symbol_as_drawn", sym.as_drawn.clone(), "plan");
            e.set("symbol_drawn_at", format!("{:.2},{:.2} on {}", sym.drawn_at[0], sym.drawn_at[1], dv.sheet), "plan");
            e.set("symbol_turn", sym.turn.to_string(), "plan");
            if !sym.shown_as.is_empty() {
                e.set("symbol_shown_as", sym.shown_as.clone(), "rule");
            }
            e.set(
                "symbol_note",
                if sym.shown_as.is_empty() {
                    format!("drawn on the print as {}, shown as drawn (the library draws no {kind})", sym.drawn_as)
                } else {
                    format!("drawn on the print as {}, shown as {}", sym.drawn_as, sym.shown_as)
                },
                "rule",
            );
        }
        // A typical room's device knows the room it was stamped into (its bath, its closet are
        // that room's, traced as a room or not).
        if !dv.room.is_empty() {
            e.set(key::ROOM, dv.room.clone(), "rule");
        }
        // Copied from the room it stacks with on another floor: said so, with the basis, so it
        // never passes for one its own floor's plans show.
        if !dv.derived.is_empty() {
            e.set("status", if dv.made.trim().is_empty() { super::waterfill::DERIVED } else { dv.made.trim() }, "rule");
            e.set("basis", dv.derived.clone(), "rule");
        }
        for (k, v) in dv.notes.iter().take(MAX_DEVICE_NOTES) {
            if !k.trim().is_empty() && !v.trim().is_empty() {
                e.set(k.trim(), v.clone(), "rule");
            }
        }
        // The keynote its sheet tags it with; a piece of equipment's receptacle takes what the
        // note asks of it (its rating, poles, orientation and place), the note its source.
        if !dv.keynote.is_empty() {
            e.set(key::KEYNOTE, dv.keynote.clone(), "note");
        }
        if let Some(r) = super::keynotes::equipment_receptacle(&dv.keynote).filter(|_| kind.contains("receptacle")) {
            let unit = if dv.equipment.is_empty() { r.named.clone() } else { dv.equipment.clone() };
            e.set(key::DEVICE_TYPE, r.describe(&unit), "note");
            e.set("description", r.describe(&unit), "note");
            e.set("receptacle_for", unit, "note");
            if let Some(v) = r.rating() {
                e.set("rating", v, "note");
            }
            if let Some(c) = r.configuration() {
                e.set("configuration", format!("NEMA {c}"), "note");
            }
            if let Some(p) = r.poles {
                e.set("poles", p.to_string(), "note");
            }
            if r.horizontal {
                e.set("orientation", "horizontal", "note");
            }
            if r.under_unit && !dv.equipment.is_empty() {
                e.set("placement", if r.sub_base { "under the unit, in its sub-base" } else { "under the unit" }, "note");
            }
            // The note makes it a unit's, and no such unit in its room is by where its plan puts
            // it (none there, or one farther off than it is long): asked, left as drawn.
            if dv.equipment.is_empty() {
                e.set(
                    "review",
                    format!(
                        "its keynote makes it the receptacle of a {}; no such unit in its room by where its plan puts it (none, or one farther off than the unit is long): left as drawn, which is right is asked",
                        r.named
                    ),
                    "rule",
                );
            }
        }
        // Its typical view's circuit label no schedule row or plan of its level supports: asked
        // (beside any other question about it).
        if !dv.circuit_review.is_empty() {
            let review = match e.fields.get("review").map(|f| f.value.clone()).filter(|v| !v.is_empty()) {
                Some(other) => format!("{other}; {}", dv.circuit_review),
                None => dv.circuit_review.clone(),
            };
            e.set("review", review, "rule");
        }
        // Its spot when another document's gives it (the electrical plan's spot kept in the note).
        if !dv.located.is_empty() {
            e.set("location_note", dv.located.clone(), "note");
        }
        // Made from a label: how its spot was found from the label (Q6337).
        if !dv.spot.is_empty() {
            e.set("location_basis", dv.spot.clone(), "rule");
        }
        // What the keynotes by its symbol ask of it (features, mounting, ganging, its
        // low-voltage conduit), each with the keynote as its source.
        if !dv.keynotes.is_empty() {
            super::keynotes::apply_to_tag(&mut e, kind, &dv.keynotes, &dv.gang);
        }
        // Ganged by its plan with no keynote saying so (the architecture's plan letters one gang
        // under one note, Q6675): the key its gang shares.
        if !dv.gang.is_empty() && !e.fields.contains_key(key::GANG_WITH) {
            e.set(key::GANG_WITH, dv.gang.clone(), "plan");
        }
        // Set beside its gang: where its plan drew it kept beside, with why.
        if let Some(p) = dv.drawn_at.filter(|_| !dv.moved.is_empty()) {
            e.set("design_at", format!("{:.2},{:.2}", p[0] / upf, p[1] / upf), "plan");
            e.set("correction", dv.moved.clone(), "rule");
        }
        // A casework luminaire: where it stands and why. Laid out by the architecture's casework
        // detail (derived from its dimensions), else at the box its electrical plan draws.
        if casework {
            if dv.drawn_at.is_some() && !dv.moved.is_empty() {
                e.set("position_provenance", "derived", "rule");
                e.set("position_basis", dv.moved.clone(), "rule");
            } else {
                e.set("position_provenance", "drawn", "plan");
                e.set(
                    "position_basis",
                    "at the junction box its electrical plan draws (no casework detail dimensions it: the plan's spot is diagrammatic)",
                    "plan",
                );
            }
        }
        // A fire alarm device the approved fire alarm shop drawing gives: its address, circuit
        // (a loop device's signalling line circuit is the one its address names), candela,
        // mounting and kind, the shop drawing its source; the design device it took the place of
        // kept beside (Q6495, Q6691).
        if let Some(fa) = &dv.fire_alarm {
            if !fa.address.is_empty() {
                e.set("address", fa.address.clone(), "submittal");
            }
            if !fa.circuit.is_empty() {
                e.set(if fa.loop_device { "slc_circuit" } else { "nac_circuit" }, fa.circuit.clone(), "submittal");
            }
            if !fa.kind.is_empty() {
                e.set("fa_device_kind", fa.kind.clone(), "submittal");
            }
            if let Some(cd) = fa.candela {
                e.set("candela", format!("{cd} cd"), "submittal");
            }
            if !fa.mount.is_empty() {
                e.set("mount", fa.mount.clone(), "submittal");
            }
            if !fa.model.is_empty() {
                e.set("model", fa.model.clone(), "submittal");
            }
            if fa.weatherproof {
                e.set("weatherproof", "yes", "submittal");
            }
            if !fa.row.is_empty() {
                e.set("legend", fa.row.clone(), "submittal");
                e.set(key::DEVICE_TYPE, fa.row.to_ascii_lowercase(), "submittal");
            }
            e.set("shop_drawing", fa.source.clone(), "submittal");
            e.set("position_provenance", "drawn", "submittal");
            e.set("position_basis", format!("the approved fire alarm shop drawing {} supersedes the design symbols", fa.source), "submittal");
            if !fa.row_basis.is_empty() {
                e.set("kind_basis", fa.row_basis.clone(), "submittal");
            }
            if !fa.design.is_empty() {
                e.set("design_device", fa.design.clone(), "plan");
            }
        }
        // Read off an elevator pit or hoistway plan: its part of the hoistway (placed there below).
        if !dv.hoistway.is_empty() {
            e.set("hoistway_part", dv.hoistway.clone(), "plan");
            e.set("hoistway_view", dv.hoistway_view.clone(), "plan");
        }
        // Its height as printed by it on its typical room's plan.
        if let Some(h) = dv.aff_in.filter(|h| h.is_finite() && *h > 0.0 && *h < 240.0) {
            e.set(key::MOUNT_HEIGHT_IN, format!("{h}"), "note");
            if !dv.aff_note.is_empty() {
                e.set(key::MOUNT_HEIGHT_NOTE, dv.aff_note.clone(), "note");
            }
        }
        sp.tags.push(e);
        *by_type.entry(tag.to_string()).or_default() += 1;
        *by_level.entry(level).or_default() += 1;
        inserted += 1;
    }
    // The devices of a hoistway's pit or top: there, not on the storey their view registered onto
    // (Q6615).
    let hoistway = super::hoistway::relocate(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({"inserted": inserted, "replaced": replaced, "by_type": by_type, "by_level": by_level, "hoistway": hoistway}))
}

/// The devices an earlier read put in the drawing's model: how many, by level and type.
pub(crate) fn model_device_counts(d: &cadaddy_doc::Drawing) -> Value {
    let spec = d.building_spec.as_deref().and_then(|t| cadaddy_walk3d::BuildingSpec::from_json(t).ok());
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    let mut n = 0usize;
    for t in spec.iter().flat_map(|sp| sp.tags.iter()).filter(|t| t.id.starts_with("device:") && t.fields.contains_key("symbol")) {
        n += 1;
        *by_level.entry(t.level.clone()).or_default() += 1;
        *by_type.entry(t.fields.get("type").map_or_else(String::new, |f| f.value.clone())).or_default() += 1;
    }
    json!({"count": n, "by_level": by_level, "by_type": by_type})
}

// ─── envelope.read ───────────────────────────────────────────────────────────

fn run_envelope_read(s: &mut Session, p: &Value) -> Result<Value> {
    let apply = bool_or(p, "apply", false);
    let page = p.get("page").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;

    let pr = match project(s) {
        Ok(p) => p,
        Err(_) => {
            return Ok(no_project("envelope", json!({"takeoff": [], "flags": [], "spec_read": false, "notes": []})));
        }
    };

    let a_sheets: Vec<&mep_printset::SheetEntry> = pr.sheets.iter().filter(|s| s.discipline == "A").collect();

    // The printset DXF loading pipeline is wired through printset.open/classify (Q5128).
    // Until the DXF byte loader lands, report the sheet count and structure.
    Ok(json!({
        "takeoff": [],
        "takeoff_total": 0,
        "flags": [],
        "spec_read": false,
        "notes": [],
        "sheets_read": a_sheets.len(),
        "page": page,
        "pages": 0,
        "applied": apply,
        "message": if a_sheets.is_empty() {
            "no A-discipline sheets in the print set; classify the print set first (printset.classify)"
        } else {
            "envelope reader wired; DXF sheet loading through the printset pipeline pending (Q5128)"
        },
    }))
}

/// An air terminal's kind and air system: by its type mark's letters
/// (`equipment.air_device_system`: `SD-1` supply, `RG-1` return, `EG-1` exhaust), else by its
/// symbol's kind (`supply_diffuser`, `return_grille`, `exhaust_grille`).
pub(crate) fn terminal_kind_of(symbol_kind: &str, mark: &str) -> (String, &'static str) {
    let by_symbol = match symbol_kind {
        "supply_diffuser" => "SA",
        "return_grille" => "RA",
        "exhaust_grille" => "EA",
        _ => "M-DUCT",
    };
    let letters: String = mark.trim().to_ascii_uppercase().chars().take_while(char::is_ascii_alphabetic).collect();
    let by_mark = (!letters.is_empty()).then(|| cadaddy_mepfix::wordrules::pair_value("equipment.air_device_system", &letters)).flatten();
    match by_mark {
        Some(sys) if sys != by_symbol => {
            let kind = match sys {
                "SA" => "supply_diffuser",
                "RA" => "return_grille",
                "EA" => "exhaust_grille",
                _ => symbol_kind,
            };
            (kind.to_string(), sys)
        }
        _ => (symbol_kind.to_string(), by_symbol),
    }
}

#[cfg(test)]
mod tests {
    /// A roof with no plan of its own takes the plan region of the storey under it (Q6313): a
    /// device its roof plan reads stays on the roof, never in the room under it; a device of the
    /// storey's own plan stays on the storey; with no level code the first level holding it.
    #[test]
    fn a_roof_device_stays_on_the_roof_when_the_roof_borrows_the_plan_under_it() {
        let region = Some([1000.0, 0.0, 2000.0, 800.0]);
        let lv = |name: &str, el: f64| cadaddy_walk3d::Level {
            name: name.into(),
            elevation_ft: el,
            height_ft: 10.0,
            ceiling_ft: 8.0,
            region,
            base: None,
            attr: None,
            sheet: None,
        };
        let sp = cadaddy_walk3d::BuildingSpec { levels: vec![lv("Level 3", 20.0), lv("Roof", 30.0)], ..Default::default() };
        let dv =
            |level: &str| super::ReadDevice { tag: "HP".into(), at: [1500.0, 400.0], sheet: "E-9".into(), level: level.into(), ..Default::default() };
        assert_eq!(super::device_level(&sp, &dv("R")), "Roof");
        assert_eq!(super::device_level(&sp, &dv("ROOF")), "Roof");
        assert_eq!(super::device_level(&sp, &dv("3")), "Level 3");
        assert_eq!(super::device_level(&sp, &dv("")), "Level 3");
        // A level the region doesn't hold doesn't win over the region's.
        let other = super::ReadDevice { at: [1500.0, 400.0], level: "7".into(), ..dv("") };
        assert_eq!(super::device_level(&sp, &other), "Level 3");
    }

    #[test]
    fn a_switchs_legend_designations_name_it() {
        let d: std::collections::BTreeMap<String, String> = [
            ("2", "2 POLE"),
            ("3", "3-WAY"),
            ("D", "DIMMER- REFER TO LIGHTING CONTROLS SCHEDULE"),
            ("OR", "LIGHTING OVERRIDE- REFER TO LIGHTING CONTROLS SCHEDULE"),
            ("OS2", "WALL MOUNTED OCCUPANCY SENSOR WSXA-PDT-D"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let item = |tag: &str, kind: &str| super::legend_item(tag, kind, &d).map(|i| (i.0, i.2));
        assert_eq!(item("S3", "switch"), Some(("switch, 3-way".into(), None)));
        assert_eq!(item("SD", "switch"), Some(("switch, dimmer".into(), None)));
        assert_eq!(item("S3D", "switch"), Some(("switch, 3-way, dimmer".into(), None)));
        assert_eq!(item("SOR", "switch"), Some(("switch, lighting override".into(), None)));
        assert_eq!(item("OS2", "occupancy_sensor"), Some(("wall mounted occupancy sensor WSXA-PDT-D".into(), Some("WSXA-PDT-D".into()))));
        // A plain switch, a designation the legend doesn't give, a non-switch: nothing.
        assert_eq!(item("S", "switch"), None);
        assert_eq!(item("SX", "switch"), None);
        assert_eq!(item("S3", "receptacle"), None);
        // Onto the model's devices, from the legend.
        let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
            r#"{"version": 1, "units_per_foot": 12, "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10}], "tags": [
                {"id": "device:Level 1:1.0,1.0", "kind": "switch", "level": "Level 1", "at_ft": [1, 1], "fields": {"type": {"value": "S3", "source": "plan"}}},
                {"id": "device:Level 1:2.0,1.0", "kind": "occupancy_sensor", "level": "Level 1", "at_ft": [2, 1], "fields": {"type": {"value": "OS2", "source": "plan"}}},
                {"id": "device:Level 1:3.0,1.0", "kind": "switch", "level": "Level 1", "at_ft": [3, 1], "fields": {"type": {"value": "S", "source": "plan"}}}
            ]}"#,
        )
        .expect("spec");
        assert_eq!(super::legend_onto_devices(&mut sp, &d), 2);
        let os = sp.tags.iter().find(|t| t.id == "device:Level 1:2.0,1.0").expect("os2");
        assert_eq!((os.fields["catalog"].value.as_str(), os.fields["device_type"].source.as_str()), ("WSXA-PDT-D", "legend"));
    }

    #[test]
    fn a_receptacle_by_a_sink_is_a_gfci() {
        let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
            r#"{"version": 1, "units_per_foot": 12, "levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10}], "tags": [
                {"id": "device:Level 2:10.0,10.0", "kind": "plumbing_fixture", "level": "Level 2", "at_ft": [10, 10], "fields": {"type": {"value": "P-2", "source": "plan"}}},
                {"id": "device:Level 2:40.0,10.0", "kind": "plumbing_fixture", "level": "Level 2", "at_ft": [40, 10], "fields": {"type": {"value": "P-1", "source": "plan"}}},
                {"id": "device:Level 2:13.0,10.0", "kind": "receptacle", "level": "Level 2", "at_ft": [13, 10], "fields": {"type": {"value": "REC", "source": "plan"}, "tamper_resistant": {"value": "NEC 406.12", "source": "rule"}}},
                {"id": "device:Level 2:12.0,12.0", "kind": "receptacle", "level": "Level 2", "at_ft": [12, 12], "fields": {"type": {"value": "GFCI", "source": "plan"}}},
                {"id": "device:Level 2:20.0,10.0", "kind": "receptacle", "level": "Level 2", "at_ft": [20, 10], "fields": {"type": {"value": "REC", "source": "plan"}}},
                {"id": "device:Level 2:41.0,10.0", "kind": "receptacle", "level": "Level 2", "at_ft": [41, 10], "fields": {"type": {"value": "REC", "source": "plan"}}}
            ]}"#,
        )
        .expect("spec");
        let rows = vec![
            cadaddy_mepfix::fixture_schedule::ScheduledFixture {
                tag: "P-1".into(),
                fixture: "WATER CLOSET".into(),
                manufacturer: "PROFLO".into(),
                ..Default::default()
            },
            cadaddy_mepfix::fixture_schedule::ScheduledFixture {
                tag: "P-2".into(),
                fixture: "LAVATORY".into(),
                model: "447961".into(),
                ..Default::default()
            },
        ];
        assert_eq!(super::plumbing_onto_fixtures(&mut sp, &rows, &Default::default()), 2);
        let field = |id: &str, k: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get(k)).map(|f| f.value.clone());
        assert_eq!(field("device:Level 2:10.0,10.0", "device_type").as_deref(), Some("lavatory P-2"));
        assert_eq!(field("device:Level 2:10.0,10.0", "model").as_deref(), Some("447961"));
        // 3' from the lavatory: a GFCI (and still tamper-resistant); marked GFCI already, 10' away,
        // or by a water closet: left alone.
        assert_eq!(super::gfci_by_sinks(&mut sp), (1, 1));
        let field = |id: &str, k: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get(k)).map(|f| f.value.clone());
        assert_eq!(field("device:Level 2:13.0,10.0", "device_type").as_deref(), Some("GFCI receptacle, tamper-resistant"));
        assert_eq!(field("device:Level 2:12.0,12.0", "device_type"), None);
        assert_eq!(field("device:Level 2:20.0,10.0", "device_type"), None);
        assert_eq!(field("device:Level 2:41.0,10.0", "device_type"), None);
    }

    #[test]
    fn a_guest_rooms_receptacles_are_tamper_resistant() {
        use cadaddy_geom::Vec2;
        let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
            r#"{"version": 1, "units_per_foot": 12, "levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10}], "tags": [
                {"id": "device:Level 2:5.0,5.0", "kind": "receptacle", "level": "Level 2", "at_ft": [5, 5], "fields": {"type": {"value": "REC", "source": "plan"}}},
                {"id": "device:Level 2:6.0,5.0", "kind": "receptacle", "level": "Level 2", "at_ft": [6, 5], "fields": {"type": {"value": "GFCI", "source": "plan"}}},
                {"id": "device:Level 2:7.0,5.0", "kind": "receptacle", "level": "Level 2", "at_ft": [7, 5], "fields": {"type": {"value": "TR", "source": "plan"}}},
                {"id": "device:Level 2:8.0,5.0", "kind": "switch", "level": "Level 2", "at_ft": [8, 5], "fields": {"type": {"value": "S", "source": "plan"}}},
                {"id": "device:Level 2:50.0,5.0", "kind": "receptacle", "level": "Level 2", "at_ft": [50, 5], "fields": {"type": {"value": "REC", "source": "plan"}}},
                {"id": "device:Level 2:20.2,9.0", "kind": "receptacle", "level": "Level 2", "at_ft": [20.2, 9], "fields": {"type": {"value": "REC", "source": "plan"}}},
                {"id": "device:Level 2:20.6,9.0", "kind": "receptacle", "level": "Level 2", "at_ft": [20.6, 9], "fields": {"type": {"value": "REC", "source": "plan"}}}
            ]}"#,
        )
        .expect("spec");
        // Guest room 201 on level 2: 0..20' x 0..15' (its east wall 20'..20.75').
        let room = vec![Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0), Vec2::new(240.0, 180.0), Vec2::new(0.0, 180.0)];
        assert_eq!(super::tamper_resistant_in_rooms(&mut sp, &[("2".to_string(), room)]), (3, 1));
        let item =
            |id: &str| sp.tags.iter().find(|t| t.id == id).and_then(|t| t.fields.get("device_type")).map(|f| (f.value.clone(), f.source.clone()));
        assert_eq!(item("device:Level 2:5.0,5.0"), Some(("duplex receptacle, tamper-resistant".to_string(), "rule".to_string())));
        assert_eq!(item("device:Level 2:6.0,5.0").map(|i| i.0), Some("GFCI receptacle, tamper-resistant".to_string()));
        // Marked TR already, a switch, and a receptacle outside the room: left alone.
        assert_eq!(item("device:Level 2:7.0,5.0"), None);
        assert_eq!(item("device:Level 2:8.0,5.0"), None);
        assert_eq!(item("device:Level 2:50.0,5.0"), None);
        // Drawn on the room's face of its wall: the room's; on the wall's far face: not.
        assert_eq!(item("device:Level 2:20.2,9.0").map(|i| i.0), Some("duplex receptacle, tamper-resistant".to_string()));
        assert_eq!(item("device:Level 2:20.6,9.0"), None);
    }

    #[test]
    fn a_receptacles_designations_name_its_item() {
        assert_eq!(super::receptacle_item("REC"), "duplex receptacle");
        assert_eq!(super::receptacle_item("GFCI"), "GFCI receptacle");
        assert_eq!(super::receptacle_item("GFCI/WP"), "GFCI receptacle, weatherproof");
        assert_eq!(super::receptacle_item("TR/USB"), "duplex receptacle, tamper-resistant, USB");
    }

    #[test]
    fn switch_designations_name_the_switch_and_its_leg() {
        let d = |t: &str| super::switch_designation(t);
        assert_eq!(d("D,b"), Some(("SD".into(), "b".into())));
        assert_eq!(d("3,a"), Some(("S3".into(), "a".into())));
        assert_eq!(d("OS2,n"), Some(("OS2".into(), "n".into())));
        assert_eq!(d("c"), Some((String::new(), "c".into())));
        assert_eq!(d("G-1,b"), None, "a circuit and its leg");
        assert_eq!(d("LP-3,5"), None);
        assert_eq!(d("A"), None);
        assert_eq!(d("ab"), None);
    }

    #[test]
    fn an_air_devices_mark_says_which_air_it_moves_over_its_symbol() {
        assert_eq!(super::terminal_kind_of("return_grille", "SD-4"), ("supply_diffuser".to_string(), "SA"));
        assert_eq!(super::terminal_kind_of("supply_diffuser", "RG-1"), ("return_grille".to_string(), "RA"));
        assert_eq!(super::terminal_kind_of("supply_diffuser", "EG-1"), ("exhaust_grille".to_string(), "EA"));
        // A mark whose letters say nothing (`A1`), or none: the symbol's kind.
        assert_eq!(super::terminal_kind_of("return_grille", "A1"), ("return_grille".to_string(), "RA"));
        assert_eq!(super::terminal_kind_of("exhaust_grille", ""), ("exhaust_grille".to_string(), "EA"));
    }
}
