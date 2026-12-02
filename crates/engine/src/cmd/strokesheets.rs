//! Sheets lettered in strokes (Q6516): plotted vector text with no searchable text under it, read
//! back by the PDF import's stroke OCR (table cells entry by entry). The job reports how each
//! sheet's lettering read (classify: the share of it drawn as strokes, the words read, how sure),
//! and a sheet that carries tables and reads unsure, or whose tables no reader could read, is
//! asked for them with its picture: a blocking question, answered with the tables' rows as JSON
//! (the readers' own shape), stored with the source [`ANSWER_SOURCE`]. A table read with unsure
//! entries (the import marks them: [`cadaddy_io::pdf_read::OCR_UNSURE_STYLE`]) is asked once,
//! with its picture, never cell by cell.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::{Bounds2, Vec2};
use cadaddy_mepfix::fixture_schedule::{FixtureSchedule, ScheduledFixture};
use cadaddy_mepfix::key;
use cadaddy_mepfix::printset::Lettering;
use cadaddy_walk3d::{FixtureType, PanelSchedule};
use serde_json::{Value, json};

use super::guided::{GuidedJob, Question, QuestionEvidence, QuestionKind, StageName, progress_line};

/// What a question about a sheet's tables begins with (the sheet and its title follow): its answer
/// is learned as the sheet's tables.
pub(crate) const TABLE_QUESTION: &str = "Tables to read: ";
/// The source the tables an answer gives are stored with.
pub(crate) const ANSWER_SOURCE: &str = "answer, from the sheet image";
/// The learned rule an answer's tables are kept under: `tables:<SHEET>`.
const RULE: &str = "tables:";

/// Questions about tables asked in one build, at most.
const MAX_TABLE_QUESTIONS: usize = 24;
/// Unsure readings listed in one question, at most.
const MAX_UNSURE_LISTED: usize = 40;
/// Tables an answer gives that are taken, at most (hostile answers): panels, fixture types,
/// circuits of one panel.
const MAX_ANSWER_PANELS: usize = 200;
const MAX_ANSWER_FIXTURES: usize = 500;
const MAX_ANSWER_CIRCUITS: usize = 2_000;
/// Connection sizes one answered plumbing fixture gives, at most.
const MAX_CONNECTIONS: usize = 8;
/// A table title is no longer than this (a note naming a schedule is).
const MAX_TITLE_CHARS: usize = 60;
/// An unsure reading belongs to the table whose title is above it within this many of the
/// title's heights across.
const TABLE_REACH_H: f64 = 80.0;
/// The picture of a sheet or a table, pixels on its long side.
const CROP_PX: u32 = 1600;

