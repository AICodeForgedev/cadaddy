//! Questions and checkpoints: checkpoint files, answers, their effects and learned rules.

use super::*;
use cadaddy_mepfix::key;

/// The default checkpoint of a job: the job's drawing (with the job's state) after each stage,
/// in the temporary folder, so a job cut off by a crash picks up where it was (`job.start` with
/// the same prints and goal). Never in the print folder.
pub(super) fn default_checkpoint(job_id: &str) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(std::env::temp_dir().join("cadaddy-jobs").join(format!("{job_id}.cdy")).to_string_lossy().to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = job_id;
        None
    }
}

/// One print file a job started from: its name below the print folder (`/` between folders, the
/// same on every machine), its size and its content hash. Not its path or change time: the same
/// prints copied to another folder or machine are the same prints.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintFile {
    pub name: String,
    pub size: u64,
    pub hash: String,
}

/// The print files at `pdfs` (a folder of prints, or one print file), with their content hashes.
pub(super) fn print_files(pdfs: &str) -> Vec<PrintFile> {
    let path = std::path::Path::new(pdfs);
    let files: Vec<(String, std::path::PathBuf)> = if path.is_file() {
        path.file_name().and_then(|n| n.to_str()).map(|n| vec![(n.to_string(), path.to_path_buf())]).unwrap_or_default()
    } else {
        cadaddy_mepfix::printset::discover_sheets(path).unwrap_or_default()
    };
    files
        .into_iter()
        .map(|(name, p)| {
            let size = std::fs::metadata(&p).map_or(0, |m| m.len());
            // Unreadable: a hash no file has, so it never matches a readable one.
            let hash = cadaddy_mepfix::printset::file_hash(&p).unwrap_or_else(|_| "unreadable".into());
            PrintFile { name, size, hash }
        })
        .collect()
}

/// One stamp for a set of print files: their names, sizes and contents (stable on every machine).
pub(super) fn prints_stamp(files: &[PrintFile]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in files {
        for b in f.name.bytes().chain([0]).chain(f.size.to_le_bytes()).chain(f.hash.bytes()).chain(*b"\n") {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("content:{h:016x}")
}

/// The stamp checkpoints made before content stamps carry (names, sizes, change times, hashed
/// with this build's hasher): only an unmoved, untouched folder matches it.
pub(super) fn legacy_prints_stamp(pdfs: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Ok(files) = cadaddy_mepfix::printset::discover_sheets(std::path::Path::new(pdfs)) {
        for (name, path) in files {
            name.hash(&mut h);
            if let Ok(m) = std::fs::metadata(&path) {
                m.len().hash(&mut h);
                if let Ok(t) = m.modified()
                    && let Ok(d) = t.duration_since(std::time::UNIX_EPOCH)
                {
                    d.as_secs().hash(&mut h);
                }
            }
        }
    }
    format!("{:016x}", h.finish())
}

/// Most differences a refusal lists (the rest are counted).
pub(super) const MAX_PRINT_DIFFS: usize = 12;

/// How the prints a checkpoint was made from differ from `now`, file by file (empty: the same).
pub(super) fn prints_diff(saved: &[PrintFile], now: &[PrintFile]) -> Vec<String> {
    let mut out = Vec::new();
    for f in saved {
        match now.iter().find(|n| n.name == f.name) {
            None => out.push(format!("{} is missing", f.name)),
            Some(n) if n.size != f.size => out.push(format!("{} changed ({} bytes, was {})", f.name, n.size, f.size)),
            Some(n) if n.hash != f.hash => out.push(format!("{} changed (same size, other content)", f.name)),
            Some(_) => {}
        }
    }
    for n in now.iter().filter(|n| !saved.iter().any(|f| f.name == n.name)) {
        out.push(format!("{} is new", n.name));
    }
    if out.len() > MAX_PRINT_DIFFS {
        let more = out.len() - MAX_PRINT_DIFFS;
        out.truncate(MAX_PRINT_DIFFS);
        out.push(format!("and {more} more"));
    }
    out
}

/// What a checkpoint's prints are next to the ones a job is started with.
#[derive(Debug, PartialEq)]
pub(super) enum PrintsCheck {
    /// The same files, content and all (`moved`: in another folder or on another machine).
    Same { moved: bool },
    /// Other prints: what differs.
    Differs(Vec<String>),
    /// A checkpoint made before content stamps, not in its own untouched folder: its prints
    /// can't be compared (why, and the sheet files it read that aren't here).
    Unchecked { why: String, missing: Vec<String> },
}

/// Compare the prints a checkpoint's job was made from with these (`files` at `pdfs`).
pub(super) fn check_prints(saved: &GuidedJob, pdfs: &str, files: &[PrintFile]) -> PrintsCheck {
    let moved = saved.pdfs_path != pdfs;
    if !saved.prints_files.is_empty() {
        let diff = prints_diff(&saved.prints_files, files);
        return if diff.is_empty() { PrintsCheck::Same { moved } } else { PrintsCheck::Differs(diff) };
    }
    if !moved && !saved.prints_stamp.is_empty() && saved.prints_stamp == legacy_prints_stamp(pdfs) {
        return PrintsCheck::Same { moved: false };
    }
    // The sheet files the old job read: at least their names can be looked for.
    let mut missing: Vec<String> = Vec::new();
    if let Some(sheets) = saved.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array) {
        for file in sheets.iter().filter_map(|sh| sh.get("file").and_then(Value::as_str)).take(4096) {
            if !files.iter().any(|f| f.name == file) && !missing.iter().any(|m| m == file) {
                missing.push(file.to_string());
            }
        }
    }
    missing.truncate(MAX_PRINT_DIFFS);
    let why = if moved {
        format!("it was made from the prints at {} before checkpoints kept their prints' content", saved.pdfs_path)
    } else {
        "it was made before checkpoints kept their prints' content, and the folder's files or change times are not the same".to_string()
    };
    PrintsCheck::Unchecked { why, missing }
}

/// The last part of a path written on any machine (a Windows or a Unix path): its file name.
pub(super) fn path_leaf(p: &str) -> &str {
    p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p)
}

/// Save the job's drawing (its state inside) to the job's checkpoint; a failure is a note, not
/// a stop.
pub(super) fn write_checkpoint(s: &mut Session, job: &GuidedJob) {
    let Some(path) = job.checkpoint.clone() else { return };
    if super::file::io().is_none() {
        return;
    }
    let started = web_time::Instant::now();
    if save_job(s, job).is_err() {
        return;
    }
    let written = store_checkpoint(s, &path);
    // How long it took, and the peak memory after it (a checkpoint per stage must not be the
    // job's peak: compare with the stage's line).
    let peak = super::memstat::process_mb().map_or_else(String::new, |(_, p)| format!(" (peak memory {p} MB)"));
    let how = match &written {
        Ok(Stored::Appended(n)) => format!("appended ({:.1} MB)", *n as f64 / 1e6),
        Ok(Stored::Whole(n)) => format!("written ({:.1} MB)", *n as f64 / 1e6),
        Err(_) => "not written".to_string(),
    };
    progress_line(&format!("  checkpoint {how} in {:.1} s{peak}", started.elapsed().as_secs_f64()));
    if let Err(e) = written {
        s.echo(format!("guided: the job's checkpoint couldn't be written to {path}: {e}"));
    }
}

/// How a checkpoint was stored, and the bytes written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stored {
    /// The parts that changed, appended to the last checkpoint.
    Appended(u64),
    /// The whole file.
    Whole(u64),
}

/// Store the job's drawing as its checkpoint at `path` (Q6576). When the file there is still the
/// checkpoint this drawing last wrote (or was resumed from), only the parts that changed since are
/// encoded and appended, with a new index: the model's unchanged chunks are neither encoded nor
/// held twice. A checkpoint cut short while appending reads as the one before it (the last complete
/// index). Otherwise, and when the superseded parts would be too much of the file, the whole file
/// is written aside and moved over the last one, so a crash mid-write keeps the last checkpoint.
/// The file has no preview: it is written again and again, and the preview renders all of model
/// space.
pub(super) fn store_checkpoint(s: &mut Session, path: &str) -> std::result::Result<Stored, String> {
    use cadaddy_io::cdy::{Output, SaveState};
    let prev = s.state().ok().and_then(|st| st.job_checkpoint.clone()).filter(|c| c.holds(path));
    let held = prev.as_ref().and_then(|c| c.state().downcast_ref::<SaveState>()).filter(|h| prev.as_ref().is_some_and(|c| c.file_len() == h.len));
    let (stored, state) = {
        let d = s.doc().map_err(|e| e.to_string())?;
        let (out, state) = cadaddy_io::cdy::save(d, held, &|| None)?;
        match out {
            Output::Append { from, bytes, index_at } => match super::file::append_cdy(path, from, &bytes, index_at) {
                Ok(()) => (Stored::Appended(bytes.len() as u64), state),
                // The file was cut back to the last checkpoint: write it whole.
                Err(_) => {
                    drop(bytes);
                    let (Output::Full(bytes), state) = cadaddy_io::cdy::save(d, None, &|| None)? else {
                        return Err("the .cdy saver didn't write the whole file".into());
                    };
                    (Stored::Whole(replace_checkpoint(path, &bytes)?), state)
                }
            },
            Output::Full(bytes) => (Stored::Whole(replace_checkpoint(path, &bytes)?), state),
        }
    };
    if let Ok(st) = s.state_mut() {
        st.job_checkpoint = super::file::CdySaved::new(path, std::sync::Arc::new(state));
    }
    Ok(stored)
}

