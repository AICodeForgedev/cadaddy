//! BIM build: the plans searched for the set's symbol table, each sheet and each hit (Q6484).

use super::*;
use cadaddy_mepfix::key;

/// What [`plan_symbols`] did (Q6484): the devices it found on the plans, the table's counts per
/// row and per sheet, the plans it searched, the plain outlines left out for want of a second
/// cue, the copies of devices read already, the legend rows no plan draws, the questions it
/// asked, the table's changes and size, and whether its time ran out.
#[derive(Default)]
pub(super) struct PlanSymbols {
    pub(super) added: Vec<super::readers::ReadDevice>,
    pub(super) report: super::symtable::Report,
    pub(super) sheets: usize,
    pub(super) uncued: usize,
    pub(super) read_already: usize,
    pub(super) known_not_devices: usize,
    /// Copies of power or fire alarm drawings on a low-voltage plan: its background, not devices.
    pub(super) other_trade: usize,
    /// Copies of a shared-library drawing with a luminaire schedule's mark printed by them:
    /// luminaires of that type, whatever the library calls the drawing (Q6701).
    pub(super) by_schedule_mark: usize,
    /// Copies on an overall plan inside a registered enlarged plan's boundary of a device the
    /// enlarged plan shows there: the enlarged plan is the authority there, its devices counted
    /// already (Q6767, [`enlarged_copies`]).
    pub(super) enlarged_authority: usize,
    /// Those copies by kind and overall plan (`receptacle on E-101`).
    pub(super) enlarged_by: BTreeMap<String, usize>,
    pub(super) zero_rows: Vec<String>,
    pub(super) asked: usize,
    pub(super) calibrated: usize,
    pub(super) entries: usize,
    pub(super) timed_out: bool,
    /// Copies typed by their legend's key printed by them (fix-lv-keyed-marks-beside-drawing).
    pub(super) keyed: usize,
    /// Copies whose circuit is the label a leader from it ends on them by, the copies whose
    /// circuit is the label nearest them (no leader), and the circuit labels on the plans searched
    /// that named no device: none of these copies took them, no leader of theirs ends on a device
    /// and no device read already carries their circuit (Q6884).
    pub(super) circuits_by_leader: usize,
    pub(super) circuits_by_distance: usize,
    pub(super) circuit_labels_unread: usize,
}

/// Whether a device read already is a copy's of a symbol table entry of `kind` by its kind: the
/// same kind, or receptacles both (a duplex and a quad, a GFCI).
pub(super) fn same_symbol_kind(read: &str, kind: &str) -> bool {
    read.eq_ignore_ascii_case(kind) || (read.contains("receptacle") && kind.contains("receptacle"))
}

/// Enlarged views a sheet's symbol search takes in beside the part of the sheet it reads, at most.
pub(super) const MAX_EXTRA_VIEWS: usize = 40;

/// How near an enlarged view's device of its kind an overall plan's copy found by its drawing is
/// to be that device, feet (Q6873: "about 1 ft", with the view's registration a little off).
pub(super) const ENLARGED_COPY_FT: f64 = 1.5;

/// The overall plans' copies of the devices a registered enlarged view shows (Q6767, Q6873): a
/// device [`plan_symbols`] found inside the view's boundary on its overall plan is dropped as a
/// copy only where the view shows a device of the same kind ([`copy_kinds`]: of its trade, as two
/// readers may name one symbol otherwise) within [`ENLARGED_COPY_FT`] of it
/// (one the devices stage moved there, or one found by its drawing on the view and put there by
/// its fit). A kind the view doesn't show, or a spot where it shows none, keeps the overall plan's
/// device: a plan registered as another's enlarged view never takes a whole sheet's devices with
/// it. Counted by sheet and kind.
pub(super) fn enlarged_copies(job: &mut GuidedJob, views: &[EnlargedCopyView], typical: &TypicalMarks, upf: f64, out: &mut PlanSymbols) {
    if views.is_empty() || out.added.is_empty() {
        return;
    }
    let tol = ENLARGED_COPY_FT * upf;
    let near = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= tol;
    // (the device left out: the one it is, its kind)
    let mut gone: BTreeMap<usize, (String, String)> = BTreeMap::new();
    // Each view's devices on its overall plan: (kind, where, handle).
    let mut shown: Vec<Vec<(String, [f64; 2], String)>> = vec![Vec::new(); views.len()];
    for (v, list) in views.iter().zip(shown.iter_mut()) {
        let own = |sheet: &str| cadaddy_mepfix::printlinks::norm_sheet(sheet.split('/').next().unwrap_or(sheet)) == v.sheet;
        // The view's devices the devices stage read and moved onto the overall plan.
        for dv in job.devices.iter().chain(typical.added.iter()).filter(|dv| own(&dv.sheet) && v.covers(&v.overall, dv.at)) {
            list.push((super::unitmarks::kind_of(dv), dv.at, dv.handle.clone()));
        }
        for dv in &out.added {
            if let Some(at) = v.place(&dv.sheet, dv.at) {
                list.push((super::unitmarks::kind_of(dv), at, dv.handle.clone()));
            }
        }
    }
    for (i, dv) in out.added.iter().enumerate() {
        let kind = super::unitmarks::kind_of(dv);
        let gap = |at: &[f64; 2]| (at[0] - dv.at[0]).hypot(at[1] - dv.at[1]);
        let of = views
            .iter()
            .zip(&shown)
            .filter(|(v, _)| v.covers(&dv.sheet, dv.at))
            .flat_map(|(_, list)| list.iter())
            .filter(|(k, at, h)| copy_kinds(k, &kind) && *h != dv.handle && near(at, &dv.at))
            .min_by(|a, b| gap(&a.1).total_cmp(&gap(&b.1)));
        if let Some((_, _, h)) = of {
            gone.insert(i, (h.clone(), kind));
        }
    }
    if gone.is_empty() {
        return;
    }
    for (i, (of, kind)) in &gone {
        let Some(dv) = out.added.get(*i) else { continue };
        let why = format!("an enlarged plan shows this {kind} at its spot: the overall plan's copy on {} is left out", dv.sheet);
        fate(job, &dv.handle, MarkFate::duplicate(kind, of, &why));
        out.enlarged_authority += 1;
        *out.enlarged_by.entry(format!("{kind} on {}", dv.sheet)).or_default() += 1;
        if let Some(c) = out.report.by_sheet.get_mut(&dv.sheet) {
            c[1] = c[1].saturating_sub(1);
        }
    }
    let mut i = 0usize;
    out.added.retain(|_| {
        let keep = !gone.contains_key(&i);
        i += 1;
        keep
    });
}

/// A device read already on a sheet, as [`plan_symbols`] matches its copies to it: where it is,
/// its mark, its kind, and whether a copy was taken for it.
pub(super) struct ReadMark {
    pub(super) at: [f64; 2],
    pub(super) tag: String,
    pub(super) kind: String,
    /// The circuit it was read with (a receptacle read from its circuit label: that label).
    pub(super) circuit: String,
    /// The symbol block it was read from (upper-case hex), if any.
    pub(super) handle: String,
    pub(super) taken: bool,
}