/// How a classified sheet's lettering read, when its page was read.
pub(crate) fn lettering_of(sheet: &Value) -> Option<Lettering> {
    serde_json::from_value(sheet.get("lettering")?.clone()).ok()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Whether a classified sheet is titled or typed for tables: a schedule or legend sheet, or one
/// its title says holds schedules.
pub(crate) fn titled_tables(sheet: &Value) -> bool {
    matches!(text(sheet, "type"), "schedule" | "legend") || text(sheet, "title").to_ascii_uppercase().contains("SCHEDULE")
}

/// Whether a classified sheet carries tables: [`titled_tables`], or one whose page holds ruled
/// tables with words in them (a plan with its fixture schedule beside it, a title the OCR
/// misread).
fn carries_tables(sheet: &Value, lettering: &Lettering) -> bool {
    titled_tables(sheet) || lettering.cells >= MIN_TABLE_CELLS
}

/// Whether a sheet's tables are the electrical ones the job reads (panel schedules, the
/// luminaire schedule): an electrical sheet (or a combined trade's) titled for tables. One of
/// those that yields none is asked for them however sure its lettering read.
fn electrical_tables(sheet: &Value) -> bool {
    super::panelsched::trade_has(text(sheet, "discipline"), "E") && titled_tables(sheet)
}

/// Ruled cells read on a page that make it a page with tables (a schedule's rows, not a title
/// block's few boxes).
const MIN_TABLE_CELLS: usize = 24;

/// The classify stage's report of the sheets lettered in strokes (`classified["lettering"]`): each
/// sheet's share of strokes, the words read off them and how sure, and a finding naming the ones
/// read unsure.
pub(crate) fn lettering_report(job: &mut GuidedJob, classified: &mut Value) {
    let sheets = classified.get("sheets").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut rows: Vec<Value> = Vec::new();
    let mut unsure: Vec<String> = Vec::new();
    let mut in_strokes = 0usize;
    for sh in &sheets {
        let Some(l) = lettering_of(sh) else { continue };
        if l.stroke_share <= 0.0 {
            continue;
        }
        let number = text(sh, "number");
        in_strokes += usize::from(l.in_strokes());
        if l.unsure() {
            unsure.push(format!("{number} ({:.0}% sure)", l.confidence * 100.0));
        }
        rows.push(json!({
            "sheet": number, "title": text(sh, "title"), "type": text(sh, "type"),
            "stroke_share": l.stroke_share, "ocr_share": l.ocr_share, "words": l.words, key::CONFIDENCE: l.confidence,
            "cells": l.cells, "cells_unsure": l.cells_unsure, "in_strokes": l.in_strokes(), "unsure": l.unsure(),
        }));
    }
    if let Some(o) = classified.as_object_mut() {
        o.insert("lettering".into(), json!({"sheets": rows, "in_strokes": in_strokes, "unsure": unsure.len()}));
    }
    if in_strokes > 0 {
        progress_line(&format!(
            "  lettering: {in_strokes} sheet(s) lettered in strokes with no text under them, read by the stroke OCR; {} read unsure{}",
            unsure.len(),
            if unsure.is_empty() { String::new() } else { format!(": {}", unsure.iter().take(12).cloned().collect::<Vec<_>>().join(", ")) }
        ));
    }
    if !unsure.is_empty() {
        job.add_finding(
            StageName::Classify,
            &format!("{} sheet(s) lettered in strokes read unsure: {}", unsure.len(), unsure.iter().take(12).cloned().collect::<Vec<_>>().join(", ")),
            "Their lettering is plotted as lines with no text under it; the stroke OCR read it with low confidence, so titles, tags and table entries there may be misread",
            3,
            vec!["The build asks for the tables these sheets carry, with their pictures (bim_build)".into()],
            None,
            false,
        );
    }
}

/// The tables answers gave, by sheet (`tables:<SHEET>` rules): panel schedules and fixture types
/// in the readers' own shape, each stored with the answer as its source.
pub(crate) fn answered_tables(job: &GuidedJob) -> (Vec<PanelSchedule>, Vec<FixtureType>) {
    let (mut panels, mut fixtures) = (Vec::new(), Vec::new());
    for r in job.rules.iter().filter(|r| r.key.starts_with(RULE)) {
        let sheet = r.key.get(RULE.len()..).unwrap_or("").to_string();
        let Ok(v) = serde_json::from_str::<Value>(&r.value) else { continue };
        let (p, f) = tables_of(&v, &sheet);
        panels.extend(p);
        fixtures.extend(f);
    }
    (panels, fixtures)
}

/// An answer's tables: `{panels?: [...], fixtures?: [...]}`, or a list of panels.
fn tables_of(v: &Value, sheet: &str) -> (Vec<PanelSchedule>, Vec<FixtureType>) {
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let panels_v = if v.is_array() { v.as_array().cloned().unwrap_or_default() } else { list("panels") };
    let panels = panels_v
        .into_iter()
        .take(MAX_ANSWER_PANELS)
        .filter_map(|p| serde_json::from_value::<PanelSchedule>(p).ok())
        .filter(|p| !p.panel.trim().is_empty())
        .map(|mut p| {
            p.panel = p.panel.trim().to_string();
            p.circuits.truncate(MAX_ANSWER_CIRCUITS);
            p.source = sheet.to_string();
            p.header.insert("source".into(), ANSWER_SOURCE.into());
            p
        })
        .collect();
    let fixtures = list("fixtures")
        .into_iter()
        .take(MAX_ANSWER_FIXTURES)
        .filter_map(|f| serde_json::from_value::<FixtureType>(f).ok())
        .filter(|f| !f.tag.trim().is_empty())
        .map(|mut f| {
            f.tag = f.tag.trim().to_ascii_uppercase();
            f.source = format!("{sheet} ({ANSWER_SOURCE})");
            f
        })
        .collect();
    (panels, fixtures)
}

/// An answer's plumbing fixture schedule rows (`{plumbing_fixtures: [{tag, fixture, description,
/// manufacturer, model, remarks, connections: {cw, hw, waste, vent}}]}`), in the reader's own
/// shape; a row with no tag is none.
fn plumbing_of(v: &Value) -> Vec<ScheduledFixture> {
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    v.get("plumbing_fixtures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ANSWER_FIXTURES)
        .filter_map(|r| {
            let tag = text(r, "tag").to_ascii_uppercase();
            if tag.is_empty() {
                return None;
            }
            let description = text(r, "description");
            let fixture = Some(text(r, "fixture")).filter(|f| !f.is_empty()).unwrap_or_else(|| description.clone());
            let connections = r
                .get("connections")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .take(MAX_CONNECTIONS)
                .filter_map(|(k, size)| Some((k.trim().to_ascii_lowercase(), size.as_str()?.trim().to_string())))
                .filter(|(k, size)| !k.is_empty() && !size.is_empty())
                .collect();
            Some(ScheduledFixture {
                tag,
                fixture,
                manufacturer: text(r, "manufacturer"),
                model: text(r, "model"),
                description,
                remarks: text(r, "remarks"),
                connections,
                ..ScheduledFixture::default()
            })
        })
        .collect()
}

/// The plumbing fixture schedule an answer gave (`tables:<SHEET>` rules with `plumbing_fixtures`),
/// with its sheet: the first sheet's that gives one.
pub(crate) fn answered_plumbing(job: &GuidedJob) -> Option<(FixtureSchedule, String)> {
    job.rules.iter().filter(|r| r.key.starts_with(RULE)).find_map(|r| {
        let v = serde_json::from_str::<Value>(&r.value).ok()?;
        let rows = plumbing_of(&v);
        (!rows.is_empty()).then(|| {
            let sheet = r.key.get(RULE.len()..).unwrap_or("").to_string();
            (FixtureSchedule { rows, extent: [0.0; 4], headers: vec![format!("source: {ANSWER_SOURCE}")] }, sheet)
        })
    })
}

/// Whether a table question's answer gives tables; what it does.
pub(crate) fn answer_effect(q: &Question, answer: &Value) -> Option<String> {
    if !q.question.starts_with(TABLE_QUESTION) {
        return None;
    }
    let sheet = q.evidence.as_ref().and_then(|e| e.sheet.clone()).unwrap_or_default();
    let (p, f) = tables_of(answer, &sheet);
    let plumbing = plumbing_of(answer).len();
    Some(if p.is_empty() && f.is_empty() && plumbing == 0 {
        "recorded; no table in the answer: give {\"panels\": [{\"panel\", \"circuits\": [{\"number\", \"description\", \"breaker\", \"poles\"}]}]}, {\"fixtures\": [{\"tag\", \"description\", …}]} or {\"plumbing_fixtures\": [{\"tag\", \"fixture\", …}]}".into()
    } else {
        format!(
            "the build takes {} panel schedule(s), {} fixture type(s) and {plumbing} plumbing fixture(s) from the answer for {sheet} ({ANSWER_SOURCE})",
            p.len(),
            f.len()
        )
    })
}

/// The rule a table question's answer is learned as: (key, value), when it gives tables.
pub(crate) fn learned(q: &Question, answer: &Value) -> Option<(String, String)> {
    if !q.question.starts_with(TABLE_QUESTION) {
        return None;
    }
    let sheet = q.evidence.as_ref().and_then(|e| e.sheet.clone())?;
    let (p, f) = tables_of(answer, &sheet);
    (!p.is_empty() || !f.is_empty() || !plumbing_of(answer).is_empty()).then(|| (format!("{RULE}{}", sheet.to_ascii_uppercase()), answer.to_string()))
}

/// Ask for a table no reader could read because its sheet prints it as a picture (`share`: the
/// image's share of the sheet; `what`: the table, `plumbing fixture schedule`), at the agent
/// checkpoint: the question names the sheet's file and page to read it off, and its answer (the
/// table's rows) is learned as the sheet's tables. Asked once per sheet; the build goes on
/// without it until answered.
pub(crate) fn ask_picture_table(job: &mut GuidedJob, number: &str, what: &str, share: f64) {
    if job.rules.iter().any(|r| r.key.eq_ignore_ascii_case(&format!("{RULE}{number}"))) {
        return;
    }
    let sheets: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let sh = sheets.iter().find(|c| c.get("number").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case(number)));
    let (title, file, page) =
        sh.map(|c| (text(c, "title").to_string(), text(c, "file").to_string(), c.get("page").and_then(Value::as_u64))).unwrap_or_default();
    let at = match page {
        Some(p) if !file.is_empty() => format!("{file} p.{p}"),
        _ => "the sheet's page".to_string(),
    };
    ask(
        job,
        format!(
            "{TABLE_QUESTION}{number} {title}: its {what} is a picture (an image {:.0}% of the sheet, no text to read). Read the table off {at} and answer its rows: {{\"plumbing_fixtures\": [{{\"tag\", \"fixture\", \"description\", \"manufacturer\", \"model\", \"connections\": {{\"cw\", \"hw\", \"waste\", \"vent\"}}}}]}}",
            share * 100.0
        ),
        "A schedule printed as an image has no text for the readers; the fixtures its tags name are asked, not left out or guessed",
        number,
        None,
        json!({"sheet": number, "title": title, "table": what, "image_share": (share * 1000.0).round() / 1000.0, "file": file, "page": page}),
        false,
    );
}

/// `read` with the panels answers gave: an answered panel replaces the one read under its tag.
pub(crate) fn with_answered_panels(mut read: Vec<PanelSchedule>, answered: Vec<PanelSchedule>) -> Vec<PanelSchedule> {
    for p in answered {
        read.retain(|r| !r.panel.eq_ignore_ascii_case(&p.panel));
        read.push(p);
    }
    read
}

/// `read` with the fixture types answers gave: an answered type replaces the one read under its tag.
pub(crate) fn with_answered_fixtures(mut read: Vec<FixtureType>, answered: Vec<FixtureType>) -> Vec<FixtureType> {
    for f in answered {
        read.retain(|r| !r.tag.eq_ignore_ascii_case(&f.tag));
        read.push(f);
    }
    read
}

/// A text of a sheet's drawing: its value, where, how tall, and whether the OCR read it unsure.
struct SheetText {
    value: String,
    at: Vec2,
    height: f64,
    unsure: bool,
}

fn sheet_texts(d: &Drawing) -> Vec<SheetText> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) if t.rotation.sin().abs() < 0.05 && t.insert.xy().is_finite() && t.height.is_finite() => Some(SheetText {
                value: t.value.trim().to_string(),
                at: t.insert.xy(),
                height: t.height,
                // (a reading off a picture, Q6895, as one of lettering drawn in strokes)
                unsure: t.style.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_UNSURE_STYLE)
                    || t.style.eq_ignore_ascii_case(cadaddy_io::pdf_pictures::PICTURE_UNSURE_STYLE),
            }),
            _ => None,
        })
        .take(super::gridtable::MAX_SEGMENTS)
        .collect()
}