/// Write a whole checkpoint aside, then move it over the last one: a crash mid-write keeps the
/// last checkpoint. The bytes written.
pub(super) fn replace_checkpoint(path: &str, bytes: &[u8]) -> std::result::Result<u64, String> {
    let p = std::path::Path::new(path);
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let part = p.with_extension("cdy.part");
    crate::writefile::write(&part, bytes).map_err(|e| e.to_string())?;
    crate::writefile::rename(&part, p).map_err(|e| e.to_string())?;
    Ok(bytes.len() as u64)
}

/// Whether the file at `path` is a job's checkpoint (a drawing holding a job's state): one the
/// caller names may be written over; any other file there is the caller's and is never touched.
pub(super) fn is_job_checkpoint(path: &str) -> bool {
    checkpoint_agent(path).is_some_and(|a| a.get("guided_job").is_some())
}

/// The agent state of the drawing at `path`: from a .cdy file without reading its drawing (a
/// hotel's is gigabytes in memory), else from the drawing the io hooks read.
pub(super) fn checkpoint_agent(path: &str) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let text = match cadaddy_io::cdy::agent(&bytes) {
        Ok(text) => text?,
        Err(_) => (super::file::io()?.read)(&bytes, path).ok()?.agent.into_inner()?,
    };
    serde_json::from_str(&text).ok()
}

/// The unfinished job of this goal a checkpoint holds (its prints are checked by the caller:
/// [`check_prints`]; its drawing is read when the job goes on from it: [`checkpoint_drawing`]).
pub(super) fn read_checkpoint(path: &str, goal: &JobGoal) -> Option<GuidedJob> {
    let job: GuidedJob = serde_json::from_value(checkpoint_agent(path)?.get("guided_job")?.clone()).ok()?;
    (job.goal == *goal && !job.is_done()).then_some(job)
}

/// A checkpoint's drawing (its job state inside).
/// With what the file holds matched to the drawing read from it, when it can be: the job's next
/// checkpoint then appends only what changed ([`store_checkpoint`]).
pub(super) fn checkpoint_drawing(path: &str) -> Result<(cadaddy_doc::Drawing, Option<cadaddy_io::cdy::SaveState>)> {
    let hooks = super::file::io().ok_or_else(|| bad("job.start", "no file reader to read the checkpoint with"))?;
    let bytes = std::fs::read(path).map_err(|e| bad("job.start", format!("checkpoint {path} couldn't be read: {e}")))?;
    let d = (hooks.read)(&bytes, path).map_err(|e| bad("job.start", format!("checkpoint {path} couldn't be read: {e}")))?;
    let seed = cadaddy_io::cdy::is_cdy(&bytes).then(|| cadaddy_io::cdy::seed(&d, &bytes)).flatten();
    Ok((d, seed))
}

/// The stages' names.
pub(super) fn labels(stages: &[StageName]) -> Vec<&'static str> {
    stages.iter().map(|n| n.label()).collect()
}

/// This build's reading code: the version and a hash of the engine's sources and the crates
/// below it (`build.rs`). Two builds of the same sources stamp the same on any machine.
pub fn source_stamp() -> &'static str {
    concat!(env!("CARGO_PKG_VERSION"), "+src.", env!("CADADDY_SOURCE_STAMP"))
}

/// What a resumed job does with the stages its checkpoint holds (`job.start {refresh}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refresh {
    /// Run again, from the first of them on, the stages another build read (the default): a
    /// rebuild from a checkpoint reads the prints as a whole job of this build does.
    Stale,
    /// Run again from this stage on, whoever read it; the earlier ones are kept.
    From(StageName),
    /// Keep every stage, read by whichever build (said in the note and a finding).
    Keep,
}

pub(super) fn parse_refresh(p: &Value) -> Result<Refresh> {
    match p.get("refresh") {
        None | Some(Value::Null | Value::Bool(true)) => Ok(Refresh::Stale),
        Some(Value::Bool(false)) => Ok(Refresh::Keep),
        Some(Value::String(v)) => {
            let v = v.trim().to_ascii_lowercase();
            match v.as_str() {
                "stale" => Ok(Refresh::Stale),
                "none" => Ok(Refresh::Keep),
                _ => StageName::ALL.iter().find(|n| n.label() == v).map(|n| Refresh::From(*n)).ok_or_else(|| {
                    let names: Vec<&str> = StageName::ALL.iter().map(|n| n.label()).collect();
                    bad("job.start", format!("refresh is \"stale\", \"none\" or a stage ({}), not {v:?}", names.join(", ")))
                }),
            }
        }
        Some(other) => Err(bad("job.start", format!("refresh is \"stale\", \"none\" or a stage name, not {other}"))),
    }
}

/// The stages of a job that ran (done or waiting on answers) in another build than this one, or
/// before stages were stamped.
pub(super) fn other_build_stages(job: &GuidedJob) -> Vec<StageName> {
    job.stages
        .iter()
        .filter(|st| matches!(st.status, StageStatus::Done | StageStatus::Paused) && st.build.as_deref() != Some(source_stamp()))
        .map(|st| st.name)
        .collect()
}

/// The stage a resumed job runs again from (with every stage after it), if any: under
/// `refresh`, of the stages that ran.
pub(super) fn refresh_from(job: &GuidedJob, refresh: Refresh) -> Option<StageName> {
    let from = match refresh {
        Refresh::Stale => other_build_stages(job).first().copied(),
        Refresh::From(stage) => Some(stage),
        Refresh::Keep => None,
    }?;
    job.stages.iter().any(|st| st.name >= from && matches!(st.status, StageStatus::Done | StageStatus::Paused | StageStatus::Error)).then_some(from)
}

/// The rooms stage imports the plans into the job's drawing: a job run again from it, or from
/// before it, starts from the prints (the drawing is that build's reading too).
pub(super) fn refresh_starts_over(from: StageName) -> bool {
    from <= StageName::Rooms
}

/// A job started over from the prints of a checkpoint's job: its answers (asked again, the same
/// questions take them) and what they set carry over.
pub(super) fn carry_into(job: &mut GuidedJob, saved: &GuidedJob) {
    job.id.clone_from(&saved.id);
    job.created.clone_from(&saved.created);
    job.carry = saved
        .stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()))
        .filter(|q| q.answer.is_some())
        .cloned()
        .collect();
    job.rules.clone_from(&saved.rules);
    job.storey_ft = saved.storey_ft;
    job.levels_given.clone_from(&saved.levels_given);
    job.level_answers.clone_from(&saved.level_answers);
    job.audit.clone_from(&saved.audit);
    // The documents it was given, when not given again.
    if job.submittals.is_empty() {
        job.submittals.clone_from(&saved.submittals);
    }
    if job.sprinkler_files.is_empty() {
        job.sprinkler_files.clone_from(&saved.sprinkler_files);
    }
    if job.specs.is_empty() && !job.specs_declined {
        job.specs.clone_from(&saved.specs);
        job.specs_declined = saved.specs_declined;
    }
    if job.cost_db.is_none() {
        job.cost_db.clone_from(&saved.cost_db);
    }
    // Ids go on from the checkpoint's: one asked again takes its earlier id.
    job.question_seq = saved.question_seq;
    job.finding_seq = saved.finding_seq;
}

/// Q6021 MUST 1: a default is plausible only when the thing it confirms is real.
/// Rooms: area > 0 and a room-like name (not a material, height label, or note fragment).
/// Devices: a known type (unknown symbols with default "skip" are not plausible).
/// When there is no evidence at all, assume plausible (the question was asked for a reason).
pub(super) fn is_plausible_default(q: &Question) -> bool {
    match (q.stage, &q.kind) {
        // Room verify: "name and area right?" — only when the evidence has values with
        // area_sqft.  A room at 0 sf or with a junk name is implausible; no evidence means
        // the question predates the guard and keeps its default.
        (StageName::Rooms, QuestionKind::Verify) => {
            let vals = match q.evidence.as_ref().and_then(|e| e.values.as_ref()) {
                Some(v) => v,
                None => return true, // no evidence → assume plausible
            };
            // Only gate rooms whose evidence carries area_sqft (the room-verify pattern).
            let Some(area) = vals.get("area_sqft").and_then(Value::as_f64) else {
                return true;
            };
            if area <= 0.0 {
                return false;
            }
            let name = vals.get(key::ROOM).or_else(|| vals.get("room_name")).and_then(Value::as_str).unwrap_or("");
            is_room_like_name(name)
        }
        // Device unknown-symbol questions default "skip": not plausible (unknown type).
        (StageName::Devices, QuestionKind::Completeness) if q.default.as_deref() == Some("skip") => false,
        _ => true,
    }
}