/// The device read already that a copy of `e` found at `at` (`size` big) is: the nearest one no
/// other copy took, of the entry's kind or marked with its lettering, within a tag's reach.
/// Whether a symbol table entry is a low-voltage device's: not a fire alarm device, and its legend
/// row is in a low-voltage table, its kind is a low-voltage outlet's
/// ([`super::keynotes::lv_kind`]), or it is a communications or audio-visual appliance (a camera,
/// an access point, a speaker).
pub(super) fn low_voltage_entry(e: &super::symtable::Entry) -> bool {
    // A fire alarm device (an alarm, a detector) is the fire alarm plans' even when a low-voltage
    // table lists it.
    let fire_alarm = matches!(e.ifc.as_str(), "IfcAlarm" | "IfcSensor");
    !fire_alarm
        && (e.low_voltage || super::keynotes::lv_kind(&e.kind) || matches!(e.ifc.as_str(), "IfcCommunicationsAppliance" | "IfcAudioVisualAppliance"))
}

pub(super) fn read_mark_for<'a>(marks: &'a mut [ReadMark], e: &super::symtable::Entry, at: [f64; 2], size: f64) -> Option<&'a mut ReadMark> {
    let reach = super::symtable::TAG_REACH * size;
    marks
        .iter_mut()
        .filter(|m| {
            !m.taken
                && (m.kind == e.kind
                    || e.letters.iter().any(|l| l.trim().eq_ignore_ascii_case(&m.tag))
                    || e.keys.iter().any(|k| k.mark.eq_ignore_ascii_case(&m.tag)))
        })
        .map(|m| ((m.at[0] - at[0]).hypot(m.at[1] - at[1]), m))
        .filter(|(d, _)| d.is_finite() && *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

/// The device read already from a circuit label that a copy of `e` found at `at` is (Q6707): the
/// nearest one no other copy took within `reach`, of the entry's kind (a receptacle of any kind
/// for a receptacle's copy), read with the label `label` the copy takes as its circuit; with
/// none (its label is printed farther off than the copy's own reach), read with any label.
pub(super) fn read_by_label<'a>(
    marks: &'a mut [ReadMark],
    e: &super::symtable::Entry,
    at: [f64; 2],
    label: Option<&str>,
    reach: f64,
) -> Option<&'a mut ReadMark> {
    let label = label.map(|l| l.trim().to_ascii_uppercase());
    let receptacle = |k: &str| k.contains("receptacle");
    marks
        .iter_mut()
        .filter(|m| {
            !m.taken
                && !m.circuit.is_empty()
                && label.as_ref().is_none_or(|l| m.circuit == *l)
                && (m.kind == e.kind || (receptacle(&m.kind) && receptacle(&e.kind)))
        })
        .map(|m| ((m.at[0] - at[0]).hypot(m.at[1] - at[1]), m))
        .filter(|(d, _)| d.is_finite() && *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

/// A device read from a circuit label is a copy's within this many of the copy's sizes (the label
/// is within three of them, and the device is put by its label).
pub(super) const LABEL_READ_REACH: f64 = 4.0;

/// A luminaire type a mark printed on a plan names: its kind (`luminaire`, `wall luminaire`) and
/// the document that lists it.
pub(super) struct ScheduledMark {
    pub(super) kind: &'static str,
    pub(super) source: String,
}

/// The luminaire types the set lists, by mark (upper case) (Q6701): its fixture schedules' rows
/// (on `pages`, the sheets its legends may be on) and its lighting submittals' types.
pub(super) fn scheduled_luminaire_marks(pages: &[(String, cadaddy_doc::Drawing)], job: &GuidedJob) -> BTreeMap<String, ScheduledMark> {
    let (types, _) = fixture_schedule(pages, &|_| true, &plan_device_tags(job));
    let wall = |m: &str| job.wall_luminaire_types.iter().any(|w| w.trim().eq_ignore_ascii_case(m));
    let kind_of = |m: &str| if wall(m) { "wall luminaire" } else { "luminaire" };
    let mut out: BTreeMap<String, ScheduledMark> = types
        .iter()
        .map(|t| t.tag.trim().to_ascii_uppercase())
        .zip(types.iter().map(|t| format!("{}: {} {}", t.source, t.tag.trim(), t.description.trim()).trim().to_string()))
        .filter(|(m, _)| !m.is_empty())
        .map(|(m, source)| (m.clone(), ScheduledMark { kind: kind_of(&m), source }))
        .collect();
    for m in job
        .luminaire_types
        .iter()
        .chain(&job.wall_luminaire_types)
        .map(|m| cadaddy_walk3d::marks::bare_mark(m).to_ascii_uppercase())
        .filter(|m| !m.is_empty())
    {
        let source = format!("lighting submittal: {m}");
        out.entry(m.clone()).or_insert(ScheduledMark { kind: kind_of(&m), source });
    }
    out
}

/// The luminaire schedule's mark a symbol's import gave it (Q6701): the `TAG` of the block the
/// PDF import made of its drawing, the mark printed by it.
pub(super) fn tagged_mark_of<'a>(
    d: &cadaddy_doc::Drawing,
    handles: &[u64],
    scheduled: &'a BTreeMap<String, ScheduledMark>,
) -> Option<(String, &'a ScheduledMark)> {
    handles.iter().take(MAX_TAGGED_HANDLES).find_map(|h| {
        let e = d.entity(cadaddy_doc::Handle(*h))?;
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { return None };
        ins.attribs.iter().filter(|a| a.tag.eq_ignore_ascii_case("TAG")).find_map(|a| {
            let mark = cadaddy_walk3d::marks::bare_mark(&a.text.value).to_ascii_uppercase();
            scheduled.get(&mark).map(|m| (mark, m))
        })
    })
}

/// The marks a sheet's symbol blocks carry as their `TAG` (the PDF import puts the mark printed by
/// a repeated drawing there, sometimes into a neighbour's block): each a text where it is printed,
/// with the handle of the symbol block carrying it (upper-case hex).
pub(super) fn tag_texts_of_blocks(d: &cadaddy_doc::Drawing) -> Vec<(cadaddy_mepfix::sheet_facts::TextItem, String)> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Insert(ins) => Some((ins, e.handle.hex().to_ascii_uppercase())),
            _ => None,
        })
        .flat_map(|(ins, h)| ins.attribs.iter().filter(|a| a.tag.eq_ignore_ascii_case("TAG") && !a.invisible).map(move |a| (a, h.clone())))
        .filter(|(a, _)| a.text.height.is_finite() && a.text.height > 0.0 && !a.text.value.trim().is_empty())
        .take(MAX_SHEET_TEXTS)
        .map(|(a, h)| {
            (
                cadaddy_mepfix::sheet_facts::TextItem {
                    value: a.text.value.trim().to_string(),
                    at: a.text.insert.xy(),
                    height: a.text.height,
                    rotation: a.text.rotation,
                },
                h,
            )
        })
        .collect()
}

/// A symbol's objects looked at for its import's tag, at most.
pub(super) const MAX_TAGGED_HANDLES: usize = 16;