/// A sheet's tables with unsure entries: each table's title (empty: no title above them), the
/// window round it and them, and the unsure readings.
fn unsure_tables(texts: &[SheetText]) -> Vec<(String, Bounds2, Vec<String>)> {
    let titles: Vec<&SheetText> = texts
        .iter()
        .filter(|t| !t.unsure && t.value.chars().count() <= MAX_TITLE_CHARS && t.value.to_ascii_uppercase().contains("SCHEDULE"))
        .collect();
    let mut out: Vec<(String, Bounds2, Vec<String>)> = Vec::new();
    for u in texts.iter().filter(|t| t.unsure) {
        let title = titles
            .iter()
            .filter(|t| t.at.y > u.at.y && (t.at.x - u.at.x).abs() <= TABLE_REACH_H * t.height.max(1e-9))
            .min_by(|a, b| (a.at.y - u.at.y).total_cmp(&(b.at.y - u.at.y)));
        let name = title.map_or(String::new(), |t| t.value.clone());
        let here = Bounds2::new(u.at, u.at).expand(4.0 * u.height);
        match out.iter_mut().find(|(n, _, _)| *n == name) {
            Some((_, b, vals)) => {
                *b = b.union(&here);
                if vals.len() < MAX_UNSURE_LISTED {
                    vals.push(u.value.clone());
                }
            }
            None => {
                let b = title.map_or(here, |t| here.union(&Bounds2::new(t.at, t.at).expand(2.0 * t.height)));
                out.push((name, b, vec![u.value.clone()]));
            }
        }
    }
    out
}