/// Names that look like rooms (not junk labels read as rooms).
pub(super) fn is_room_like_name(name: &str) -> bool {
    let upper = name.trim().to_uppercase();
    if upper.is_empty() {
        return false;
    }
    // A room number alone (digits, possibly with a letter suffix) is fine.
    if upper.chars().all(|c| c.is_ascii_alphanumeric()) && upper.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    // Reject names that are clearly not rooms: building materials, notes, single words that are
    // structural/finish labels, or very short fragments.
    for bad_name in cadaddy_mepfix::wordrules::words("rooms.not_rooms") {
        // Exact match or the entire name is one of these words (possibly with punctuation).
        let cleaned: String = upper.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect();
        if cleaned.split_whitespace().all(|w| cadaddy_mepfix::wordrules::words("rooms.not_rooms").contains(&w)) {
            return false;
        }
        if cleaned == *bad_name {
            return false;
        }
    }
    // Very short single-word names without a number are suspect.
    if !upper.contains(' ') && upper.len() <= 3 && !upper.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    true
}

/// Take the defaults of the questions the job doesn't ask: in auto mode every question with a
/// default; else only the verify samples after the first [`VERIFY_ASKED`] (a spot check). A
/// question in [`GuidedJob::always_ask`] is never taken by default.
///
/// Q6021 MUST 1: in auto mode, implausible defaults are **rejected** (not confirmed): the
/// answer is `"Rejected"` with `answered_by = "auto_guard"`, and the question is listed in
/// the report.  How many were answered (accepted + rejected).
/// A plan given its one-storey building's floor, to confirm (`level_source` `default`: a set of
/// one storey only): its level question's default ("Level 1"), taken by a person or by auto
/// mode, is that floor, so the plan is built on it. What it changed, or None for another answer.
pub(super) fn confirm_plan_level(job: &mut GuidedJob, q: &Question, text: &str) -> Option<String> {
    if q.stage != StageName::Classify || !q.question.contains("names no level") || q.default.as_deref() != Some(text) {
        return None;
    }
    let level = text.strip_prefix("Level")?.trim().to_string();
    if level.is_empty() || level.len() > 8 || cadaddy_walk3d::levels::is_datum_name(&level) {
        return None;
    }
    let number = q.evidence.as_ref().and_then(|e| e.sheet.clone()).filter(|n| !n.is_empty())?;
    set_sheet_fact(job, &number, key::LEVEL, &level);
    Some(format!("sheet {number} is level {level}"))
}

/// `answered_by` of an always-asked question an unattended job answered with its default, which
/// leaves the model buildable (Q6668): an assumption, listed in the report for review.
pub const ASSUMED: &str = "assumed";

pub(super) fn auto_answer(job: &mut GuidedJob, name: StageName) -> usize {
    let (auto, always) = (job.auto, std::mem::take(&mut job.always_ask));
    let mut answered = Vec::new();
    let mut confirmed: Vec<Question> = Vec::new();
    let assume = std::mem::take(&mut job.assume_in_auto);
    if let Some(st) = job.stage_mut(name) {
        let asked = st.questions.iter_mut().chain(st.completeness.iter_mut()).map(|q| (q, !auto));
        let samples = st.verify.iter_mut().enumerate().map(|(i, q)| (q, !auto && i < VERIFY_ASKED));
        for (q, asked) in asked.chain(samples) {
            // Q6668: unattended, an always-asked question whose default leaves the model
            // buildable takes it as an assumption (listed in the report) instead of stopping.
            if auto && q.answer.is_none() && always.contains(&q.id) && assume.contains(&q.id) {
                if let Some(def) = q.default.clone() {
                    q.answer = Some(Value::String(def));
                    q.answered_by = Some(ASSUMED.into());
                    answered.push(q.id.clone());
                }
                continue;
            }
            if q.answer.is_none() && !asked && !always.contains(&q.id) && q.default.is_some() {
                if is_plausible_default(q) {
                    let def = q.default.clone().unwrap_or_default();
                    q.answer = Some(Value::String(def));
                    q.answered_by = Some("default".into());
                    confirmed.push(q.clone());
                } else {
                    q.answer = Some(Value::String("Rejected".into()));
                    q.answered_by = Some("auto_guard".into());
                }
                answered.push(q.id.clone());
            }
        }
    }
    job.always_ask = always;
    job.assume_in_auto = assume;
    // A default that is a plan's level is applied as the answer would be.
    for q in &confirmed {
        if let Some(def) = q.default.as_deref() {
            let _ = confirm_plan_level(job, q, def);
        }
    }
    sync_worklist(job);
    answered.len()
}

/// Every question is on the worklist (the app's palette answers from it), resolved once answered
/// (by default too: Q5278 MUST 4, the worklist agrees with the open questions).
pub fn sync_worklist(job: &mut GuidedJob) {
    let mut at: std::collections::HashMap<String, usize> = job.worklist.iter().enumerate().map(|(i, w)| (w.id.clone(), i)).collect();
    let questions: Vec<Question> =
        job.stages.iter().flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter())).cloned().collect();
    for q in &questions {
        match at.get(&q.id).and_then(|&i| job.worklist.get_mut(i)) {
            Some(w) => {
                if let Some(a) = &q.answer
                    && w.status != "resolved"
                {
                    w.status = "resolved".into();
                    w.resolution = Some(a.clone());
                }
            }
            None => {
                job.add_question_to_worklist(q);
                at.insert(q.id.clone(), job.worklist.len().saturating_sub(1));
            }
        }
    }
}

/// How the job's questions were answered: (by default, by the agent or user, rejected, open).
pub(super) fn answer_counts(job: &GuidedJob) -> (usize, usize, usize, usize) {
    let (mut automatic, mut by_you, mut rejected, mut open) = (0, 0, 0, 0);
    for q in job.stages.iter().flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter())) {
        match (&q.answer, q.answered_by.as_deref()) {
            (None, _) => open += 1,
            // (the sheet-index checkpoint a job was told to go on past: `go_on`)
            (Some(_), Some("default" | "go_on" | ASSUMED)) => automatic += 1,
            (Some(_), Some("auto_guard")) => rejected += 1,
            _ => by_you += 1,
        }
    }
    (automatic, by_you, rejected, open)
}

/// The always-asked questions an unattended job answered with their default (Q6668): id,
/// question, the answer assumed and its stage.
pub(super) fn assumed_questions(job: &GuidedJob) -> Vec<Value> {
    job.stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()))
        .filter(|q| q.answered_by.as_deref() == Some(ASSUMED))
        .map(|q| {
            let answer = q.answer.as_ref().and_then(Value::as_str).unwrap_or("");
            json!({"id": q.id, "stage": q.stage.label(), "question": q.question, "assumed": answer})
        })
        .collect()
}

/// The job's mode and how its questions were answered, in words too.
pub(super) fn answers_value(job: &GuidedJob) -> Value {
    let (automatic, by_you, rejected, open) = answer_counts(job);
    let mut note = format!("{automatic} answered automatically, {by_you} by you");
    if rejected > 0 {
        note.push_str(&format!(", {rejected} rejected by auto-guard (implausible defaults)"));
    }
    let assumed = assumed_questions(job).len();
    if assumed > 0 {
        note.push_str(&format!(" ({assumed} of them always-asked questions assumed with their default, for review)"));
    }
    if open > 0 {
        note.push_str(&format!(", {open} waiting for an answer"));
    }
    if job.auto {
        if rejected > 0 {
            note.push_str(" (auto mode with guard: plausible defaults accepted, implausible rejected)");
        } else {
            note.push_str(" (auto mode: every question with a default took it)");
        }
    }
    json!({"mode": if job.auto { "auto" } else { "interactive" }, "automatic": automatic, "assumed": assumed, "by_you": by_you, "rejected": rejected, "open": open, "note": note})
}

/// A question as `job.next` gives it: with the sheet it is about and its picture, when known.
pub(super) fn question_value(job: &GuidedJob, q: &Question) -> Value {
    let ev = q.evidence.as_ref();
    let sheet = ev.and_then(|e| e.sheet.clone()).or_else(|| ev.and_then(|e| e.at).and_then(|at| job.level_at(at)).map(|r| r.number.clone()));
    let crop = ev.and_then(|e| e.crop_png_path.clone().or_else(|| e.leftovers.iter().find_map(|l| l.crop_path.clone())));
    // A picture whose folder went (the job's drawing closed, a left-over swept) isn't offered.
    let crop = super::jobtemp::still_there(crop);
    json!({
        "id": q.id,
        "stage": q.stage,
        "question": q.question,
        "why": q.why,
        "choices": q.choices,
        "evidence": q.evidence,
        "sheet": sheet,
        "crop": crop,
        "default": q.default,
        "answer_schema": q.answer_schema,
        key::KIND: q.kind,
        "always_asked": job.always_ask.contains(&q.id),
        "if_changed": if_changed(job, q),
    })
}

/// The first stage an answer other than the default runs again ([`answer_effect`]'s), by the
/// kind of question.
pub(super) fn rerun_stage_of(q: &Question) -> Option<StageName> {
    match q.stage {
        StageName::Classify
            if q.question.contains("discipline") || q.question.contains("names no level") || q.question.starts_with(FLOOR_PLAN_FILED_QUESTION) =>
        {
            Some(StageName::Rooms)
        }
        StageName::Levels if q.question.contains("floor-to-floor") || question_level(q).is_some() => Some(StageName::BimBuild),
        StageName::Rooms => Some(StageName::Rooms),
        StageName::Devices if q.question.contains("Unknown symbol") || q.question.starts_with("No device") || q.kind == QuestionKind::Verify => {
            Some(StageName::Devices)
        }
        StageName::BimBuild if q.question.starts_with(super::strokesheets::TABLE_QUESTION) => Some(StageName::BimBuild),
        _ => None,
    }
}