/// The luminaire schedule's mark each shared-library copy on a sheet is printed with (Q6701), by
/// its place among `hits`: the mark its own symbol block carries (the import's `TAG`), else a
/// scheduled mark whose lettering is within a tag's reach of it, one mark to one copy, the
/// nearest pairs first (heads along a track each have their mark beside them, a neighbour's a
/// little further off); a copy left with no mark of its own takes the nearest one (a mark
/// printed once for a pair). An entry known by its lettering (a switch's `S`) is what its
/// lettering says, and the set's own legend drawings are what their rows say: neither looks.
/// With each mark, the symbol block whose `TAG` it is when it is one (Q6887: the copy is then
/// that block's device, which the devices stage may have read already).
pub(super) fn library_copy_marks<'a>(
    d: &cadaddy_doc::Drawing,
    hits: &[super::symtable::Hit],
    entries: &[super::symtable::Entry],
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    sheet: &cadaddy_doc::Drawing,
    scheduled: &'a BTreeMap<String, ScheduledMark>,
) -> BTreeMap<usize, CopyMark<'a>> {
    let mut out: BTreeMap<usize, CopyMark<'a>> = BTreeMap::new();
    if scheduled.is_empty() {
        return out;
    }
    let eligible: Vec<usize> = (0..hits.len())
        .filter(|i| {
            hits.get(*i)
                .and_then(|h| entries.get(h.entry))
                .is_some_and(|e| e.status() == "derived" && e.kind != "not_device" && e.letters.is_empty() && !e.strokes.is_empty())
        })
        .collect();
    let mut open: Vec<usize> = Vec::new();
    for i in eligible {
        match hits.get(i).and_then(|h| tagged_mark_of(d, &h.handles, scheduled)) {
            Some((mark, m)) => {
                out.insert(i, (mark, m, None));
            }
            None => open.push(i),
        }
    }
    if open.is_empty() {
        return out;
    }
    // The scheduled marks printed on the sheet: its lettering and its symbol blocks' tags.
    let tags = tag_texts_of_blocks(sheet);
    let marks: Vec<(String, (cadaddy_geom::Vec2, cadaddy_geom::Vec2), f64, Option<&String>)> = texts
        .iter()
        .map(|t| (t, None))
        .chain(tags.iter().map(|(t, h)| (t, Some(h))))
        .take(MAX_SHEET_TEXTS)
        .filter_map(|(t, block)| {
            // (A mark printed in quotes or brackets is the mark inside them, Q6745.)
            let mark = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
            scheduled.contains_key(&mark).then(|| (mark, text_box(t), t.height, block))
        })
        .collect();
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for &i in &open {
        let Some(h) = hits.get(i) else { continue };
        for (j, (_, b, height, _)) in marks.iter().enumerate() {
            let gap = box_gap((h.at, h.at), *b);
            if gap.is_finite() && gap <= super::symtable::TAG_REACH * h.size.max(1e-9).max(*height) && pairs.len() < MAX_MARK_PAIRS {
                pairs.push((gap, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let take = |i: usize, j: usize, out: &mut BTreeMap<usize, CopyMark<'a>>| {
        if let Some((mark, _, _, block)) = marks.get(j)
            && let Some(m) = scheduled.get(mark)
        {
            out.insert(i, (mark.clone(), m, block.cloned()));
        }
    };
    for &(_, i, j) in &pairs {
        if !out.contains_key(&i) && used.insert(j) {
            take(i, j, &mut out);
        }
    }
    // No mark of its own left: the nearest (pairs are nearest first).
    for &(_, i, j) in &pairs {
        if !out.contains_key(&i) {
            take(i, j, &mut out);
        }
    }
    out
}

/// A shared-library copy's mark ([`library_copy_marks`]): the mark, its schedule's row, and the
/// symbol block whose `TAG` it is, if it is one.
pub(super) type CopyMark<'a> = (String, &'a ScheduledMark, Option<String>);

/// Copy-and-mark pairs within reach weighed on one sheet, at most.
pub(super) const MAX_MARK_PAIRS: usize = 200_000;

/// Plan sheets searched for the symbol table's drawings, at most, and for how long (the rest are
/// said); questions about drawings nothing explains, at most, each repeating this often or more.
pub(super) const MAX_SYMBOL_SHEETS: usize = 600;
pub(super) const SYMBOL_SEARCH_SECS: f64 = 300.0;
pub(super) const MAX_SYMBOL_QUESTIONS: usize = 8;
pub(super) const MIN_SYMBOL_REPEATS: usize = 3;
/// Pieces of one sheet looked at, at most; parts of one symbol block of a plan, at most.
pub(super) const MAX_SYMBOL_PIECES: usize = 200_000;
pub(super) const MAX_SYMBOL_INSERT_PARTS: usize = 2_048;
/// A view a plan sheet's detail or schedule takes up: less than this share of the sheet (more is
/// the sheet's plan whatever its title says).
pub(super) const NOT_PLAN_VIEW_SHARE: f64 = 0.5;
/// What a question about a drawing nothing explains begins with.
pub(super) const SYMBOL_QUESTION: &str = "Unexplained symbol: ";
/// The answer to one that makes its drawing no device.
pub(super) const NOT_A_DEVICE: &str = "not a device";
/// A learned rule's key for an answered drawing (its shape follows).
pub(super) const SYMBOL_RULE: &str = "symdraw:";

/// A sheet's drawing units per paper inch, when the import knows its scale.
pub(super) fn sheet_paper_unit(d: &cadaddy_doc::Drawing, job: &GuidedJob, sheet: &str) -> Option<f64> {
    let key = sheet_key(sheet);
    let k = super::perceive::units_per_inch(d);
    job.sheet_scales.iter().find(|sc| sheet_key(&sc.sheet) == key).map(|sc| sc.scale * k).filter(|u| u.is_finite() && *u > 0.0)
}

/// A sheet's width (its region's), drawing units.
pub(super) fn sheet_width(job: &GuidedJob, sheet: &str) -> Option<f64> {
    let key = sheet_key(sheet);
    job.sheet_regions.iter().find(|r| sheet_key(&r.number) == key).map(|r| r.rect[2] - r.rect[0]).filter(|w| w.is_finite() && *w > 0.0)
}

/// The answers' drawings, as table entries (`symdraw:` rules).
pub(super) fn answered_symbols(job: &GuidedJob) -> Vec<super::symtable::Entry> {
    job.rules
        .iter()
        .filter_map(|r| {
            let sig = r.key.strip_prefix(SYMBOL_RULE)?;
            let v: Value = serde_json::from_str(&r.value).ok()?;
            let kind = v.get(key::KIND).and_then(Value::as_str)?.trim().to_string();
            let strokes: Vec<super::symtable::Stroke> = serde_json::from_value(v.get("strokes")?.clone()).ok()?;
            let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in sig.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            let name =
                v.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| kind.replace('_', " "), str::to_string);
            Some(super::symtable::Entry {
                id: format!("answer:{h:016x}"),
                name,
                kind,
                strokes,
                text_h: num("text_h").unwrap_or(0.0),
                upi: num("upi"),
                sheet_w: num("sheet_w"),
                origin: "answer".into(),
                source: format!("answer {}", r.from_question),
                confirmed: v.get("by").and_then(Value::as_str).filter(|b| *b == "user").map_or("agent", |_| "user").into(),
                ..super::symtable::Entry::default()
            })
        })
        .collect()
}

/// A symbol copy no entry explains: its signature, where, its size, its handles, its strokes, its
/// sheet's units and its span (for asking about it).
pub(super) type SymbolCopy =
    (String, cadaddy_geom::Vec2, f64, Vec<u64>, Vec<super::symtable::Stroke>, super::symtable::SheetUnits, Option<(u64, u64)>);

/// The set's symbol table on every plan (Q6484). The table — the shared library `lib`, then the
/// set's legend rows (`pages`) and its answers — is made and kept in the drawing; an answer's
/// drawing not in the library yet goes into it (`promote_to`, the settings folder's). Then every
/// plan of the trades whose sheets draw devices (not its legend and schedule tables, its title
/// block, or its typical-room views, whose marks [`typical_view_marks`] reads) is searched for
/// every entry that is on: each copy is a device of the entry's kind at its sheet point, unless a
/// device was read there already. A drawing that repeats on the plans and that nothing explains
/// is asked about once (with a crop): its answer is learned and the build finds every copy.
pub(super) fn plan_symbols(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    typical: &TypicalMarks,
    lib: &[(super::symtable::LibSymbol, bool)],
    promote_to: Option<&std::path::Path>,
) -> Result<PlanSymbols> {
    let clock = web_time::Instant::now();
    let mut out = PlanSymbols::default();
    // The table: the library, the legends' rows, the answers.
    let (templates, _) = legend_templates(pages);
    let wrapped = wrapped_note_lines(pages);
    let keyed = legend_keyed_lines(pages);
    let legend: Vec<super::symtable::LegendDrawing> = {
        let d = s.doc()?;
        templates
            .iter()
            .filter(|tp| !wrapped.contains(&(tp.sheet.clone(), tp.row.trim().to_string())) && !super::symtable::line_type_row(&tp.row))
            .map(|tp| super::symtable::LegendDrawing {
                sheet: tp.sheet.clone(),
                row: tp.row.clone(),
                kind: tp.kind.clone(),
                ifc: tp.ifc.clone(),
                strokes: tp.pieces().iter().map(super::symtable::Stroke::of).collect(),
                letters: tp.letters.clone(),
                text_h: tp.text_h(),
                upi: sheet_paper_unit(d, job, &tp.sheet),
                sheet_w: sheet_width(job, &tp.sheet),
                low_voltage: tp.low_voltage,
                keys: row_keys(&keyed, &tp.sheet, &tp.row),
            })
            .collect()
    };
    let mut table = super::symtable::stored(s.doc()?);
    // The symbols' answers, and the legend symbols the sheet answers read off their pictures
    // (Q6836).
    let mut answers = answered_symbols(job);
    answers.extend(super::sheetanswers::symbol_entries(s.doc()?, job));
    out.calibrated = super::symtable::calibrate(&mut table, lib, &legend, &answers);
    if let Some(dir) = promote_to {
        let fresh: Vec<super::symtable::Entry> =
            table.entries.iter().filter(|e| e.origin == "answer" && !e.promoted && e.kind != "not_device").cloned().collect();
        for e in fresh {
            match super::symtable::promote(dir, &e) {
                Ok((path, _)) => super::symtable::promoted(&mut table, &e.id, super::symtable::JOB, &path),
                Err(why) => progress_line(&format!("  symbol table: {} not put into the shared library: {why}", e.id)),
            }
        }
    }
    out.entries = table.entries.len();
    super::symtable::keep(s.doc_mut()?, &table).map_err(|e| bad("bim_build", format!("symbol table: {e}")))?;
    // The luminaire types the set's fixture schedules and lighting submittals list, by mark.
    let scheduled = scheduled_luminaire_marks(pages, job);
    // The plans.
    let d = s.doc()?;
    let disciplines = super::symtable::plan_disciplines();
    let fire_alarm = fire_alarm_sheets(job);
    let sheet_numbers = job_sheet_numbers(job);
    // The devices stage's decisions stand (Q6920): the devices it kept and the overall plans'
    // copies of an enlarged view's it left out are read already, by their symbols and their spots.
    let read_handles: BTreeSet<String> =
        job.devices.iter().chain(&job.enlarged_left_out).map(|dv| dv.handle.to_ascii_uppercase()).filter(|h| !h.is_empty()).collect();
    let mut read: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
    for dv in &job.enlarged_left_out {
        read.entry(sheet_key(&dv.sheet)).or_default().push(dv.at);
    }
    // The devices read already, by sheet: where each is, its mark and its kind, and whether a
    // copy found by its drawing was taken for it.
    let mut read_marks: BTreeMap<String, Vec<ReadMark>> = BTreeMap::new();
    for dv in job.devices.iter().chain(typical.added.iter()) {
        read.entry(sheet_key(&dv.sheet)).or_default().push(dv.at);
        let kind =
            if dv.kind.as_str().trim().is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.as_str().trim().to_string() };
        read_marks.entry(sheet_key(&dv.sheet)).or_default().push(ReadMark {
            at: dv.at,
            tag: dv.tag.trim().to_ascii_uppercase(),
            kind,
            circuit: dv.circuit.trim().to_ascii_uppercase(),
            handle: dv.handle.trim().to_ascii_uppercase(),
            taken: false,
        });
    }
    // The luminaires put at their tags for want of a drawing (Q6906), by sheet: each one the
    // drawing this search finds typed by its tag is (moved onto it, once).
    let mut at_mark: BTreeMap<String, Vec<(usize, String, [f64; 2])>> = BTreeMap::new();
    for (i, dv) in job.devices.iter().enumerate() {
        if let Some(p) = dv.label_at.filter(|_| dv.spot.starts_with(AT_MARK_SPOT)) {
            at_mark.entry(sheet_key(&dv.sheet)).or_default().push((i, dv.tag.trim().to_ascii_uppercase(), p));
        }
    }
    let mut onto_drawing: BTreeMap<usize, ([f64; 2], String, String)> = BTreeMap::new();
    // Each drawing nothing explained: its copies (sheet, middle, size, handles, its pieces and
    // its sheet's units).
    type Copy = SymbolCopy;
    let mut unexplained: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
    let mut hits_by_entry: BTreeMap<usize, usize> = BTreeMap::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    let refs = job_sheet_refs(job);
    let authority = enlarged_copy_views(job);
    // The set's panel schedules, a stacked circuit label is checked by (Q6884): read when a plan
    // prints one.
    let mut panel_rows: Option<super::circuit_labels::PanelRows> = None;
    // Each sheet once, whole (a sheet of several views is a region per view).
    for sh in refs.iter().map(|r| super::printmep::SheetRef { view: None, ..r.clone() }) {
        let sh = &sh;
        let key = sheet_key(&sh.number);
        let number = sh.number.split('/').next().unwrap_or(&sh.number).trim().to_string();
        let discipline = sh.discipline.trim().to_ascii_uppercase();
        if !matches!(sh.kind.as_str(), "plan" | "enlarged_plan")
            || !disciplines.contains(&discipline)
            || fire_alarm.contains(&number.to_ascii_uppercase())
            || !done.insert(key.clone())
        {
            continue;
        }
        if out.sheets >= MAX_SYMBOL_SHEETS || clock.elapsed().as_secs_f64() > SYMBOL_SEARCH_SECS {
            out.timed_out = true;
            break;
        }
        plan_symbols_sheet(
            job,
            sh,
            key,
            number,
            discipline,
            &mut out,
            d,
            &table,
            &scheduled,
            &sheet_numbers,
            &read_handles,
            &mut read,
            &mut read_marks,
            &at_mark,
            &mut onto_drawing,
            &mut unexplained,
            &mut hits_by_entry,
            &authority,
            &mut panel_rows,
            typical,
        )?;
    }
    for (i, (at, name, mark)) in onto_drawing {
        if let Some(dv) = job.devices.get_mut(i) {
            dv.at = at;
            dv.notes.retain(|(k, v)| !(k == key::CONFIDENCE && v == "unsure"));
            dv.spot = format!("at the {name} drawing the symbol table found on {} typed by its mark {mark} printed by it", dv.sheet);
        }
    }
    enlarged_copies(job, &authority, typical, 12.0 * super::perceive::units_per_inch(d), &mut out);
    // The legend rows no plan draws.
    for (i, e) in table.entries.iter().enumerate() {
        if e.origin == "legend" && !e.off && !hits_by_entry.contains_key(&i) {
            out.zero_rows.push(e.source.clone());
        }
    }
    // A drawing that repeats and that nothing explains: one question for all its copies.
    let known: BTreeSet<String> = table.entries.iter().map(|e| super::symtable::signature(&e.strokes)).filter(|sg| !sg.is_empty()).collect();
    let asked: BTreeSet<String> = job
        .stages
        .iter()
        .flat_map(|st| &st.questions)
        .filter(|q| q.question.starts_with(SYMBOL_QUESTION))
        .filter_map(|q| q.evidence.as_ref()?.values.as_ref()?.get("signature")?.as_str().map(str::to_string))
        .collect();
    let mut repeats: Vec<(&String, &Vec<Copy>)> = unexplained
        .iter()
        .filter(|(sig, v)| v.len() >= MIN_SYMBOL_REPEATS && !sig.is_empty() && !known.contains(*sig) && !asked.contains(*sig))
        .collect();
    repeats.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(b.0)));
    let mut kinds: Vec<String> = table.entries.iter().filter(|e| e.kind != "not_device").map(|e| e.kind.clone()).collect();
    kinds.sort();
    kinds.dedup();
    let crop_dir = super::jobtemp::dir(&job.id).join("symbols");
    for (sig, copies) in repeats.into_iter().take(MAX_SYMBOL_QUESTIONS) {
        let Some((sheet, at, _, handles, strokes, units, span)) = copies.first() else { continue };
        let mut sheets: BTreeMap<&str, usize> = BTreeMap::new();
        for c in copies {
            *sheets.entry(c.0.as_str()).or_default() += 1;
        }
        let on: Vec<String> = sheets.iter().map(|(sh, n)| format!("{n} on {sh}")).collect();
        let first = handles.first().map(|h| cadaddy_doc::Handle(*h).hex());
        let crop = span.and_then(|sp| tag_crop(s, [at.x, at.y], sp, first.as_deref(), &crop_dir, "symbol", sheet));
        let mut choices: Vec<String> = kinds.iter().take(20).cloned().collect();
        choices.push(NOT_A_DEVICE.into());
        choices.push("skip".into());
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "{SYMBOL_QUESTION}this drawing is on the plans {} times ({}) and no legend row or library symbol is it: which object is it? (answer a kind, or {{kind, name}}; \"{NOT_A_DEVICE}\" if it is none)",
                copies.len(),
                on.join(", ")
            ),
            why: "Every symbol on a plan is an object: one answer classifies all its copies on the set, and the drawing goes into the shared symbol library".into(),
            choices,
            evidence: Some(QuestionEvidence {
                crop_png_path: crop,
                sheet: Some(sheet.clone()),
                at: Some([at.x, at.y]),
                values: Some(json!({
                    "signature": sig,
                    "count": copies.len(),
                    "sheets": on,
                    "strokes": strokes,
                    "text_h": units.lettering_h,
                    "upi": units.upi,
                    "sheet_w": units.width,
                })),
                handles: handles.iter().map(|h| cadaddy_doc::Handle(*h).hex()).collect(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("skip".into()),
            answer_schema: Some(json!({"type": "object", "properties": {key::KIND: {"type": "string"}, "name": {"type": "string"}}})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::BimBuild) {
            st.questions.push(q);
        }
        out.asked += 1;
        if let Some(c) = out.report.by_sheet.get_mut(sheet) {
            c[2] += 1;
        }
    }
    Ok(out)
}

/// One plan sheet searched for the symbol table's symbols: its plan area (views not plans, the
/// tables and title block left out), its pieces and rings, the hits with their labels and leaders
/// made devices, the copies no entry explains kept for asking (a step of [`plan_symbols`]).
pub(super) fn plan_symbols_sheet(
    job: &mut GuidedJob,
    sh: &super::printmep::SheetRef,
    key: String,
    number: String,
    discipline: String,
    out: &mut PlanSymbols,
    d: &cadaddy_doc::Drawing,
    table: &super::symtable::Table,
    scheduled: &BTreeMap<String, ScheduledMark>,
    sheet_numbers: &BTreeSet<String>,
    read_handles: &BTreeSet<String>,
    read: &mut BTreeMap<String, Vec<[f64; 2]>>,
    read_marks: &mut BTreeMap<String, Vec<ReadMark>>,
    at_mark: &BTreeMap<String, Vec<(usize, String, [f64; 2])>>,
    onto_drawing: &mut BTreeMap<usize, ([f64; 2], String, String)>,
    unexplained: &mut BTreeMap<String, Vec<SymbolCopy>>,
    hits_by_entry: &mut BTreeMap<usize, usize>,
    authority: &[super::registration::EnlargedCopyView],
    panel_rows: &mut Option<super::circuit_labels::PanelRows>,
    typical: &TypicalMarks,
) -> Result<()> {
    out.sheets += 1;
    let low_voltage_plan = super::doc_objects::trade_of_discipline(&discipline) == "low voltage";
    let here = cadaddy_mepfix::printlinks::norm_sheet(&number);
    let sub = super::printmep::sheet_drawing(d, sh);
    let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
    let region = job.sheet_regions.iter().find(|r| sheet_key(&r.number) == key);
    let area = region.map_or(sh.rect, |r| r.area.unwrap_or(r.rect));
    let mut exclude: Vec<[f64; 4]> = symbol_table_rects(&texts);
    exclude.extend(symbol_list_rects(&texts));
    exclude.extend(region.and_then(|r| r.title_block));
    exclude.extend(typical.views.get(&key).into_iter().flatten().copied());
    // Its views that draw no devices in the building (a detail, a schedule, a riser), when
    // they are a part of the sheet.
    let sheet_area = ((sh.rect[2] - sh.rect[0]) * (sh.rect[3] - sh.rect[1])).abs();
    let mut not_plan: Vec<[f64; 4]> = Vec::new();
    for v in cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts) {
        if let Some(r) = v.region
            && super::symtable::not_a_plan_view(&v.title)
            && ((r[2] - r[0]) * (r[3] - r[1])).abs() < NOT_PLAN_VIEW_SHARE * sheet_area
        {
            not_plan.push(r);
        }
    }
    // The registered enlarged views of this sheet outside the part of it read (Q6873: a plan
    // sheet read in its overall plan's view only, beside it a detail of a part of the floor at
    // a larger scale that the overall plan calls out): searched too, their copies placed by the
    // view's fit.
    let within = |r: &[f64; 4], a: &[f64; 4]| {
        let w = (r[2].min(a[2]) - r[0].max(a[0])).max(0.0) * (r[3].min(a[3]) - r[1].max(a[1])).max(0.0);
        w >= 0.5 * ((r[2] - r[0]) * (r[3] - r[1])).abs()
    };
    // (Its title may call it a detail: it is a plan of that part all the same.)
    let reaches: Vec<[f64; 4]> =
        authority.iter().filter(|v| v.sheet == here && v.fit.is_some()).filter_map(|v| v.reach).take(MAX_EXTRA_VIEWS).collect();
    let overlaps = |r: &[f64; 4], a: &[f64; 4]| r[0] < a[2] && a[0] < r[2] && r[1] < a[3] && a[1] < r[3];
    not_plan.retain(|r| !reaches.iter().any(|x| overlaps(r, x)));
    let extra: Vec<[f64; 4]> = reaches.iter().copied().filter(|r| !within(r, &area)).collect();
    let extra_exclude: Vec<[f64; 4]> = exclude.iter().chain(&not_plan).copied().collect();
    exclude.extend(not_plan);
    let mut pieces: Vec<(super::unitmarks::Piece, u64)> = Vec::new();
    // Its rings (a circle, or a round outline of short sides), for the library's forms (Q6707).
    let mut rings: Vec<(cadaddy_geom::Vec2, f64, u64)> = Vec::new();
    for e in sub.model.iter() {
        if pieces.len() >= MAX_SYMBOL_PIECES {
            break;
        }
        let mut mine = Vec::new();
        match &e.kind {
            cadaddy_doc::EntityKind::Insert(_) => {
                if read_handles.contains(&e.handle.hex().to_ascii_uppercase()) {
                    continue;
                }
                // Every part of a symbol block (the import groups a symbol with the linework round
                // it: a receptacle may be its 80th part, Q6707); the sheet's pieces stay capped.
                for part in super::modify::explode_kind(&sub, e).unwrap_or_default().iter().take(MAX_SYMBOL_INSERT_PARTS) {
                    super::unitmarks::pieces(&part.kind, &mut mine);
                    if let Some((c, r)) = super::symtable::ring_of(&part.kind)
                        && rings.len() < MAX_SYMBOL_PIECES
                    {
                        rings.push((c, r, e.handle.0));
                    }
                }
            }
            k => {
                super::unitmarks::pieces(k, &mut mine);
                if let Some((c, r)) = super::symtable::ring_of(k)
                    && rings.len() < MAX_SYMBOL_PIECES
                {
                    rings.push((c, r, e.handle.0));
                }
            }
        }
        pieces.extend(mine.into_iter().map(|p| (p, e.handle.0)));
    }
    let mut heights: Vec<f64> =
        texts.iter().filter(|t| t.value.trim().chars().count() <= 6).map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
    heights.sort_by(f64::total_cmp);
    let units = super::symtable::SheetUnits {
        upi: sheet_paper_unit(d, job, &number),
        lettering_h: heights.get(heights.len() / 2).copied(),
        width: sh.rect[2] - sh.rect[0],
    };
    let mut scene = super::symtable::SheetScene {
        pieces,
        rings,
        texts,
        area,
        exclude,
        units,
        sheet_numbers: sheet_numbers.clone(),
        low_voltage_plan,
        tags: symbol_lettering(sub.model.iter().map(|e| &**e)),
    };
    let lettering_h = scene.units.lettering_h.unwrap_or(DEFAULT_MARK_HEIGHT);
    let mut found = super::symtable::search(table, &scene);
    if !extra.is_empty() {
        let (main_area, main_exclude) = (scene.area, std::mem::replace(&mut scene.exclude, extra_exclude));
        let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
        for r in &extra {
            scene.area = *r;
            let more = super::symtable::search(table, &scene);
            out.uncued += more.uncued;
            found.hits.extend(more.hits.into_iter().filter(|h| !inside(&main_area, h.at)));
        }
        scene.area = main_area;
        scene.exclude = main_exclude;
    }
    out.uncued += found.uncued;
    let counts = out.report.by_sheet.entry(number.clone()).or_default();
    counts[0] += found.hits.len();
    // The luminaire schedule's marks printed with the shared library's copies (a low-voltage
    // plan draws low-voltage devices: a letter by its outlet is the outlet's).
    let marked = if low_voltage_plan { BTreeMap::new() } else { library_copy_marks(d, &found.hits, &table.entries, &scene.texts, &sub, scheduled) };
    // The sheet's circuit labels (Q6884): a text that is one, a panel's name over its number
    // (checked by the set's panel schedules); each one a leader from it ends on a copy (or on a
    // device read already) is that one's, whatever is nearer; the others each the nearest
    // device's within its reach, one label to one device.
    let circuit_of = |v: &str| circuit_text(v, sheet_numbers);
    let mut labels = super::circuit_labels::sheet_labels(&scene.texts, circuit_of, sheet_numbers, &super::circuit_labels::PanelRows::default());
    if labels.iter().any(|l| l.stacked) {
        let rows =
            panel_rows.get_or_insert_with(|| super::circuit_labels::PanelRows::of(&with_answered_panels(job, panel_schedules(&panel_pages(d, job)))));
        if !rows.is_empty() {
            labels = super::circuit_labels::sheet_labels(&scene.texts, circuit_of, sheet_numbers, rows);
        }
    }
    let read_on_sheet: Vec<&ReadMark> = read_marks.get(&key).into_iter().flatten().collect();
    let (by_leader, bound, by_distance) = if labels.is_empty() || found.hits.is_empty() {
        (BTreeMap::new(), BTreeSet::new(), BTreeMap::new())
    } else {
        let leaders = super::circuit_labels::sheet_leaders(&sub, &scene.texts, lettering_h);
        // The copies (by their index), then the devices read already. A copy that is no
        // powered device (a known non-device, a low-voltage outlet not typed a luminaire by a
        // schedule's mark, any copy on a low-voltage plan: its own devices carry no circuit,
        // another trade's drawings on it are background) names no circuit: left out (no spot).
        let powered = |i: usize, h: &super::symtable::Hit| {
            !low_voltage_plan && table.entries.get(h.entry).is_some_and(|e| e.kind != "not_device" && (!e.low_voltage || marked.contains_key(&i)))
        };
        let nowhere = cadaddy_geom::Vec2::new(f64::NAN, f64::NAN);
        let spots: Vec<super::circuit_labels::Spot> = found
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| super::circuit_labels::Spot { at: if powered(i, h) { h.at } else { nowhere }, reach: h.size, circuit: None })
            .chain(read_on_sheet.iter().map(|m| super::circuit_labels::Spot {
                at: cadaddy_geom::Vec2::new(m.at[0], m.at[1]),
                reach: 0.0,
                circuit: (!m.circuit.is_empty()).then(|| m.circuit.clone()),
            }))
            .collect();
        let (to, bound) = super::circuit_labels::by_leader(&labels, &scene.texts, &leaders, &spots);
        let near = super::circuit_labels::by_distance(&labels, &spots, &to, &bound);
        (to, bound, near)
    };
    let named: BTreeSet<usize> = by_leader.values().chain(by_distance.values()).copied().collect();
    let read_circuits: BTreeSet<String> = read_on_sheet.iter().map(|m| m.circuit.clone()).filter(|c| !c.is_empty()).collect();
    // The copies taken on this sheet so far: where, and the objects drawing them.
    let mut taken_here: Vec<([f64; 2], Vec<u64>)> = Vec::new();
    for (hit_i, hit) in found.hits.iter().enumerate() {
        plan_symbols_hit(
            job,
            sh,
            &key,
            &number,
            hit_i,
            hit,
            out,
            table,
            read,
            read_marks,
            at_mark,
            onto_drawing,
            hits_by_entry,
            &labels,
            &by_leader,
            &by_distance,
            &mut taken_here,
            &marked,
            lettering_h,
            low_voltage_plan,
            &reaches,
        );
    }
    // The plan's circuit labels that named no device (Q6884): in the part of it searched, none
    // of its copies took one, no leader of it ends on a device and no device read already
    // carries its circuit.
    let inside = |p: cadaddy_geom::Vec2, r: &[f64; 4]| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    out.circuit_labels_unread += labels
        .iter()
        .enumerate()
        .filter(|(li, l)| {
            inside(l.at, &scene.area)
                && !scene.exclude.iter().any(|r| inside(l.at, r))
                && !bound.contains(li)
                && !named.contains(li)
                && !read_circuits.contains(&l.circuit.to_ascii_uppercase())
        })
        .count();
    for c in found.clusters {
        let list = unexplained.entry(c.signature.clone()).or_default();
        if list.len() < 200 {
            list.push((number.clone(), c.at, c.size, c.handles, c.strokes, units, sh.span));
        }
    }
    Ok(())
}