/// The margin round a picture's window, a share of its size ([`cadaddy_render::raster::View::fit`]
/// takes a share: a margin in drawing units shrank a sheet's picture to a third, Q6703).
const FRAME_MARGIN: f64 = 0.02;

/// The view a picture of `window` is drawn in: [`CROP_PX`] on its long side, the window filling
/// it less [`FRAME_MARGIN`].
fn picture_view(window: &Bounds2) -> cadaddy_render::raster::View {
    let (w, h) = (window.width(), window.height());
    let (px_w, px_h) = if w >= h {
        (CROP_PX, ((f64::from(CROP_PX) * h / w.max(1e-9)).round() as u32).clamp(200, CROP_PX))
    } else {
        (((f64::from(CROP_PX) * w / h.max(1e-9)).round() as u32).clamp(200, CROP_PX), CROP_PX)
    };
    cadaddy_render::raster::View::fit(window, px_w, px_h, FRAME_MARGIN)
}

/// A PNG of `d` in `window` (the whole drawing when `None`), written into `dir` as `name`; its
/// path. `None` when nothing renders or it can't be written.
fn picture(d: &Drawing, window: Option<Bounds2>, dir: &std::path::Path, name: &str) -> Option<String> {
    let window = match window {
        Some(w) => w,
        None => {
            let mut b: Option<Bounds2> = None;
            for e in d.model.iter().take(2_000_000) {
                let eb = cadaddy_doc::entity_bounds(d, e, 0);
                if !eb.is_empty() && eb.min.is_finite() && eb.max.is_finite() {
                    b = Some(b.map_or(eb, |x| x.union(&eb)));
                }
            }
            b?
        }
    };
    let near: Vec<&cadaddy_doc::Entity> =
        d.model.iter().filter(|e| cadaddy_doc::entity_bounds(d, e, 0).intersects(&window)).map(|e| e.as_ref()).take(400_000).collect();
    let list = cadaddy_render::build_entities(d, near, &cadaddy_render::Options::default());
    let ro = cadaddy_render::raster::RasterOptions { background: cadaddy_color::Rgb(255, 255, 255), hairline: 1.0, px_per_mm: 0.0, antialias: true };
    let view = picture_view(&window);
    let png = cadaddy_render::raster::render(&list, &view, &ro)?.encode_png().ok()?;
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(48).collect();
    let path = dir.join(format!("{safe}.png"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::create_dir_all(dir).ok()?;
        crate::writefile::write(&path, png).ok()?;
        Some(path.to_string_lossy().into_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (png, path);
        None
    }
}

/// What the answer to a table question looks like.
fn answer_schema() -> Value {
    json!({"type": "object", "properties": {
        "panels": {"type": "array", "items": {"type": "object", "properties": {
            key::PANEL: {"type": "string"}, "header": {"type": "object"},
            "circuits": {"type": "array", "items": {"type": "object", "properties": {
                "number": {"type": "string"}, "description": {"type": "string"}, "breaker": {"type": "string"}, "poles": {"type": "number"},
                "wire": {"type": "string"}, "load_va": {"type": "number"}}}}}}},
        "fixtures": {"type": "array", "items": {"type": "object", "properties": {
            "tag": {"type": "string"}, "description": {"type": "string"}, "manufacturer": {"type": "string"}, "model": {"type": "string"},
            "lamp": {"type": "string"}, "voltage": {"type": "string"}, "installation": {"type": "string"}}}},
        "plumbing_fixtures": {"type": "array", "items": {"type": "object", "properties": {
            "tag": {"type": "string"}, "fixture": {"type": "string"}, "description": {"type": "string"}, "manufacturer": {"type": "string"},
            "model": {"type": "string"}, "remarks": {"type": "string"}, "connections": {"type": "object"}}}}}})
}

/// The answer that leaves a table question's sheet as read.
const LEAVE: &str = "Leave as read";

fn ask(job: &mut GuidedJob, question: String, why: &str, sheet: &str, crop: Option<String>, values: Value, blocking: bool) {
    if job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question == question) {
        return;
    }
    let qid = job.next_qid(StageName::BimBuild);
    if blocking {
        job.always_ask.insert(qid.clone());
    }
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question,
        why: why.into(),
        choices: vec![LEAVE.into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: crop,
            sheet: Some(sheet.to_string()),
            at: None,
            values: Some(values),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some(LEAVE.into()),
        answer_schema: Some(answer_schema()),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Doubt,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}

/// Ask for the tables of the sheets lettered in strokes that the readers could not read, or read
/// unsure (`pages`: the sheets read for tables, by number; `panels` and `fixtures`: what the
/// readers and earlier answers gave). A sheet that carries tables, reads unsure or yields none,
/// is one blocking question with its picture; on a sheet read sure, each table with unsure
/// entries is one question with its picture. The questions asked go in `result`.
pub(crate) fn table_questions(
    job: &mut GuidedJob,
    pages: &[(String, Drawing)],
    panels: &[PanelSchedule],
    fixtures: &[FixtureType],
    result: &mut Value,
) {
    let sheets: Vec<Value> = job.index.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let dir = super::jobtemp::dir(&job.id).join("sheet-tables");
    let mut asked: Vec<Value> = Vec::new();
    for sh in &sheets {
        if asked.len() >= MAX_TABLE_QUESTIONS {
            break;
        }
        let lettering = lettering_of(sh);
        let number = text(sh, "number").to_string();
        if job.rules.iter().any(|r| r.key.eq_ignore_ascii_case(&format!("{RULE}{number}"))) {
            continue;
        }
        let in_strokes = lettering.as_ref().is_some_and(Lettering::in_strokes);
        // (Q6703: a sheet lettered in text whose tables are not, glyph outlines or linework, is
        // looked at too: its panel schedules' titles read and none of their tables)
        if !in_strokes && !electrical_tables(sh) {
            continue;
        }
        let l = lettering.unwrap_or_default();
        let page = pages.iter().find(|(n, _)| n.eq_ignore_ascii_case(&number)).map(|(_, d)| d);
        let texts = page.map(sheet_texts).unwrap_or_default();
        let read_panels: Vec<&str> = panels.iter().filter(|p| p.source.eq_ignore_ascii_case(&number)).map(|p| p.panel.as_str()).collect();
        let read_types: Vec<&str> = fixtures
            .iter()
            .filter(|f| f.source.split_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case(&number)))
            .map(|f| f.tag.as_str())
            .collect();
        let none_read = read_panels.is_empty() && read_types.is_empty();
        let title = text(sh, "title");
        // The panel schedules its titles name with none of them read, and whether it has words
        // enough to hold a table at all.
        let mut titled: Vec<String> = texts
            .iter()
            .filter(|t| !t.unsure && t.value.to_ascii_uppercase().contains("SCHEDULE"))
            // (a view's number before its title: `1 PANEL L1 SCHEDULE`)
            .filter_map(|t| {
                let v = t.value.trim();
                let titled = v.split_once(' ').filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map_or(v, |(_, r)| r);
                super::panelsched::title_panel(titled).map(|(p, _)| p)
            })
            .take(MAX_UNSURE_LISTED)
            .collect();
        titled.dedup();
        let unread_titles = !titled.is_empty() && read_panels.is_empty();
        let no_table_text = texts.len() < MIN_TABLE_CELLS;
        if !in_strokes && !(page.is_some() && electrical_tables(sh) && (unread_titles || (none_read && no_table_text))) {
            continue;
        }
        let lettering = json!({"stroke_share": l.stroke_share, "ocr_share": l.ocr_share, "words": l.words, key::CONFIDENCE: l.confidence,
                               "cells": l.cells, "cells_unsure": l.cells_unsure});
        if (carries_tables(sh, &l) && l.unsure()) || (electrical_tables(sh) && none_read) || unread_titles {
            // Its picture from the page read again with its images (a table pasted as a picture
            // shows), else the page as read; and where it is in the set (Q6703).
            let with_images = super::guided::sheet_page_with_images(job, &number);
            let crop = with_images.as_ref().map(|(d, _)| d).or(page).and_then(|d| picture(d, None, &dir, &number));
            let at = with_images.as_ref().map(|(_, at)| format!(" (the sheet: {at})")).unwrap_or_default();
            let read = if none_read {
                "no table on it was read".to_string()
            } else {
                format!("read {} panel schedule(s) and {} fixture type(s) from it, unsure", read_panels.len(), read_types.len())
            };
            let how = if in_strokes {
                format!("its lettering is strokes ({:.0}% of it, {:.0}% sure; {read})", l.ocr_share * 100.0, l.confidence * 100.0)
            } else if unread_titles {
                format!(
                    "its tables have no text to read (drawn as glyph outlines, linework or pictures): it titles the panel schedule(s) {} and none of them read",
                    titled.join(", ")
                )
            } else {
                format!("its tables have no text to read (drawn as glyph outlines, linework or an image; {read})")
            };
            ask(
                job,
                format!(
                    "{TABLE_QUESTION}{number} {title} could not be read: {how}. Read its tables from this picture{at} and answer them as rows: {{\"panels\": [{{\"panel\", \"circuits\": [{{\"number\", \"description\", \"breaker\", \"poles\"}}]}}], \"fixtures\": [{{\"tag\", \"description\", \"manufacturer\", \"model\", \"lamp\", \"voltage\", \"installation\"}}]}}"
                ),
                "Panels, circuits and fixture types come from this sheet's tables; plotted lettering the stroke OCR can't read surely is asked, not built on a guess",
                &number,
                crop.clone(),
                json!({"sheet": number, "title": title, "lettering": lettering, "read": {"panels": read_panels, "fixture_types": read_types}, "titled_unread": if unread_titles { titled.clone() } else { Vec::new() },
                       "unsure": texts.iter().filter(|t| t.unsure).take(MAX_UNSURE_LISTED).map(|t| t.value.as_str()).collect::<Vec<_>>()}),
                true,
            );
            asked.push(json!({"sheet": number, "blocking": true, "crop": crop}));
            continue;
        }
        // A sheet read sure: each table with unsure entries, once.
        for (table, window, values) in unsure_tables(&texts) {
            if asked.len() >= MAX_TABLE_QUESTIONS {
                break;
            }
            let crop = page.and_then(|d| picture(d, Some(window), &dir, &format!("{number}-{}", asked.len() + 1)));
            let name = if table.is_empty() { "a table".to_string() } else { table.clone() };
            ask(
                job,
                format!(
                    "{TABLE_QUESTION}{number} {name}: {} entries read unsure ({}). Check them in this picture; answer the table's rows (as for a sheet's tables) to correct it",
                    values.len(),
                    values.iter().take(12).cloned().collect::<Vec<_>>().join(", ")
                ),
                "An entry of a table read off strokes with low confidence is asked once per table, not built on a guess",
                &number,
                crop.clone(),
                json!({"sheet": number, "table": table, "unsure": values, "lettering": lettering}),
                false,
            );
            asked.push(json!({"sheet": number, "table": table, "blocking": false, "crop": crop}));
        }
    }
    if !asked.is_empty() {
        progress_line(&format!("  tables asked for on sheets lettered in strokes: {}", asked.len()));
        result["stroke_tables_asked"] = json!(asked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6705: a plumbing fixture schedule printed as a picture, answered as rows: each row with a
    /// tag is a scheduled fixture (its name from its description when no fixture is given).
    #[test]
    fn an_answers_plumbing_rows_are_the_plumbing_schedules() {
        let v = json!({"plumbing_fixtures": [
            {"tag": " zz-1 ", "fixture": "WATER CLOSET", "model": "AB-1", "connections": {"CW": "1/2\"", "waste": " ", "vent": 2}},
            {"description": "no tag"},
            {"tag": "YY-2", "description": "FLOOR SINK"}]});
        let rows = plumbing_of(&v);
        let got: Vec<(&str, &str, &str)> = rows.iter().map(|r| (r.tag.as_str(), r.fixture.as_str(), r.model.as_str())).collect();
        assert_eq!(got, [("ZZ-1", "WATER CLOSET", "AB-1"), ("YY-2", "FLOOR SINK", "")]);
        assert_eq!(rows[0].connections.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), [("cw", "1/2\"")]);
        assert!(plumbing_of(&json!({"panels": []})).is_empty());
    }

    fn sheet_of(lines: &[(&str, f64, f64)]) -> Drawing {
        let mut d = Drawing::default();
        for (v, x, y) in lines {
            let t = cadaddy_doc::Text {
                insert: cadaddy_geom::Vec3::new(*x, *y, 0.0),
                align_pt: None,
                height: 0.15,
                value: (*v).into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            };
            let _ = d.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), EntityKind::Text(t));
        }
        d
    }

    fn asked(job: &GuidedJob) -> Vec<&Question> {
        job.stages.iter().flat_map(|st| &st.questions).filter(|q| q.question.starts_with(TABLE_QUESTION)).collect()
    }

    /// Q6703: a sheet lettered in text whose panel schedules' tables have no text to read (drawn as
    /// glyph outlines, linework or pictures): its titles read, none of its tables. It is asked for them with
    /// its picture at the agent checkpoint, never left a silent zero; a sheet whose schedules
    /// read, or another trade's, is not.
    #[test]
    fn a_text_sheet_whose_panel_tables_dont_read_is_asked_for_them() {
        let index =
            |discipline: &str, title: &str| json!({"sheets": [{"number": "EX-6", "title": title, "discipline": discipline, "type": "schedule"}]});
        let page = sheet_of(&[
            ("1 PANEL QB (EAST & WEST) SCHEDULE", 1.0, 2.0),
            ("2 PANEL QBL (WEST*) SCHEDULE", 12.0, 2.0),
            ("KEYED NOTES", 20.0, 10.0),
            ("ELECTRICAL SCHEDULES", 25.0, 3.0),
            ("EX-6", 25.0, 1.0),
        ]);
        let pages = vec![("EX-6".to_string(), page)];
        let mut job = GuidedJob::new("/nonexistent/prints", super::super::guided::JobGoal::Bim);
        job.index = Some(index("E", "ELECTRICAL SCHEDULES"));
        let mut result = json!({});
        table_questions(&mut job, &pages, &[], &[], &mut result);
        let qs = asked(&job);
        assert_eq!(qs.len(), 1, "{result}");
        let q = qs[0];
        assert!(q.question.contains("QB, QBL") && q.question.contains("no text to read"), "{}", q.question);
        assert!(job.always_ask.contains(&q.id), "blocking: the build doesn't go on as if there were none");
        let v = q.evidence.as_ref().and_then(|e| e.values.clone()).unwrap_or_default();
        assert_eq!(v["titled_unread"], json!(["QB", "QBL"]), "{v}");
        assert_eq!(result["stroke_tables_asked"][0]["sheet"], "EX-6", "{result}");
        // Its schedules read: nothing asked.
        let mut read = GuidedJob::new("/nonexistent/prints", super::super::guided::JobGoal::Bim);
        read.index = Some(index("E", "ELECTRICAL SCHEDULES"));
        let qb = PanelSchedule { panel: "QB".into(), source: "EX-6".into(), ..PanelSchedule::default() };
        table_questions(&mut read, &pages, &[qb], &[], &mut json!({}));
        assert!(asked(&read).is_empty());
        // Another trade's schedule sheet: not the panel schedules' (its own readers').
        let mut arch = GuidedJob::new("/nonexistent/prints", super::super::guided::JobGoal::Bim);
        arch.index = Some(index("A", "DOOR SCHEDULES"));
        table_questions(&mut arch, &pages, &[], &[], &mut json!({}));
        assert!(asked(&arch).is_empty());
        // A schedule sheet with no table text at all (every word outlines): asked too.
        let mut blank = GuidedJob::new("/nonexistent/prints", super::super::guided::JobGoal::Bim);
        blank.index = Some(index("E", "PANEL SCHEDULES"));
        table_questions(&mut blank, &[("EX-6".to_string(), sheet_of(&[("EX-6", 25.0, 1.0)]))], &[], &[], &mut json!({}));
        assert_eq!(asked(&blank).len(), 1);
    }

    /// Q6703: a sheet's picture fills its image whatever the sheet's units (the margin was taken
    /// in drawing units: a 36 in sheet came out a third of the picture, a big one at no scale).
    #[test]
    fn a_sheets_picture_fills_its_image() {
        for (w, h) in [(36.0, 24.0), (10.0, 4.0), (3000.0, 2000.0), (24.0, 36.0)] {
            let window = Bounds2::new(Vec2::new(5.0, 7.0), Vec2::new(5.0 + w, 7.0 + h));
            let v = picture_view(&window);
            let (dw, dh) = (w * v.scale, h * v.scale);
            assert!(dw <= f64::from(v.width) + 1e-6 && dh <= f64::from(v.height) + 1e-6, "{w}x{h}: {dw}x{dh} in {}x{}", v.width, v.height);
            assert!(dw.max(dh) >= 0.95 * f64::from(CROP_PX), "{w}x{h}: {dw}x{dh} in {}x{}", v.width, v.height);
        }
    }

    #[test]
    fn an_answers_tables_carry_the_answer_as_their_source() {
        let v = json!({"panels": [{"panel": " L1 ", "circuits": [{"number": "1", "description": "LIGHTING", "breaker": "20", "poles": 1}]}, {"panel": ""}],
                       "fixtures": [{"tag": "a", "description": "TROFFER"}, {"description": "no tag"}]});
        let (p, f) = tables_of(&v, "E-9");
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].panel.as_str(), p[0].source.as_str(), p[0].circuits.len()), ("L1", "E-9", 1));
        assert_eq!(p[0].header.get("source").map(String::as_str), Some(ANSWER_SOURCE));
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].tag.as_str(), f[0].source.as_str()), ("A", "E-9 (answer, from the sheet image)"));
        // a bare list is panels; anything else gives none
        assert_eq!(tables_of(&json!([{"panel": "P1"}]), "E-9").0.len(), 1);
        for bad in [json!("yes"), json!(42), json!({"panels": "L1"}), json!({"fixtures": [1, 2]}), json!(null)] {
            let (p, f) = tables_of(&bad, "E-9");
            assert!(p.is_empty() && f.is_empty(), "{bad}");
        }
    }

    #[test]
    fn a_sheet_carries_tables_by_its_type_its_title_or_its_ruled_cells() {
        let l = |cells: usize| Lettering { cells, ..Lettering::default() };
        assert!(carries_tables(&json!({"type": "schedule", "title": "ELECTRICAL"}), &l(0)));
        assert!(carries_tables(&json!({"type": "unknown", "title": "PANEL SCHEDULES"}), &l(0)));
        // a plan whose page holds a ruled table with words (its fixture schedule)
        assert!(carries_tables(&json!({"type": "plan", "title": "LIGHTING PLAN"}), &l(60)));
        assert!(!carries_tables(&json!({"type": "plan", "title": "LIGHTING PLAN"}), &l(6)));
        // the electrical ones: an electrical (or combined trade's) sheet titled for tables
        assert!(electrical_tables(&json!({"discipline": "E", "type": "schedule", "title": "ELECTRICAL SCHEDULES"})));
        assert!(electrical_tables(&json!({"discipline": "MEP", "type": "unknown", "title": "PANEL SCHEDULES"})));
        assert!(!electrical_tables(&json!({"discipline": "A", "type": "schedule", "title": "ROOM FINISH SCHEDULE"})));
        assert!(!electrical_tables(&json!({"discipline": "E", "type": "plan", "title": "POWER PLAN"})));
    }

    #[test]
    fn answered_tables_replace_the_ones_read_under_their_tags() {
        let read =
            vec![PanelSchedule { panel: "L1".into(), ..PanelSchedule::default() }, PanelSchedule { panel: "P1".into(), ..PanelSchedule::default() }];
        let answered = vec![PanelSchedule { panel: "l1".into(), source: "E-9".into(), ..PanelSchedule::default() }];
        let out = with_answered_panels(read, answered);
        assert_eq!(out.iter().map(|p| (p.panel.as_str(), p.source.as_str())).collect::<Vec<_>>(), [("P1", ""), ("l1", "E-9")]);
    }

    #[test]
    fn unsure_entries_go_to_the_table_titled_above_them() {
        let t = |v: &str, x: f64, y: f64, unsure: bool| SheetText { value: v.into(), at: Vec2::new(x, y), height: 0.1, unsure };
        let texts = vec![
            t("PANEL L1 SCHEDULE", 1.0, 10.0, false),
            t("PANEL P1 SCHEDULE", 1.0, 5.0, false),
            t("2O", 2.0, 9.0, true),
            t("I", 3.0, 8.5, true),
            t("3S", 2.0, 4.0, true),
            t("SEE NOTE 4 ON THE PANEL SCHEDULE SHEET FOR THE BREAKERS OF THE SECOND FLOOR", 1.0, 12.0, false),
            t("X#", 30.0, 1.0, true),
        ];
        let tables = unsure_tables(&texts);
        let names: Vec<(&str, usize)> = tables.iter().map(|(n, _, v)| (n.as_str(), v.len())).collect();
        assert_eq!(names, [("PANEL L1 SCHEDULE", 2), ("PANEL P1 SCHEDULE", 1), ("", 1)]);
        assert!(tables[0].1.contains(Vec2::new(1.0, 10.0)) && tables[0].1.contains(Vec2::new(3.0, 8.5)));
    }
}