/// What answering a question with something other than its default runs again, and about how
/// long that takes (the stages' last run times): `{reruns, about_s, note}`; `{applies_to}` when
/// the stage hasn't run yet; null when no answer runs anything again.
pub(super) fn if_changed(job: &GuidedJob, q: &Question) -> Value {
    let Some(from) = rerun_stage_of(q) else { return Value::Null };
    let ran: Vec<&StageState> =
        job.stages.iter().filter(|st| st.name >= from && !matches!(st.status, StageStatus::Skipped | StageStatus::Pending)).collect();
    if ran.is_empty() {
        return json!({"applies_to": from.label(), "note": format!("read when {} runs", from.label())});
    }
    let names: Vec<&str> = ran.iter().map(|st| st.name.label()).collect();
    let ms: u64 = ran.iter().filter_map(|st| st.elapsed_ms).fold(0u64, u64::saturating_add);
    let secs = (ms as f64 / 1000.0).ceil();
    json!({
        "reruns": names,
        "about_s": secs,
        "note": format!(
            "an answer other than the default runs {} again (about {secs:.0} s); answers sent together in job.answer {{answers: [...]}} run it once",
            names.join(", ")
        ),
    })
}

/// The numbers in a stage's result (counts, lengths, list sizes), flattened to `a.b` keys: what
/// an answer's re-run is compared by.
pub(super) fn digest(v: &Value) -> BTreeMap<String, Value> {
    fn walk(v: &Value, key: String, depth: usize, out: &mut BTreeMap<String, Value>) {
        if out.len() >= MAX_DIGEST {
            return;
        }
        match v {
            Value::Number(_) | Value::Bool(_) if !key.is_empty() => {
                out.insert(key, v.clone());
            }
            Value::Array(a) if !key.is_empty() => {
                out.insert(format!("{key}.len"), json!(a.len()));
            }
            Value::Object(o) if depth < 3 => {
                for (k, x) in o {
                    if k.ends_with("_ms") {
                        continue;
                    }
                    walk(x, if key.is_empty() { k.clone() } else { format!("{key}.{k}") }, depth + 1, out);
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    walk(v, String::new(), 0, &mut out);
    out
}

/// What changed between two digests of a stage's result.
pub(super) fn digest_changes(stage: StageName, before: &BTreeMap<String, Value>, after: &BTreeMap<String, Value>) -> Vec<Value> {
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter(|k| before.get(*k) != after.get(*k))
        .take(MAX_VERIFY_SAMPLES * 2)
        .map(|k| json!({"stage": stage.label(), "what": k, "before": before.get(k), "after": after.get(k)}))
        .collect()
}

/// Set `from` and the stages after it to run again: their questions are kept aside so the
/// answers carry over to the same questions asked again, and their findings are dropped (the
/// re-run finds them again). The stages reset, with their result digests.
pub(super) fn reset_from(job: &mut GuidedJob, from: StageName) -> Vec<(StageName, BTreeMap<String, Value>)> {
    let mut reset = Vec::new();
    let mut carry = Vec::new();
    for st in job.stages.iter_mut().filter(|st| st.name >= from && !matches!(st.status, StageStatus::Skipped | StageStatus::Pending)) {
        reset.push((st.name, st.result.as_ref().map(digest).unwrap_or_default()));
        carry.extend(std::mem::take(&mut st.questions));
        carry.extend(std::mem::take(&mut st.verify));
        carry.extend(std::mem::take(&mut st.completeness));
        st.status = StageStatus::Pending;
        st.result = None;
        st.error = None;
        st.build = None;
    }
    let names: BTreeSet<StageName> = reset.iter().map(|(n, _)| *n).collect();
    let dropped: BTreeSet<String> = job.findings.iter().filter(|f| names.contains(&f.stage)).map(|f| f.id.clone()).collect();
    job.findings.retain(|f| !dropped.contains(&f.id));
    job.worklist.retain(|w| !dropped.contains(&w.id));
    job.carry.extend(carry);
    reset
}

/// After a stage ran again: the questions it asks again (same kind and text) take their earlier
/// id and answer; earlier answered questions it doesn't ask again are kept, answered; earlier
/// open ones leave the worklist.
pub(super) fn carry_answers(job: &mut GuidedJob, name: StageName) {
    let (old, keep): (Vec<Question>, Vec<Question>) = std::mem::take(&mut job.carry).into_iter().partition(|q| q.stage == name);
    job.carry = keep;
    if old.is_empty() {
        return;
    }
    let mut renamed: Vec<(String, String)> = Vec::new();
    let mut used = vec![false; old.len()];
    if let Some(st) = job.stage_mut(name) {
        for q in st.questions.iter_mut().chain(st.verify.iter_mut()).chain(st.completeness.iter_mut()) {
            let found = old.iter().enumerate().find(|(i, o)| !used.get(*i).copied().unwrap_or(true) && o.kind == q.kind && o.question == q.question);
            if let Some((i, o)) = found {
                if let Some(u) = used.get_mut(i) {
                    *u = true;
                }
                renamed.push((q.id.clone(), o.id.clone()));
                q.id = o.id.clone();
                if o.answer.is_some() {
                    q.answer = o.answer.clone();
                    q.answered_by = o.answered_by.clone();
                    q.answered_at = o.answered_at.clone();
                }
            }
        }
    }
    for (new, old_id) in &renamed {
        job.worklist.retain(|w| w.id != *new);
        if job.always_ask.remove(new) {
            job.always_ask.insert(old_id.clone());
        }
        if job.assume_in_auto.remove(new) {
            job.assume_in_auto.insert(old_id.clone());
        }
    }
    let mut gone = BTreeSet::new();
    for (o, u) in old.into_iter().zip(used) {
        if u {
            continue;
        }
        if o.answer.is_some() {
            if let Some(st) = job.stage_mut(name) {
                match o.kind {
                    QuestionKind::Verify => st.verify.push(o),
                    QuestionKind::Completeness => st.completeness.push(o),
                    QuestionKind::Doubt => st.questions.push(o),
                }
            }
        } else {
            gone.insert(o.id);
        }
    }
    job.worklist.retain(|w| !gone.contains(&w.id));
}

/// A floor to floor height in feet from an answer: `12'-0"`, `11'-6"`, `12 ft`, `12`.
pub fn parse_feet(text: &str) -> Option<f64> {
    let t = text.trim();
    let num = |s: &str| -> Option<f64> {
        let digits: String = s.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        digits.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    let feet = match t.split_once('\'') {
        Some((ft, rest)) => {
            let inches = rest.trim_start_matches(['-', ' ']).split('"').next().and_then(num).unwrap_or(0.0);
            num(ft)? + inches / 12.0
        }
        None => num(t)?,
    };
    Some(feet).filter(|f| *f > 0.0 && *f <= 100.0)
}

/// A level's elevation in feet from an answer: `12'-6"`, `-4'-0"`, `0`, `EL. 112'-0"`, `112.5 ft`.
pub fn parse_elevation(text: &str) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_prefix("EL.").or_else(|| t.strip_prefix("EL")).or_else(|| t.strip_prefix("el.")).unwrap_or(t).trim();
    let (sign, t) = match t.strip_prefix('-') {
        Some(rest) => (-1.0, rest.trim()),
        None => (1.0, t.strip_prefix('+').unwrap_or(t).trim()),
    };
    if !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    // "0" is an elevation (parse_feet takes heights only).
    let zero = t.trim_end_matches(['\'', '"', ' ', '-']).trim_end_matches("ft").trim().trim_end_matches(['0', '.']).is_empty();
    let feet = if zero { 0.0 } else { parse_feet_any(t)? };
    Some(sign * feet).filter(|f| f.is_finite() && f.abs() <= MAX_ELEVATION_FT)
}

/// Farthest a level's elevation may be from the datum, up or down, in feet: a datum's height
/// above sea level (`EL. 112'-0"`) is an elevation the documents give.
pub(super) const MAX_ELEVATION_FT: f64 = 10_000.0;

/// Longest level name an answer may give.
pub(super) const MAX_LEVEL_NAME: usize = 40;

/// [`parse_feet`] without its floor-to-floor range.
pub(super) fn parse_feet_any(t: &str) -> Option<f64> {
    let num = |s: &str| -> Option<f64> {
        let digits: String = s.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        digits.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    match t.split_once('\'') {
        Some((ft, rest)) => {
            let inches = rest.trim_start_matches(['-', ' ']).split('"').next().and_then(num).unwrap_or(0.0);
            Some(num(ft)? + inches / 12.0)
        }
        None => num(t),
    }
}

/// What a level answer says: `{elevation_ft?, name?}` (`elevation_ft` a number or feet text,
/// `rename` for `name`), or text — `Correct` / `Yes, "2"` (it's right), `12'-6"` or
/// `Wrong elevation: 12'-6"` (the elevation), `Wrong name: Mezzanine` (the name),
/// `Mezzanine at 12'-6"` (both). `None` for an answer that says neither.
pub(super) fn level_answer(answer: &Value) -> Option<LevelAnswer> {
    let clean = |n: &str| -> Option<String> {
        let n = n.trim().trim_matches('"').trim();
        (!n.is_empty() && n.chars().count() <= MAX_LEVEL_NAME).then(|| n.to_string())
    };
    if let Some(o) = answer.as_object() {
        let elevation = o.get("elevation_ft").or_else(|| o.get("elevation")).and_then(|v| match v {
            Value::Number(n) => n.as_f64().filter(|f| f.is_finite() && f.abs() <= MAX_ELEVATION_FT),
            Value::String(t) => parse_elevation(t),
            _ => None,
        });
        let name = o.get("name").or_else(|| o.get("rename")).and_then(Value::as_str).and_then(clean);
        let confirmed = o.get("correct").and_then(Value::as_bool).unwrap_or(false);
        return (elevation.is_some() || name.is_some() || confirmed).then_some(LevelAnswer { elevation_ft: elevation, name, confirmed });
    }
    let text = answer.as_str()?.trim();
    let lower = text.to_ascii_lowercase();
    if lower == "correct" || lower.starts_with("yes") {
        return Some(LevelAnswer { confirmed: true, ..LevelAnswer::default() });
    }
    // "Wrong elevation: 12'-6"", "Different name: Mezzanine": what follows the colon.
    let (label, body) = match text.split_once(':') {
        Some((l, b)) => (l.to_ascii_lowercase(), b.trim()),
        None => (String::new(), text),
    };
    if let Some(e) = parse_elevation(body) {
        return Some(LevelAnswer { elevation_ft: Some(e), ..LevelAnswer::default() });
    }
    // "Mezzanine at 12'-6"" / "Mezzanine @ 12'-6"".
    let lb = body.to_ascii_lowercase();
    if let Some(i) = lb.rfind(" at ").map(|i| (i, 4)).or_else(|| lb.rfind(" @ ").map(|i| (i, 3)))
        && let (Some(head), Some(tail)) = (body.get(..i.0), body.get(i.0 + i.1..))
        && let Some(e) = parse_elevation(tail)
    {
        return Some(LevelAnswer { elevation_ft: Some(e), name: clean(head), confirmed: false });
    }
    if label.contains("name") {
        return clean(body).map(|n| LevelAnswer { name: Some(n), ..LevelAnswer::default() });
    }
    None
}

/// What an answer changes in the job: the rule or setting it adds (or the sheet facts it
/// corrects), and the first stage that has to run again for it. `None` when the answer keeps
/// what the job had, or when nothing in the job reads it. `Err` with the reason for an answer
/// that is neither one of the question's choices nor a value of its kind (Q6383): it is refused,
/// nothing in the job changed, and the question stays open. A choice the job has nothing to do
/// with is recorded.
pub(super) fn answer_effect(job: &mut GuidedJob, q: &Question) -> std::result::Result<(Option<StageName>, String), String> {
    let Some(answer) = &q.answer else { return Ok((None, String::new())) };
    // A pull request's answer is taken with the session (job.answer: the import and its re-run).
    if super::docsource::is_pull_question(q) {
        return Ok((None, String::new()));
    }
    let text = answer.as_str().map(str::trim).unwrap_or("");
    let chosen = !text.is_empty() && (q.default.as_deref() == Some(text) || q.choices.iter().any(|c| c == text));
    // An answer the question can't read: a choice is recorded, anything else refused.
    let unread = |why: &str| if chosen { Ok((None, format!("recorded; {why}"))) } else { Err(why.to_string()) };
    // The levels the drawings didn't give: the levels stage makes them.
    if q.stage == StageName::Levels && q.question.starts_with("No levels detected") {
        return match parse_level_list(text) {
            Some(names) => {
                let said = names.join(", ");
                job.levels_given = names;
                Ok((Some(StageName::Levels), format!("levels {said}")))
            }
            None => unread("name the levels bottom up, like \"1, 2, 3, R\""),
        };
    }
    // The sheet index's corrections (Q6517): learned as rules over the readers; the levels
    // stage on runs again (the sheets imported again when they already were).
    if is_sheet_index_question(q) && answer.is_object() {
        return match super::sheetcheck::parse_corrections(job, answer) {
            Ok(c) => {
                let effect = super::sheetcheck::learn(job, c, &q.id, q.answered_by.as_deref().unwrap_or(""));
                if job.sheets_loaded {
                    job.reimport = true;
                }
                Ok((Some(StageName::Levels), effect))
            }
            Err(e) => unread(&format!("not taken: {e}")),
        };
    }
    // A plan's scale, that it is no plan, or a small level kept as read (Q6360): the sheet's
    // scale is a correction over the readers (as the sheet index's), the sheets imported again.
    if super::planscale::is_scale_question(q) {
        use super::planscale::ScaleAnswer;
        let number = q.evidence.as_ref().and_then(|e| e.sheet.clone()).unwrap_or_default();
        let c = match super::planscale::read_answer(answer) {
            ScaleAnswer::Keep => return Ok((None, format!("kept: sheet {number} as read"))),
            ScaleAnswer::LeaveOut => super::sheetcheck::SheetCorrection { not_built: Some(true), ..Default::default() },
            ScaleAnswer::Scale(k, t) => super::sheetcheck::SheetCorrection { scale: Some(k), scale_text: Some(t), ..Default::default() },
            ScaleAnswer::Bad(e) => return unread(&format!("not a scale: {e}")),
        };
        if number.is_empty() {
            return Ok((None, "recorded; not taken: the question names no sheet".into()));
        }
        let effect = super::sheetcheck::learn(job, vec![(number, c)], &q.id, q.answered_by.as_deref().unwrap_or(""));
        if job.sheets_loaded {
            job.reimport = true;
        }
        return Ok((Some(StageName::Levels), effect));
    }
    // The sprinkler shop drawings the project's folder holds (Q6739): read when the answer says
    // so (the offered files, or a file or folder named), fire protection read again.
    if q.stage == StageName::MepRead && q.question.starts_with(SPRINKLER_OFFER_QUESTION) {
        if text.eq_ignore_ascii_case(LEAVE_FP_OUT) {
            return Ok((None, "fire protection left out: the sprinkler shop drawings are still needed".into()));
        }
        let files: Vec<String> = if text.eq_ignore_ascii_case(READ_OFFERED) {
            q.evidence
                .as_ref()
                .and_then(|e| e.values.as_ref())
                .and_then(|v| v.get("offered"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        } else if !text.is_empty() && std::path::Path::new(text).exists() {
            vec![text.to_string()]
        } else {
            Vec::new()
        };
        if files.is_empty() {
            return unread(&format!("answer \"{READ_OFFERED}\", a file or folder of sprinkler shop drawings, or \"{LEAVE_FP_OUT}\""));
        }
        for f in &files {
            if !job.sprinkler_files.contains(f) {
                job.sprinkler_files.push(f.clone());
            }
        }
        return Ok((Some(StageName::MepRead), format!("fire protection read again with the sprinkler shop drawings {}", files.join("; "))));
    }
    // The project manual's path, or "none" (Q6168).
    if q.stage == StageName::Classify && q.question.starts_with(NO_SPEC_QUESTION) {
        if text.eq_ignore_ascii_case("none") {
            job.specs_declined = true;
            no_spec_finding(job, "answered 'none'");
            return Ok((None, "the job goes on without a specification".into()));
        }
        job.specs = vec![text.to_string()];
        job.specs_how = vec![format!("given in answer: {text}")];
        return Ok((None, format!("the build reads the specification at {text}")));
    }
    // A level's elevation or name (or "Correct"), over what the job read.
    if q.stage == StageName::Levels
        && let Some(level) = question_level(q)
    {
        if let Some(why) = unread_level_fields(answer) {
            return Err(why);
        }
        if let Some(a) = level_answer(answer) {
            return level_effect(job, &level, a);
        }
        if text == "Not a level" {
            return Ok((None, "recorded".into()));
        }
        return unread(&format!(
            "answer with an elevation (\"12'-6\\\"\", within {MAX_ELEVATION_FT} ft of the datum) or {{\"name\": \"…\"}} to change level {level}"
        ));
    }
    if let Some(effect) = confirm_plan_level(job, q, text) {
        return Ok((Some(StageName::Rooms), effect));
    }
    if !text.is_empty() && q.default.as_deref() == Some(text) {
        return Ok((None, "kept what the job read".into()));
    }
    if q.stage == StageName::BimBuild
        && q.question.starts_with(SYMBOL_QUESTION)
        && !answer.as_str().is_some_and(|a| a.trim().eq_ignore_ascii_case("skip"))
    {
        return Ok((Some(StageName::BimBuild), "the build finds every copy of the drawing on the set as that object".into()));
    }
    if q.stage == StageName::BimBuild && q.question.starts_with(EQUIP_QUESTION) && answer.is_object() {
        return Ok((Some(StageName::BimBuild), "the build checks the drawings against the submittal's data".into()));
    }
    if q.stage == StageName::BimBuild
        && let Some(effect) = super::strokesheets::answer_effect(q, answer)
    {
        return match super::strokesheets::learned(q, answer) {
            Some(_) => Ok((Some(StageName::BimBuild), effect)),
            None => unread(effect.trim_start_matches("recorded; ")),
        };
    }
    if q.stage == StageName::BimBuild && q.question.starts_with(GEAR_QUESTION) && answer.get("height_in").is_some() {
        return Ok((Some(StageName::BimBuild), "the build lays the gear out with its size".into()));
    }
    if water_feed_learned(q, answer).is_some() {
        return Ok((Some(StageName::BimBuild), "the build pipes the floor's water as answered".into()));
    }
    let values = q.evidence.as_ref().and_then(|e| e.values.clone()).unwrap_or(Value::Null);
    let value = |k: &str| values.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let other = !text.is_empty() && !q.choices.iter().any(|c| c == text);
    match q.stage {
        StageName::Classify => {
            let number = q.evidence.as_ref().and_then(|e| e.sheet.clone()).unwrap_or_default();
            if q.question.contains("discipline") {
                // "E (Electrical)", "Yes, E" → E.
                let letter: String = text.trim_start_matches("Yes,").trim().chars().take_while(char::is_ascii_alphabetic).collect();
                if letter.eq_ignore_ascii_case("Other") {
                    return Ok((None, "recorded; the sheet keeps no discipline".into()));
                }
                if letter.is_empty() || letter.len() > 2 {
                    return unread("answer with the sheet's discipline letter, like \"E\" (or \"Other\")");
                }
                let letter = letter.to_ascii_uppercase();
                set_sheet_fact(job, &number, "discipline", &letter);
                return Ok((Some(StageName::Rooms), format!("sheet {number} is discipline {letter}")));
            }
            if q.question.contains("names no level") {
                if text == "Not a level plan" {
                    set_sheet_fact(job, &number, "type", "other");
                    return Ok((Some(StageName::Rooms), format!("sheet {number} is not read as a level plan")));
                }
                let level = text.trim_start_matches("Level").trim().to_string();
                // A level the sheet didn't have: typed, or one of the set's levels offered.
                let named = text != "Another level" && is_level_code(&level);
                if named && (other || text.starts_with("Level")) && !cadaddy_walk3d::levels::is_datum_name(&level) {
                    set_sheet_fact(job, &number, key::LEVEL, &level);
                    return Ok((Some(StageName::Rooms), format!("sheet {number} is level {level}")));
                }
                return unread("answer with the level (\"Level 3\") to move the sheet");
            }
            if q.question.starts_with(FLOOR_PLAN_FILED_QUESTION) {
                if text != FLOOR_PLAN_FILED_YES {
                    if !chosen {
                        return Err(format!("answer \"{FLOOR_PLAN_FILED_YES}\" or keep the sheet's type with the other choice"));
                    }
                    return Ok((None, format!("recorded; sheet {number} keeps its type")));
                }
                set_sheet_fact(job, &number, "type", "plan");
                let level = value(key::LEVEL);
                if !level.is_empty() && !cadaddy_walk3d::levels::is_datum_name(&level) {
                    set_sheet_fact(job, &number, key::LEVEL, &level);
                }
                return Ok((Some(StageName::Rooms), format!("sheet {number} is the floor plan")));
            }
            Ok((None, "recorded".into()))
        }
        StageName::Levels if q.question.contains("floor-to-floor") => match parse_feet(text) {
            Some(ft) => {
                job.storey_ft = Some(ft);
                Ok((Some(StageName::BimBuild), format!("floor to floor {ft:.2} ft")))
            }
            None => unread("give a height like 12'-0\" (over 0, up to 100 ft) to build with it"),
        },
        StageName::Rooms => {
            if job.always_ask.contains(&q.id) || q.question.starts_with("No rooms") {
                return Ok(if text.starts_with("There should be") {
                    (Some(StageName::Rooms), "rooms read again".into())
                } else {
                    (None, "the plans have no room tags".into())
                });
            }
            let (number, name) = match q.kind {
                QuestionKind::Verify => (value("number"), value(key::ROOM)),
                _ => (value("room_number"), value("room_name")),
            };
            let key = room_key(&number, &name);
            if text.starts_with("Not a room") {
                job.learn_rule(&key, "remove", &q.id, q.stage);
                Ok((Some(StageName::Rooms), format!("room {number} '{name}' is not a room")))
            } else if other && text.len() <= MAX_NAME_ANSWER && !text.chars().any(char::is_control) {
                job.learn_rule(&key, &format!("name:{text}"), &q.id, q.stage);
                Ok((Some(StageName::Rooms), format!("room {number} is named '{text}'")))
            } else {
                unread(&format!("answer with the room's name (up to {MAX_NAME_ANSWER} characters) to rename it"))
            }
        }
        StageName::Devices => {
            if job.always_ask.contains(&q.id) || q.question.starts_with("No device") {
                return Ok(if text.starts_with("There should be") {
                    (Some(StageName::Devices), "devices counted again".into())
                } else {
                    (None, "the sheets have no devices".into())
                });
            }
            if q.question.contains("Unknown symbol") {
                let tag = value("description");
                // A kind given (as `device_type` or typed) must be one: a short name.
                let kind = match answer.get(key::DEVICE_TYPE) {
                    Some(v) => Some(v.as_str().unwrap_or("").to_string()),
                    None => (other && text != "skip").then(|| text.to_string()),
                };
                return match kind {
                    Some(k) if !k.trim().is_empty() && k.len() <= MAX_NAME_ANSWER && !k.chars().any(char::is_control) => {
                        job.learn_rule(&format!("symbol:{tag}"), &format!("device:{k}"), &q.id, q.stage);
                        Ok((Some(StageName::Devices), format!("symbols tagged '{tag}' count as {k}")))
                    }
                    Some(_) => {
                        unread(&format!("name the kind of device symbols tagged '{tag}' are (up to {MAX_NAME_ANSWER} characters), or \"skip\""))
                    }
                    None => Ok((None, format!("symbols tagged '{tag}' stay uncounted"))),
                };
            }
            if q.kind == QuestionKind::Verify && text == "Not a device" {
                let tag = value("tag");
                job.learn_rule(&format!("tag:{tag}"), "not_device", &q.id, q.stage);
                return Ok((Some(StageName::Devices), format!("symbols tagged '{tag}' are not devices")));
            }
            Ok((None, "recorded".into()))
        }
        _ => Ok((None, "recorded; nothing in the job reads this answer yet".into())),
    }
}

/// Longest name an answer may give (a room's, a device kind's).
pub(super) const MAX_NAME_ANSWER: usize = 80;

/// Whether `code` (what follows "Level" in an answer) can be a level: short, letters, digits and
/// `-_.` or spaces, and no measurement (`-9 ft`, `12'-6"` is an elevation, not a level).
pub(super) fn is_level_code(code: &str) -> bool {
    let code = code.trim();
    let measure = parse_elevation(code).is_some() && code.chars().any(|c| !c.is_alphanumeric() && c != '.');
    !code.is_empty() && code.len() <= 8 && code.chars().all(|c| c.is_alphanumeric() || " -_.".contains(c)) && !measure
}

/// What a level answer's fields give that is no level fact: an elevation out of range or not a
/// number, a name that is empty, too long or not text (Q6383: `{elevation_ft: -1e9}` was dropped
/// and the question closed).
pub(super) fn unread_level_fields(answer: &Value) -> Option<String> {
    let o = answer.as_object()?;
    if let Some(v) = o.get("elevation_ft").or_else(|| o.get("elevation")) {
        let ok = match v {
            Value::Number(n) => n.as_f64().is_some_and(|f| f.is_finite() && f.abs() <= MAX_ELEVATION_FT),
            Value::String(t) => parse_elevation(t).is_some(),
            _ => false,
        };
        if !ok {
            return Some(format!("{v} is not an elevation: give feet within {MAX_ELEVATION_FT} ft of the datum, like 12.5 or \"12'-6\\\"\""));
        }
    }
    if let Some(v) = o.get("name").or_else(|| o.get("rename")) {
        let n = v.as_str().map(|t| t.trim().trim_matches('"').trim()).unwrap_or("");
        if n.is_empty() || n.chars().count() > MAX_LEVEL_NAME || n.chars().any(char::is_control) {
            return Some(format!("the level's name must be text of 1 to {MAX_LEVEL_NAME} characters"));
        }
    }
    None
}

/// The level a levels-stage question is about (its evidence's `level`).
pub(super) fn question_level(q: &Question) -> Option<String> {
    let v = q.evidence.as_ref()?.values.as_ref()?.get(key::LEVEL)?.as_str()?.trim();
    (!v.is_empty() && v != "?").then(|| v.to_string())
}

/// Whether `code` (a sheet's level: `2`, `R`) or its model name (`Level 2`) is `key`.
pub(super) fn same_level(code: &str, key: &str) -> bool {
    let key = key.trim();
    code.trim().eq_ignore_ascii_case(key) || level_name(code.trim()).eq_ignore_ascii_case(key)
}

/// The answer the user gave for the level `code` (a sheet's level), if any.
pub(super) fn answered_level<'a>(job: &'a GuidedJob, code: &str) -> Option<&'a LevelAnswer> {
    job.level_answers.iter().find(|(k, _)| same_level(code, k)).map(|(_, a)| a)
}

/// A level answer into the job: an elevation builds the model again with it; a name renames the
/// model's level (now when the model is built, else when it is); "Correct" marks the level the
/// user's.
pub(super) fn level_effect(job: &mut GuidedJob, level: &str, a: LevelAnswer) -> std::result::Result<(Option<StageName>, String), String> {
    // "2" and "Level 2" are one level.
    let key = level_name(level.trim()).to_ascii_uppercase();
    if job.level_answers.len() >= MAX_QUESTIONS_PER_STAGE && !job.level_answers.contains_key(&key) {
        return Err(format!("too many level answers (at most {MAX_QUESTIONS_PER_STAGE})"));
    }
    let entry = job.level_answers.entry(key).or_default();
    entry.confirmed = true;
    let mut said = Vec::new();
    if let Some(n) = &a.name {
        entry.name = Some(n.clone());
        said.push(format!("level {level} is named {n}"));
    }
    if let Some(e) = a.elevation_ft {
        entry.elevation_ft = Some(e);
        said.push(format!("level {level} is at {}", cadaddy_walk3d::feet(e)));
        return Ok((Some(StageName::BimBuild), said.join("; ")));
    }
    if said.is_empty() {
        return Ok((None, format!("level {level} confirmed by you (source user)")));
    }
    Ok((None, said.join("; ")))
}

/// The level answers onto the built model's levels: their names, and the user as their source.
/// Returns what changed.
pub(super) fn apply_level_answers(s: &mut Session, job: &GuidedJob) -> Vec<String> {
    let mut changes = Vec::new();
    if job.level_answers.is_empty() {
        return changes;
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "guided") else { return changes };
    for (key, a) in &job.level_answers {
        let found = sp
            .levels
            .iter()
            .find(|l| same_level(key, &l.name) || a.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&l.name)))
            .map(|l| l.name.clone());
        let Some(mut current) = found else { continue };
        if let Some(n) = a.name.as_deref().filter(|n| !n.eq_ignore_ascii_case(&current))
            && sp.rename_level(&current, n).is_ok()
        {
            changes.push(format!("{current} renamed {n}"));
            current = n.to_string();
        }
        if sp.level_source(&current) != Some("user") {
            sp.set_level_source(&current, "user");
            changes.push(format!("{current}: source user"));
        }
    }
    if !changes.is_empty()
        && let Ok(spec) = serde_json::to_value(&sp)
        && s.execute("bspec.set", &json!({"replace": true, "spec": spec})).is_err()
    {
        changes.clear();
    }
    changes
}

/// Correct a sheet's fact (`discipline`, `level`, `type`) in the job's sheet list and index, and
/// on its imported rectangle.
pub(super) fn set_sheet_fact(job: &mut GuidedJob, number: &str, key: &str, value: &str) {
    if number.is_empty() {
        return;
    }
    let same = |sh: &Value| sh.get("number").and_then(Value::as_str).is_some_and(|n| n.split('/').next().unwrap_or(n).eq_ignore_ascii_case(number));
    for list in [job.sheets.as_mut(), job.index.as_mut()].into_iter().flatten() {
        if let Some(a) = list.get_mut("sheets").and_then(Value::as_array_mut) {
            for sh in a.iter_mut().filter(|sh| same(sh)) {
                sh[key] = json!(value);
                if key == key::LEVEL {
                    sh["level_source"] = json!("answer");
                }
            }
        }
    }
    for r in job.sheet_regions.iter_mut().filter(|r| r.number.eq_ignore_ascii_case(number)) {
        match key {
            "discipline" => r.discipline = value.to_string(),
            // A view of a several-view sheet keeps the level its own title names.
            key::LEVEL if r.view.is_none() => {
                r.level = value.to_string();
                r.levels.clear();
                // The answer is the plan's level: it is built (unless it is a site plan; a
                // reference sheet answered onto a level is that level's plan).
                if r.not_built == "no level" || r.not_built == REFERENCE_SHEET {
                    r.not_built.clear();
                }
            }
            key::LEVEL => {}
            _ => r.kind = value.to_string(),
        }
    }
}

/// One answer set on its question: what it changes and the stage it re-runs.
pub(super) struct Applied {
    pub(super) qid: String,
    pub(super) stage: Option<StageName>,
    pub(super) rerun_from: Option<StageName>,
    pub(super) effect: String,
    pub(super) question: Question,
}

/// Where a question is: (stage index, list, index in it).
pub(super) fn find_question(job: &GuidedJob, qid: &str) -> Option<(usize, u8, usize)> {
    for (si, stage) in job.stages.iter().enumerate() {
        for (list, qs) in [(0u8, &stage.questions), (1, &stage.verify), (2, &stage.completeness)] {
            if let Some(qi) = qs.iter().position(|q| q.id == qid) {
                return Some((si, list, qi));
            }
        }
    }
    None
}

pub(super) fn question_at(job: &GuidedJob, (si, list, qi): (usize, u8, usize)) -> Option<&Question> {
    let stage = job.stages.get(si)?;
    match list {
        0 => stage.questions.get(qi),
        1 => stage.verify.get(qi),
        _ => stage.completeness.get(qi),
    }
}

/// Whether `q` is the sheet-index checkpoint (Q6517).
pub(super) fn is_sheet_index_question(q: &Question) -> bool {
    q.stage == StageName::Classify && q.question == super::sheetcheck::SHEET_INDEX_QUESTION
}

pub(super) fn question_mut(job: &mut GuidedJob, (si, list, qi): (usize, u8, usize)) -> Option<&mut Question> {
    let stage = job.stages.get_mut(si)?;
    match list {
        0 => stage.questions.get_mut(qi),
        1 => stage.verify.get_mut(qi),
        _ => stage.completeness.get_mut(qi),
    }
}

/// Why `qid` can't be answered: never asked, or asked and gone (an earlier answer ran its stage
/// again and it wasn't asked again, or it was merged into another).
pub(super) fn unknown_question(job: &GuidedJob, qid: &str) -> String {
    let seen = job.audit.iter().any(|a| a.question_id.as_deref() == Some(qid)) || job.worklist.iter().any(|w| w.id == qid);
    let shown: String = qid.chars().take(60).collect();
    if seen {
        format!(
            "question '{shown}' is no longer open — an earlier answer ran its stage again and it was not asked again (or was merged into another); job.next gives the open ones"
        )
    } else {
        format!("question '{shown}' not found — ids look like Q-rooms-12; job.next gives the open ones")
    }
}

/// Set one answer on its question, learn from it and work out its effect. The stage is not run
/// again here: the caller runs it once for every answer.
pub(super) fn apply_answer(job: &mut GuidedJob, qid: &str, answer: Value, by: &str) -> std::result::Result<Applied, String> {
    if answer.is_null() {
        return Err(format!("question '{}': `answer` is required", qid.chars().take(60).collect::<String>()));
    }
    let loc = find_question(job, qid).ok_or_else(|| unknown_question(job, qid))?;
    // The sheet index's corrections are checked against the index before they are taken.
    if answer.is_object() && question_at(job, loc).is_some_and(is_sheet_index_question) {
        super::sheetcheck::parse_corrections(job, &answer).map_err(|e| format!("question {}: {e}", qid.chars().take(60).collect::<String>()))?;
    }
    if let Some(q) = question_at(job, loc).filter(|q| super::docsource::is_pull_question(q)) {
        super::docsource::check_answer(job, q, &answer)?;
    }
    let question = {
        let Some(q) = question_at(job, loc) else { return Err(unknown_question(job, qid)) };
        check_answer(q, &answer)?;
        let mut q = q.clone();
        q.answer = Some(answer.clone());
        q.answered_by = Some(by.to_string());
        q.answered_at = Some(now_iso());
        q
    };
    // What it changes first: an answer the question can't take is refused before anything is
    // recorded, and the question stays open (Q6383).
    let (rerun_from, effect) = answer_effect(job, &question)
        .map_err(|why| format!("question {}: {why}; the question stays open", qid.chars().take(60).collect::<String>()))?;
    if let Some(q) = question_mut(job, loc) {
        q.answer = question.answer.clone();
        q.answered_by = question.answered_by.clone();
        q.answered_at = question.answered_at.clone();
    }
    let stage = job.stages.get(loc.0).map(|s| s.name);
    learn_from_answer(job, &question);
    job.audit("answer", "agent", Some(qid), stage, Some(json!({"answer": answer, "effect": effect})));
    // MUST 5 REFRAME: Sync worklist — mark this item resolved.
    if let Some(wi) = job.worklist.iter_mut().find(|w| w.id == *qid) {
        wi.status = "resolved".into();
        wi.resolution = Some(answer);
    }
    Ok(Applied { qid: qid.to_string(), stage, rerun_from, effect, question })
}

/// Whether an answer fits its question: what its `answer_schema` asks for (text, an object with
/// its fields), never empty; the levels question a list of levels.
pub(super) fn check_answer(q: &Question, answer: &Value) -> std::result::Result<(), String> {
    let id = q.id.as_str();
    let empty = match answer {
        Value::String(t) => t.trim().is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Null => true,
        _ => false,
    };
    if empty {
        return Err(format!("question {id}: the answer is empty"));
    }
    // One of its choices, or its default, always fits.
    if answer.as_str().is_some_and(|t| q.default.as_deref() == Some(t.trim()) || q.choices.iter().any(|c| c == t.trim())) {
        return Ok(());
    }
    let want = q.answer_schema.as_ref().and_then(|s| s.get("type")).and_then(Value::as_str);
    match want {
        Some("string") if !answer.is_string() => return Err(format!("question {id}: the answer must be text ({answer} given)")),
        // An object with its fields, or text naming it.
        Some("object") if !answer.is_string() => {
            let Some(o) = answer.as_object() else { return Err(format!("question {id}: the answer must be an object or text ({answer} given)")) };
            let props = q.answer_schema.as_ref().and_then(|s| s.get("properties")).and_then(Value::as_object);
            if let Some(props) = props {
                if !o.keys().any(|k| props.contains_key(k)) {
                    let names: Vec<&String> = props.keys().collect();
                    return Err(format!("question {id}: the answer names none of {names:?}"));
                }
                for (k, v) in o {
                    if props.get(k).and_then(|p| p.get("type")).and_then(Value::as_str) == Some("string") && !v.is_string() {
                        return Err(format!("question {id}: `{k}` must be text"));
                    }
                }
            }
        }
        _ => {}
    }
    if q.stage == StageName::Classify
        && q.question.starts_with(NO_SPEC_QUESTION)
        && let Some(path) = answer.as_str().map(str::trim).filter(|t| !t.eq_ignore_ascii_case("none"))
    {
        let p = std::path::Path::new(path);
        let doc = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf") || x.eq_ignore_ascii_case("txt"));
        if !(p.is_dir() || (p.is_file() && doc)) {
            return Err(format!(
                "question {id}: no folder or PDF/text file at {path}: give the project manual (a PDF, or the folder of its section PDFs), or \"none\""
            ));
        }
    }
    if q.stage == StageName::Levels && q.question.starts_with("No levels detected") && answer.as_str().and_then(parse_level_list).is_none() {
        return Err(format!("question {id}: name the levels bottom up, like \"1, 2, 3, R\""));
    }
    Ok(())
}

/// Run `from` and the stages after it that already ran again (the answers changed what they
/// read). Returns the stages reset, with their result digests from before.
pub(super) fn rerun_from_stage(
    s: &mut Session,
    job: &mut GuidedJob,
    from: StageName,
    reason: &Value,
    qid: Option<&str>,
) -> Result<Vec<(StageName, BTreeMap<String, Value>)>> {
    lift_no_plan_decline(s, job);
    // A sheet correction after the sheets were imported: they are imported again, on a fresh
    // drawing, and every stage from the levels on reads them again (Q6517).
    if job.reimport {
        job.reimport = false;
        restart_import(s, job)?;
    }
    let reset = reset_from(job, from);
    // The built model is in the drawing: stages before the build would read it as more
    // plan. It goes, and the build runs again after them. The stages start from the
    // building spec they had (later stages store their own, and the readers use it).
    if from < StageName::BimBuild && reset.iter().any(|(n, _)| *n == StageName::BimBuild) {
        s.execute("model.build", &json!({"clear": true}))?;
    }
    if let Some(spec) = reset.first().and_then(|(n, _)| job.spec_at_start.get(n)).cloned() {
        s.doc_mut()?.building_spec = spec.into();
    }
    if !reset.is_empty() {
        let names: Vec<&str> = reset.iter().map(|(n, _)| n.label()).collect();
        job.audit("stage_rerun", "pipeline", qid, Some(from), Some(json!({"reason": reason, "stages": names})));
    }
    Ok(reset)
}

/// A job that declined at classify for want of a plan view (Q6329) goes on once the sheet
/// index's corrections make one of its sheets a plan: the decline goes, classify is done, and the
/// specification is looked for now (it wasn't then). Another blocking finding keeps it declined.
pub(super) fn lift_no_plan_decline(s: &mut Session, job: &mut GuidedJob) {
    let no_plan = |f: &JobFinding| f.stage == StageName::Classify && f.description.starts_with(NO_PLAN_VIEWS);
    let declined = job.stage(StageName::Classify).is_some_and(|st| st.status == StageStatus::Error)
        && job.findings.iter().any(|f| f.blocking && no_plan(f))
        && !job.findings.iter().any(|f| f.blocking && f.stage == StageName::Classify && !no_plan(f));
    if !declined {
        return;
    }
    super::sheetcheck::apply(job);
    if no_plan_views(job).is_some() {
        return;
    }
    let gone: BTreeSet<String> = job.findings.iter().filter(|f| no_plan(f)).map(|f| f.id.clone()).collect();
    job.findings.retain(|f| !gone.contains(&f.id));
    job.worklist.retain(|w| !gone.contains(&w.id));
    if let Some(st) = job.stage_mut(StageName::Classify) {
        st.status = StageStatus::Done;
        st.error = None;
    }
    look_for_specs(s, job, false);
    mark_spec_sheets(s, job, &mut json!({}));
    super::sheetcheck::apply(job);
    job.audit("no_plan_decline_lifted", "pipeline", None, Some(StageName::Classify), None);
}

/// The drawing as it was before the sheets were imported (its settings, building spec and job
/// state kept), and the job's imported state cleared: the next stage that needs the sheets
/// imports them again with the index as it is now.
pub(super) fn restart_import(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    let old = s.doc()?;
    let fresh =
        cadaddy_doc::Drawing { header: old.header.clone(), agent: old.agent.clone(), building_spec: old.building_spec.clone(), ..Default::default() };
    *s.doc_mut()? = fresh;
    job.sheets_loaded = false;
    job.sheet_regions.clear();
    job.sheet_spans.clear();
    job.sheet_scales.clear();
    job.unread_sheets.clear();
    job.links = None;
    job.devices.clear();
    job.enlarged_left_out.clear();
    job.mep = None;
    job.circuits.clear();
    job.mark_fates.clear();
    job.audit(
        "sheets_reimport",
        "pipeline",
        None,
        Some(StageName::Levels),
        Some(json!({"why": "a sheet-index correction came after the sheets were imported"})),
    );
    Ok(())
}

/// What changed in the stages that ran again.
pub(super) fn rerun_changes(job: &GuidedJob, reset: &[(StageName, BTreeMap<String, Value>)]) -> Vec<Value> {
    let mut changed = Vec::new();
    for (name, before) in reset {
        if let Some(after) = job.stage(*name).and_then(|st| st.result.as_ref()).map(digest) {
            changed.extend(digest_changes(*name, before, &after));
        }
    }
    changed
}

/// Learn project rules from a question's answer.
pub fn learn_from_answer(job: &mut GuidedJob, q: &Question) {
    let answer = match &q.answer {
        Some(v) => v,
        None => return,
    };

    // A drawing on the plans nothing explained (Q6484): the set's symbol table takes it.
    if q.stage == StageName::BimBuild && q.question.starts_with(SYMBOL_QUESTION) {
        learn_symbol_answer(job, q);
    }

    // Learn symbol → device mappings from completeness answers.
    if q.kind == QuestionKind::Completeness
        && q.question.contains("Unknown symbol")
        && let Some(device_type) = answer.get(key::DEVICE_TYPE).and_then(Value::as_str)
        && let Some(ev) = &q.evidence
        && let Some(desc) = ev.values.as_ref().and_then(|v| v.get("description")).and_then(Value::as_str)
    {
        job.learn_rule(&format!("symbol:{desc}"), &format!("device:{device_type}"), &q.id, q.stage);
    }

    // Equipment data an agent read off a scanned submittal.
    if q.stage == StageName::BimBuild
        && q.question.starts_with(EQUIP_QUESTION)
        && answer.is_object()
        && let Some(tag) = q.evidence.as_ref().and_then(|e| e.values.as_ref()).and_then(|v| v.get("equipment")).and_then(Value::as_str)
    {
        job.learn_rule(&format!("equip:{}", tag.to_ascii_uppercase()), &answer.to_string(), &q.id, q.stage);
    }

    // Tables an agent read off a sheet lettered in strokes (Q6516).
    if q.stage == StageName::BimBuild
        && let Some((key, value)) = super::strokesheets::learned(q, answer)
    {
        job.learn_rule(&key, &value, &q.id, q.stage);
    }

    // How a floor with no water plan is fed (Q6738).
    if let Some((key, value)) = water_feed_learned(q, answer) {
        job.learn_rule(&key, &value, &q.id, q.stage);
    }

    // Gear sizes an agent read off a drawing.
    if q.stage == StageName::BimBuild
        && q.question.starts_with(GEAR_QUESTION)
        && answer.get("height_in").is_some()
        && let Some(tag) = q.evidence.as_ref().and_then(|e| e.values.as_ref()).and_then(|v| v.get(key::PANEL)).and_then(Value::as_str)
    {
        job.learn_rule(&format!("gear:{}", tag.to_ascii_uppercase()), &answer.to_string(), &q.id, q.stage);
    }

    // Learn scale overrides.
    if q.stage == StageName::Levels
        && q.question.contains("scale reads")
        && let Some(ans) = answer.as_str()
        && let Some(ev) = &q.evidence
        && let Some(sheet) = &ev.sheet
    {
        job.learn_rule(&format!("scale:{sheet}"), ans, &q.id, q.stage);
    }

    // Learn room name overrides.
    if q.stage == StageName::Rooms
        && q.question.contains("looks like equipment")
        && let Some(ans) = answer.as_str()
        && let Some(ev) = &q.evidence
        && let Some(room_name) = ev.values.as_ref().and_then(|v| v.get("room_name")).and_then(Value::as_str)
    {
        job.learn_rule(&format!("label:{room_name}"), &format!("room_override:{ans}"), &q.id, q.stage);
    }
}

/// Check if any rejected verify samples mean the stage needs to re-run.
pub fn check_rejected_samples(stage: &StageState) -> bool {
    for q in &stage.verify {
        if let Some(ans) = &q.answer {
            let text = ans.as_str().unwrap_or("");
            if text.contains("Wrong") || text.contains("Not a") {
                return true;
            }
        }
    }
    false
}