/// One hit of the symbol table on a plan sheet: a device of its entry's kind with its label and
/// leader, unless it is no device, another trade's, read already or a library copy's (a step of
/// [`plan_symbols_sheet`]).
pub(super) fn plan_symbols_hit<'a>(
    job: &mut GuidedJob,
    sh: &super::printmep::SheetRef,
    key: &str,
    number: &str,
    hit_i: usize,
    hit: &super::symtable::Hit,
    out: &mut PlanSymbols,
    table: &super::symtable::Table,
    read: &mut BTreeMap<String, Vec<[f64; 2]>>,
    read_marks: &mut BTreeMap<String, Vec<ReadMark>>,
    at_mark: &BTreeMap<String, Vec<(usize, String, [f64; 2])>>,
    onto_drawing: &mut BTreeMap<usize, ([f64; 2], String, String)>,
    hits_by_entry: &mut BTreeMap<usize, usize>,
    labels: &[super::circuit_labels::Label],
    by_leader: &BTreeMap<usize, usize>,
    by_distance: &BTreeMap<usize, usize>,
    taken_here: &mut Vec<([f64; 2], Vec<u64>)>,
    marked: &BTreeMap<usize, CopyMark<'a>>,
    lettering_h: f64,
    low_voltage_plan: bool,
    reaches: &[[f64; 4]],
) {
    let Some(e) = table.entries.get(hit.entry) else { return };
    *hits_by_entry.entry(hit.entry).or_default() += 1;
    *out.report.by_row.entry(e.id.clone()).or_default().entry(number.to_string()).or_default() += 1;
    if e.kind == "not_device" {
        out.known_not_devices += 1;
        return;
    }
    // A low-voltage plan draws the low-voltage devices; a power or fire alarm drawing on it
    // is its background (those plans count it).
    if low_voltage_plan && !low_voltage_entry(e) {
        out.other_trade += 1;
        return;
    }
    let at = [hit.at.x, hit.at.y];
    let reach = hit.size.max(1e-9);
    let near = |p: &[f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) <= reach;
    // Inside a registered enlarged view (Q6873) a device read there is this copy only when
    // it is of its kind (the view prints equipment tags and notes by its receptacles), and a
    // copy taken already is this one only when it is about here and drawn by the same
    // objects (the view draws two receptacles side by side, nearly touching; the import may
    // keep a few symbols in one block).
    let in_view = reaches.iter().any(|x| at[0] >= x[0] && at[0] <= x[2] && at[1] >= x[1] && at[1] <= x[3]);
    let read_here = if in_view {
        taken_here.iter().any(|(p, hs)| near(p) && hit.handles.iter().any(|h| hs.contains(h)))
            || read_marks.get(key).is_some_and(|v| v.iter().any(|m| same_symbol_kind(&m.kind, &e.kind) && near(&m.at)))
    } else {
        read.get(key).is_some_and(|v| v.iter().any(near))
    };
    if read_here {
        out.read_already += 1;
        return;
    }
    // A device read by its mark printed by this copy (a switch's `S`: the devices stage
    // puts it at its symbol, a tag's reach off its lettering): that device, once.
    if let Some(m) = read_marks.get_mut(key).and_then(|v| read_mark_for(v, e, at, reach)) {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    // A copy whose mark is a symbol block's tag the devices stage read as a device (Q6887: a
    // track head drawn beside its tagged symbol, the tag the head's mark): that device, once.
    if let Some((_, _, Some(block))) = marked.get(&hit_i)
        && let Some(m) = read_marks.get_mut(key).and_then(|v| v.iter_mut().find(|m| !m.taken && m.handle == *block))
    {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    // A shared-library drawing with a luminaire schedule's mark printed by it (Q6701): a
    // luminaire of that type. The library only says what the drawing looks like; the
    // printed mark and its schedule row say what it is (a track head drawn like the
    // library's data outlet is the schedule's track head).
    let typed = marked.get(&hit_i).map(|(mark, m, _)| (mark.clone(), *m));
    // A luminaire put at the mark that types this copy: this copy is its drawing.
    if let Some((mark, _)) = &typed
        && let Some(&(i, _, _)) = at_mark.get(key).into_iter().flatten().find(|(i, tag, p)| {
            tag == mark && !onto_drawing.contains_key(i) && (p[0] - at[0]).hypot(p[1] - at[1]) <= AT_MARK_DRAWING_H * reach.max(lettering_h)
        })
    {
        onto_drawing.insert(i, (at, e.name.clone(), mark.clone()));
        out.read_already += 1;
        return;
    }
    let low_voltage = e.low_voltage && typed.is_none();
    // Its circuit (Q6884): the label a leader from it ends on this copy by; else the label
    // nearest it within its reach no leader ties elsewhere, one label to one device
    // (`A-22`, `P1-22`; a panel's name printed over its circuit's number, `A` over `22`).
    let leader = if low_voltage { None } else { by_leader.get(&hit_i).and_then(|li| labels.get(*li)) };
    let near = if low_voltage || leader.is_some() { None } else { by_distance.get(&hit_i).and_then(|li| labels.get(*li)) };
    // A receptacle the devices stage read from the copy's circuit label (put by the label,
    // farther off than the symbol's reach); with no label by the copy, one read from a label
    // printed farther off: this copy, once (Q6707).
    let label: Option<(String, f64)> = leader.or(near).map(|l| (l.circuit.clone(), l.h));
    if !low_voltage
        && let Some(m) = read_marks.get_mut(key).and_then(|v| {
            read_by_label(v, e, at, label.as_ref().map(|l| l.0.as_str()), LABEL_READ_REACH * reach.max(label.as_ref().map_or(0.0, |l| l.1)))
        })
    {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    read.entry(key.to_string()).or_default().push(at);
    taken_here.push((at, hit.handles.clone()));
    if typed.is_some() {
        out.by_schedule_mark += 1;
    }
    let circuit = match (leader, near) {
        (Some(l), _) => {
            out.circuits_by_leader += 1;
            Some(l.circuit.clone())
        }
        (None, Some(l)) => {
            out.circuits_by_distance += 1;
            Some(l.circuit.clone())
        }
        (None, None) => None,
    };
    let level = job.level_at(at).map_or_else(|| sh.level.clone(), |r| r.level.clone());
    let mut drawn_as = if e.origin == "legend" { e.name.clone() } else { format!("{} ({})", e.name, e.source) };
    let derived = (e.status() == "derived" && typed.is_none()).then(|| {
        format!("derived: the shared symbol library's {} drawing found on {number} ({}); no document of this set lists it", e.name, hit.cue)
    });
    // The key of its legend printed by it (`C`, `W/B`): its keyed line's type.
    // (A keyed row of its kind's, when its own row keys none.)
    let key = hit.key.as_ref().and_then(|m| {
        e.keys.iter().chain(table.entries.iter().filter(|o| o.kind.eq_ignore_ascii_case(&e.kind)).flat_map(|o| o.keys.iter())).find(|k| k.mark == *m)
    });
    if let Some(k) = key {
        drawn_as = format!("{drawn_as}, its type by the key {} printed by it", k.mark);
    }
    // What it is: the printed mark's type, else the table entry's kind.
    let (tag, kind, kind_source, ifc, status, shown_as, cue) = match &typed {
        Some((mark, m)) => {
            drawn_as = format!("{drawn_as}, its type by the mark {mark} printed by it");
            (
                mark.clone(),
                m.kind.to_string(),
                m.source.clone(),
                "IfcLightFixture".to_string(),
                "documented",
                String::new(),
                "a fixture schedule's mark by it",
            )
        }
        None => match key {
            Some(k) => (
                k.mark.clone(),
                e.kind.clone(),
                format!("{} {}: {} {}", k.sheet, k.table, k.mark, k.line).trim().to_string(),
                e.ifc.clone(),
                "documented",
                e.shown_as.clone(),
                hit.cue,
            ),
            None => (e.kind.to_ascii_uppercase(), e.kind.clone(), e.source.clone(), e.ifc.clone(), e.status(), e.shown_as.clone(), hit.cue),
        },
    };
    let handle = hit.handles.first().map(|h| cadaddy_doc::Handle(*h).hex()).unwrap_or_default();
    // Its first stroke is the object; the others are strokes of that one symbol.
    for (i, h) in hit.handles.iter().enumerate() {
        let f = if i == 0 {
            MarkFate::object(&kind, &format!("a copy of the symbol table's {} ({})", e.name, e.source))
        } else {
            MarkFate::duplicate(&kind, &handle, &format!("a stroke of the symbol {handle} draws (the symbol table's {})", e.name))
        };
        fate(job, &cadaddy_doc::Handle(*h).hex(), f);
    }
    out.added.push(super::readers::ReadDevice {
        tag,
        at,
        sheet: number.to_string(),
        level,
        circuit: circuit.unwrap_or_default(),
        handle,
        kind: kind.into(),
        kind_source,
        ifc_class: ifc,
        derived: derived.unwrap_or_default(),
        symbol: Some(super::readers::SymbolFacts {
            entry: e.id.clone(),
            status: status.into(),
            as_drawn: super::symtable::signature(&hit.drawn),
            drawn_as,
            shown_as,
            drawn_at: at,
            turn: hit.turn,
            cue: cue.into(),
        }),
        ..super::readers::ReadDevice::default()
    });
    // Its keyed line's mounting (`CEILING MOUNTED DOME`, `WALL MOUNTED 8' TO 10' AFF`).
    if let (Some(k), Some(dv)) = (key, out.added.last_mut()) {
        let row = cadaddy_mepfix::device_types::LegendRow { table: k.table.clone(), description: k.line.clone() };
        legend_mounting(dv, &k.sheet, &row);
        out.keyed += 1;
    }
    if let Some(c) = out.report.by_sheet.get_mut(number) {
        c[1] += 1;
    }
}

/// The legends' description lines that carry on a note from the line over them (a note no
/// device is: `LOWER CASE LETTERING INDICATES ... (I.E. CONNECT LIGHT` over `FIXTURE TO SWITCH
/// LEG "A")`): by sheet and words. Their words name no device of their own, whatever they say.
pub(super) fn wrapped_note_lines(pages: &[(String, cadaddy_doc::Drawing)]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for tb in legend_tables(&texts) {
            let mut rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = tb.rows.clone();
            rows.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            // Each line under a note (or under a line of one) within a line's spacing.
            let mut in_note = false;
            for w in rows.windows(2) {
                let [above, line] = w else { continue };
                let h = above.height.max(line.height).max(1e-9);
                let note = in_note || legend_kind(&above.value).is_none();
                in_note = note && (above.at.y - line.at.y) <= WRAPPED_LINE_H * h;
                if in_note {
                    out.insert((number.clone(), line.value.trim().to_string()));
                }
            }
        }
    }
    out
}

/// A description line this many of its heights under the one over it carries that one on.
pub(super) const WRAPPED_LINE_H: f64 = 1.7;

/// Learn a symbol question's answer: its drawing is that kind on this set (a `symdraw:` rule).
pub(super) fn learn_symbol_answer(job: &mut GuidedJob, q: &Question) {
    let Some(answer) = &q.answer else { return };
    let (kind, name) = match answer {
        Value::String(t) => (t.trim().to_string(), String::new()),
        Value::Object(o) => (
            o.get(key::KIND).and_then(Value::as_str).unwrap_or("").trim().to_string(),
            o.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        ),
        _ => return,
    };
    if kind.is_empty() || kind.eq_ignore_ascii_case("skip") {
        return;
    }
    let kind =
        if kind.eq_ignore_ascii_case(NOT_A_DEVICE) { "not_device".to_string() } else { kind.chars().take(120).collect::<String>().replace(' ', "_") };
    let Some(v) = q.evidence.as_ref().and_then(|e| e.values.as_ref()) else { return };
    let Some(sig) = v.get("signature").and_then(Value::as_str) else { return };
    let rule = json!({
        key::KIND: kind,
        "name": name,
        "strokes": v.get("strokes").cloned().unwrap_or(Value::Null),
        "text_h": v.get("text_h").cloned().unwrap_or(Value::Null),
        "upi": v.get("upi").cloned().unwrap_or(Value::Null),
        "sheet_w": v.get("sheet_w").cloned().unwrap_or(Value::Null),
        "by": q.answered_by.clone().unwrap_or_default(),
    });
    job.learn_rule(&format!("{SYMBOL_RULE}{sig}"), &rule.to_string(), &q.id, q.stage);
}
