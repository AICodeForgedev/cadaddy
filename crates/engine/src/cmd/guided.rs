//! Guided pipeline: software does the legwork, the agent checks work and answers questions at
//! checkpoints (Q5245). Each stage is deterministic code; the agent never sequences commands.
//!
//! A **job** runs a fixed pipeline on a print set: import → classify → levels/scale → rooms →
//! devices/symbols → bim.build → takeoff → estimate|clash. Between stages (and within them),
//! the pipeline pauses with **questions** when confidence is low or a check fails. The agent
//! (or a human) answers; answers become project rules for future runs.
//!
//! API: `job.start`, `job.next`, `job.answer`, `job.status`, `job.explain`, `job.rules`,
//! `job.report`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

use super::inventory::MarkFate;
use super::{CommandSpec, bad, str_param};
use crate::{Result, Session};

// ─── Job stages (one file per stage under cmd/guided/, tools/split-guided) ─────

mod bim_build;
mod job_commands;
pub use self::job_commands::*;
mod bim_build_checks;
mod bim_build_devices;
mod bim_build_spec;
mod circuit_labels;
mod devices;
mod devices_marks;
use self::devices::*;
mod lighting_steps;
pub(crate) use self::lighting_steps::*;
mod plan_symbols;
use self::plan_symbols::*;
mod device_census;
use self::device_census::*;
mod arch_placer;
mod classify_levels;
mod documented_objects;
mod equipment;
mod gear;
mod keynote_steps;
mod legend_tables;
mod mech_runs;
mod mep_runs;
mod model_build;
mod model_documents;
mod plumbing_fixtures;
mod plumbing_runs;
mod plumbing_stacks;
mod questions;
mod registration;
mod reports;
mod rooms_stage;
mod schedule_tables;
mod sheet_index;
mod site_work;
mod typical_heights;
mod typical_rcp;
mod typical_units;
mod underground;
pub(crate) mod unit_codes;
mod view_scales;
mod walls_rooms;

// The `cmd` items the stage files reach as `super::<name>`, as they did from guided.rs.
use super::{
    accsched, appvent, archauthority, autospec, bimlook, bimwork, branchfeed, breakers, bspec, buildings, buildrec, caseworklights, ceilheight,
    civilsvc, coderules, concrete, conduitroute, crossdisc, dampers, dimreader, dimspot, doc_objects, doccheck, docsource, doorside, ductcaps,
    ductflex, elemprops, elevwindows, equipdisc, equipsize, equipsub, exchange, exhaustrisers, exterior, famatrix, fashop, fieldview, file, fillin,
    finishsched, fixturefit, fixturetags, floorasm, floorcheck, floortypes, forms, fpsupervise, gearbuild, gearspace, grids, gridtable, hoistway,
    identity, inline, inventory, jobtemp, keynotes, labelspot, lighting, lightsched, loadcalc, loosesym, manifolds, memstat, mep, mepatoms, modify,
    mountlist, onelinegear, panelsched, perceive, planscale, plumbing, plumbproducts, powerpacks, printcond, printfp, printmep, printset, products,
    propfill, propuse, provenance, reach, readers, recess, requirements, revcurrency, rooms3d, runtidy, schedequip, schedules, scope, sheetanswers,
    sheetcheck, sheetreg, sitegrade, sitereg, sitework, spec_import, spelled, stackfit, stairs, strokesheets, submittals, symbolshape, symtable,
    throughwall, tradeatoms, traderooms, trusslayout, ugcircuit, ugplan, ugsheets, unitmarks, unplacedequip, utilityxfmr, validate, validate_gear,
    validate_height, valueeng, wallbuildup, wallcheck, wallgen, walllayout, walltypes, waterfill, windowtypes, wiretable, wordrules,
};
// The ones only test code reaches that way.
#[cfg(test)]
use super::agentready;

use self::arch_placer::*;
use self::bim_build::*;
pub(crate) use self::bim_build_checks::*;
use self::bim_build_devices::*;
use self::bim_build_spec::*;
pub use self::classify_levels::*;
pub use self::devices_marks::*;
use self::documented_objects::*;
use self::equipment::*;
use self::gear::*;
pub(crate) use self::keynote_steps::keynote_marker_shapes;
use self::keynote_steps::*;
use self::legend_tables::*;
use self::mech_runs::*;
pub(crate) use self::mep_runs::*;
pub(crate) use self::model_build::*;
pub use self::model_documents::*;
pub(crate) use self::plumbing_fixtures::*;
pub(crate) use self::plumbing_runs::*;
use self::plumbing_stacks::*;
pub use self::questions::*;
use self::registration::*;
use self::reports::*;
pub(crate) use self::rooms_stage::*;
pub(crate) use self::schedule_tables::*;
pub use self::sheet_index::*;
pub(crate) use self::site_work::*;
pub(crate) use self::typical_heights::*;
use self::typical_rcp::*;
pub(crate) use self::typical_units::*;
use self::underground::*;
use self::unit_codes::*;
pub use self::view_scales::*;
pub(crate) use self::walls_rooms::*;

// ─── Limits ─────────────────────────────────────────────────────────────────

/// Most questions one stage may produce (hostile inputs).
const MAX_QUESTIONS_PER_STAGE: usize = 500;
/// Most verify samples per stage.
const MAX_VERIFY_SAMPLES: usize = 20;
/// Most texts read per sheet when looking for its legends and schedules.
const MAX_SHEET_TEXTS: usize = 200_000;
/// Objects of one sheet looked at for its grid bubbles, at most.
const MAX_SHEET_OBJECTS: usize = 2_000_000;
/// Most rules a job may learn.
const MAX_RULES: usize = 5_000;
/// Most audit entries kept (oldest trimmed).
const MAX_AUDIT: usize = 50_000;
/// Block timeout for `job.next` (ms) before returning progress (reserved for future use).
const _DEFAULT_WAIT_MS: u64 = 5_000;
/// Most worklist items kept.
const MAX_WORKLIST: usize = 10_000;
/// Verify samples a stage asks about when the job asks (the rest take their default): a spot
/// check, not every room.
const VERIFY_ASKED: usize = 3;
/// Most numbers kept when comparing a stage's result before and after an answer.
const MAX_DIGEST: usize = 400;

// ─── Types ──────────────────────────────────────────────────────────────────

/// The goals a guided job can pursue; each stops at a different stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobGoal {
    Cdy,
    Bim,
    Takeoff,
    Estimate,
    Clash,
    /// Everything through clash detection, then the construction sequence (`schedule.build`).
    Sequence,
}

impl JobGoal {
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "cdy" => Some(Self::Cdy),
            "bim" => Some(Self::Bim),
            "takeoff" => Some(Self::Takeoff),
            "estimate" => Some(Self::Estimate),
            "clash" => Some(Self::Clash),
            "sequence" => Some(Self::Sequence),
            _ => None,
        }
    }

    /// The last stage this goal needs.
    fn last_stage(&self) -> StageName {
        match self {
            Self::Cdy => StageName::Import,
            Self::Bim => StageName::BimBuild,
            Self::Takeoff => StageName::Takeoff,
            Self::Estimate => StageName::Estimate,
            Self::Clash | Self::Sequence => StageName::Clash,
        }
    }
}

/// Fixed pipeline stages in execution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageName {
    Import,
    Classify,
    Levels,
    Rooms,
    Devices,
    MepRead,
    BimBuild,
    Takeoff,
    Estimate,
    Clash,
}

impl StageName {
    pub const ALL: &'static [StageName] = &[
        StageName::Import,
        StageName::Classify,
        StageName::Levels,
        StageName::Rooms,
        StageName::Devices,
        StageName::MepRead,
        StageName::BimBuild,
        StageName::Takeoff,
        StageName::Estimate,
        StageName::Clash,
    ];

    /// The stage's name in answers (`bim_build`).
    pub fn label_str(self) -> &'static str {
        self.label()
    }

    fn label(self) -> &'static str {
        match self {
            Self::Import => "import",
            Self::Classify => "classify",
            Self::Levels => "levels",
            Self::Rooms => "rooms",
            Self::Devices => "devices",
            Self::MepRead => "mep_read",
            Self::BimBuild => "bim_build",
            Self::Takeoff => "takeoff",
            Self::Estimate => "estimate",
            Self::Clash => "clash",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Import => "Import print set (PDFs/DWGs)",
            Self::Classify => "Classify sheets by discipline and level",
            Self::Levels => "Detect levels, scales and elevations",
            Self::Rooms => "Detect rooms, names and areas",
            Self::Devices => "Detect devices, symbols and counts",
            Self::MepRead => "Read MEP ductwork, piping and equipment",
            Self::BimBuild => "Build 3D BIM model from spec",
            Self::Takeoff => "Quantity takeoff",
            Self::Estimate => "Estimate (prices and labor)",
            Self::Clash => "Clash detection",
        }
    }
}

/// Status of a pipeline stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    /// Not started yet.
    Pending,
    /// Running (in the middle of deterministic work).
    Running,
    /// Paused: has unanswered questions.
    Paused,
    /// Done: all questions answered, stage complete.
    Done,
    /// Skipped: not needed for this goal.
    Skipped,
    /// Error: stage failed (message stored in result).
    Error,
}

/// State of one pipeline stage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageState {
    pub name: StageName,
    pub status: StageStatus,
    /// Questions this stage raised.
    pub questions: Vec<Question>,
    /// Verify samples (spot-check after stage completes).
    pub verify: Vec<Question>,
    /// Completeness checkpoint questions (MUST 9-11).
    pub completeness: Vec<Question>,
    /// Stage result data (counts, summaries).
    pub result: Option<Value>,
    /// Error message if status is Error.
    pub error: Option<String>,
    /// How long the stage's work took (ms), once it has run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    /// The build that ran the stage ([`source_stamp`]): a resumed job runs again what another
    /// build read (none: a stage run before stages were stamped, or not run yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

impl StageState {
    pub fn new(name: StageName) -> Self {
        Self {
            name,
            status: StageStatus::Pending,
            questions: Vec::new(),
            verify: Vec::new(),
            completeness: Vec::new(),
            result: None,
            error: None,
            elapsed_ms: None,
            build: None,
        }
    }

    /// All unanswered questions across regular, verify and completeness.
    pub fn unanswered(&self) -> Vec<&Question> {
        self.questions.iter().chain(self.verify.iter()).chain(self.completeness.iter()).filter(|q| q.answer.is_none()).collect()
    }
}

/// A question the pipeline asks the agent or user.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question {
    /// Unique id: `Q-<stage>-<seq>`.
    pub id: String,
    /// Which stage raised it.
    pub stage: StageName,
    /// The question text.
    pub question: String,
    /// Why the pipeline is asking (confidence too low, check failed, verify sample).
    pub why: String,
    /// Offered choices (may be empty for free-form).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Evidence supporting the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<QuestionEvidence>,
    /// Default answer if the agent accepts without choosing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// JSON schema the answer must match (or null for any string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_schema: Option<Value>,
    /// The answer, once provided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Value>,
    /// Who answered (agent, user, default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// When answered (ISO 8601).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<String>,
    /// Kind of question: doubt, verify, completeness.
    #[serde(default)]
    pub kind: QuestionKind,
}

/// Evidence attached to a question: crops, values, references.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuestionEvidence {
    /// Path to a crop image (PNG).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_png_path: Option<String>,
    /// Sheet name or number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// Location on the sheet (drawing coordinates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// Values the pipeline read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Value>,
    /// Handle references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handles: Vec<String>,
    /// For completeness: tiled crops with every counted item boxed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiled_crops: Option<Vec<String>>,
    /// Leftover candidates not matched to any library symbol.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<LeftoverCandidate>,
}

/// An unmatched symbol-like cluster found during completeness checking.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeftoverCandidate {
    /// Description of what was found.
    pub description: String,
    /// Crop image path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_path: Option<String>,
    /// Location on the sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// Sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// Count of similar clusters.
    pub count: usize,
}

/// What kind of question this is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// Confidence doubt or check failure.
    #[default]
    Doubt,
    /// Spot-check verify sample.
    Verify,
    /// Completeness: "what did I miss?"
    Completeness,
}

/// A finding from a stage that needs attention: empty result, error, or other issue.
/// Unlike a question (which pauses the pipeline), a finding is logged on the worklist
/// and may or may not block the pipeline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobFinding {
    /// Unique id: `F-<stage>-<seq>`.
    pub id: String,
    pub stage: StageName,
    /// What was found (or not found).
    pub description: String,
    /// Why this is a finding.
    pub why: String,
    /// Severity: 1 (info) to 5 (critical).
    pub severity: u8,
    /// Suggested actions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// Evidence supporting the finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<QuestionEvidence>,
    /// Whether this blocks the pipeline from advancing past this stage.
    #[serde(default)]
    pub blocking: bool,
    /// A conflict the build checked (documents against each other, the code or physical
    /// reality): how many it found and how many of them it built corrected for the field, each
    /// keeping its design value beside the installed one (Q6216). `None`: not a conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<[usize; 2]>,
    /// Newer documents could answer it (Q6618): the request to check the project's source for
    /// a newer sheet, an ASI, an RFI response or a submittal, naming the sheets and sections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_source: Option<Value>,
}

/// A work item on the job worklist: a question, finding, or action with undo support.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkItem {
    /// Unique id.
    pub id: String,
    /// `question`, `finding`, `action`.
    pub kind: String,
    pub stage: StageName,
    pub summary: String,
    /// Status: `pending`, `resolved`, `deferred`.
    #[serde(default = "default_pending")]
    pub status: String,
    /// Evidence (crop, values, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<QuestionEvidence>,
    /// Available actions / choices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// The resolution (answer or action taken).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Value>,
    /// Delta for undo: what command to run to reverse the resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_delta: Option<Value>,
}

fn default_pending() -> String {
    "pending".into()
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn default_picture_dpi() -> f64 {
    super::sheetcheck::DEFAULT_DPI
}

/// An entry in the audit trail.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEntry {
    /// ISO 8601 timestamp.
    pub when: String,
    /// What happened.
    pub event: String,
    /// Who did it (agent, user, pipeline, default).
    pub who: String,
    /// Question id, if applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<String>,
    /// Stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<StageName>,
    /// Details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

/// A learned project rule from an answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LearnedRule {
    /// Rule key: `symbol:HEXAGON_WP -> device:weatherproof_receptacle`.
    pub key: String,
    /// Rule value.
    pub value: String,
    /// Which question taught it.
    pub from_question: String,
    /// Which stage.
    pub stage: StageName,
    /// How many times it has been applied automatically.
    #[serde(default)]
    pub auto_applied: usize,
}

/// The full state of a guided job (serialized to JSON alongside the .cdy).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GuidedJob {
    /// Unique job id.
    pub id: String,
    /// The goal: how far the pipeline goes.
    pub goal: JobGoal,
    /// ISO 8601 creation time.
    pub created: String,
    /// The print-set path (folder of PDFs).
    pub pdfs_path: String,
    /// Pipeline stages in order.
    pub stages: Vec<StageState>,
    /// Learned project rules from answers.
    pub rules: Vec<LearnedRule>,
    /// Audit trail.
    pub audit: Vec<AuditEntry>,
    /// Findings from stages (empty results, errors, etc.).
    #[serde(default)]
    pub findings: Vec<JobFinding>,
    /// Worklist: questions, findings, and actions unified for the UI.
    #[serde(default)]
    pub worklist: Vec<WorkItem>,
    /// Classified sheet info cached after classify stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<Value>,
    /// Global question counter (for unique ids).
    question_seq: u32,
    /// Global finding counter.
    #[serde(default)]
    finding_seq: u32,
    /// True once plan-sheet PDFs have been imported into the session's drawing(s).
    #[serde(default)]
    sheets_loaded: bool,
    /// Where the job's drawing is saved after each stage (none: no checkpoints).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<String>,
    /// The checkpoint is a path the caller gave: it stays when the job is done (only the job's
    /// own one in the temporary folder is removed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkpoint_given: bool,
    /// Submittal PDFs (or folders of them) whose products go onto the built elements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submittals: Vec<String>,
    /// Sprinkler shop drawings found in the project's folder that an answer took (Q6739): read
    /// for fire protection with the submittals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sprinkler_files: Vec<String>,
    /// Specification section PDFs (or folders of them): what each kind of product must be.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub specs: Vec<String>,
    /// The specifications the job found itself when given none ([`look_for_specs`]): folders or
    /// files. `None`: not looked for yet (a checkpoint from before the search).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specs_found: Option<Vec<String>>,
    /// Where the job's specifications came from, in words (given, found and how, none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub specs_how: Vec<String>,
    /// The specification sections the build read (`bim.products`' `sections_read`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_sections_read: Vec<String>,
    /// The drawing sheets the project manual makes a division's specification (`DIVISION 26 --
    /// ELECTRICAL: Refer Sheet E4.1`): read as specification text, never as plans.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_sheets: Vec<super::products::DivisionSheet>,
    /// The job goes on without a specification, as answered ("none"): it doesn't look again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub specs_declined: bool,
    /// The company's cost DB (a private export: labor in dollars), for value engineering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_db: Option<String>,
    /// The type marks the submittals give products for: device types as the legends' are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submittal_types: Vec<String>,
    /// Those of them that are luminaires (their cut sheets): they hang at the ceiling.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub luminaire_types: Vec<String>,
    /// The luminaires that go on a wall (an exit sign, a sconce, a wall pack).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wall_luminaire_types: Vec<String>,
    /// What the print folder held when the job started ([`prints_stamp`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prints_stamp: String,
    /// Each print file the job started from (name below the folder, size, content hash): a
    /// checkpoint resumes against the same prints wherever they are, and a difference is named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints_files: Vec<PrintFile>,
    /// The set's sheet index from classify: one entry per real sheet, and the levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<Value>,
    /// Where each imported plan sheet sits in the drawing (side by side, a level's sheets
    /// together), so what is read on it carries the sheet's level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheet_regions: Vec<SheetRegion>,
    /// The objects each imported sheet added (the sheets overlap in model space, so each
    /// sheet's legend applies to its own symbols only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheet_spans: Vec<SheetSpan>,
    /// How each imported sheet's scale was read (its note, lettering drawn as shapes, its
    /// dimension strings, none): a plan left at paper size can't be measured (Q6323).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheet_scales: Vec<SheetScale>,
    /// The sheets the import couldn't read (`A-101.dxf: why`), in the job's reply as a warning
    /// (Q6382: a DWG set read as PDFs built nothing and was reported done).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_sheets: Vec<String>,
    /// The devices the devices stage confirmed (type, where, sheet, level, circuit): the
    /// bim_build stage puts them in the model after it drafts the building spec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<super::readers::ReadDevice>,
    /// The overall plans' devices the devices stage left out as copies of a registered enlarged
    /// view's (Q6920), where their overall plans draw them: the BIM build's symbol search takes
    /// the same decision for the symbols drawing them, so the model holds what the stage counted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enlarged_left_out: Vec<super::readers::ReadDevice>,
    /// The plumbing plans' fixture tags no schedule row lists that the devices stage built by
    /// their letters (Q6878, Q6916): each one's fixture, basis and sheets. Their fixtures are in
    /// [`Self::devices`] (the devices stage reads and counts them); the bim_build stage names the
    /// model's fixtures, sizes their connections and asks its RFI from these rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_tag_fixtures: Vec<PlanTagFixture>,
    /// Those tags the devices stage built no fixture for: `[handle, kept handle, why]` (the kept
    /// handle empty for a tag that is no fixture, else the one unit it is), so the BIM build notes
    /// their fates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_tag_left: Vec<[String; 3]>,
    /// How the last BIM build put [`Self::devices`] onto the levels' plans (Q6645): each sheet's
    /// registration (the transform its placer used, or why none held) and the devices that went
    /// through it. Validate's overlay maps every symbol through it. `None`: the build placed
    /// nothing by registration (the devices stand where their sheets draw them), or a job from
    /// before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_placement: Option<DevicePlacement>,
    /// What the mechanical and plumbing plans read (mep_read), each run on its sheet's level:
    /// the BIM build puts it into the spec it drafts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mep: Option<cadaddy_walk3d::Mep>,
    /// The branch circuits the electrical plans and the devices give (mep_read, Q6007): one
    /// `circuit` tag each, whose conduit runs are in [`Self::mep`]; the BIM build puts them in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub circuits: Vec<cadaddy_walk3d::tags::ElementTag>,
    /// Auto mode (`job.start {auto: true}`): every question with a default takes it and the job
    /// runs on. Off (the default) the job stops at each checkpoint until it is answered.
    #[serde(default)]
    pub auto: bool,
    /// The sheet-index checkpoint (Q6517) stops the job for its packet (`job.start {sheet_check:
    /// false}`: the job goes on, its reading listed as unchecked in the report).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub sheet_check: bool,
    /// Pixels a sheet inch in the packet's page pictures (0: none).
    #[serde(default = "default_picture_dpi")]
    pub sheet_picture_dpi: f64,
    /// A sheet correction came after the sheets were imported: the next re-run imports them
    /// again, on a fresh drawing, from the levels stage on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reimport: bool,
    /// The bar under which a sheet reading is asked about rather than built on (Q6836, 0..1;
    /// `job.start {confidence_bar}`): none, the rule data's (`sheetanswers.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_bar: Option<f64>,
    /// An earlier job's sheet answers to carry to this set's sheets at classify
    /// (`job.start {answers_from}`), and the file they came from. Emptied once carried.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub carry_in: BTreeMap<String, super::sheetcheck::SheetCorrection>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub carry_from: String,
    /// What was carried from the earlier job, and what wasn't and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<Value>,
    /// What the answers kept out of each imported sheet's reading (Q6836).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_out: Vec<Value>,
    /// Questions asked even in auto mode: a stage that should find things found none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub always_ask: BTreeSet<String>,
    /// Always-asked questions whose default leaves the model buildable (Q6668): a stage that
    /// should find things found none, and its default ("none on these sheets") builds the rest
    /// with that part empty and listed in the findings. Attended, they are asked like the rest of
    /// [`Self::always_ask`]; in auto mode they take their default, recorded as an assumption
    /// (`answered_by` [`ASSUMED`]) and listed in the report, instead of stopping the job.
    /// Questions with no safe default (a plan's scale) are never here and still stop it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub assume_in_auto: BTreeSet<String>,
    /// Floor to floor (feet) given as an answer, over the sections' and the 10' guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_ft: Option<f64>,
    /// The levels an answer named when the drawings gave none (`1, 2, 3, R`), bottom up: the
    /// levels stage makes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels_given: Vec<String>,
    /// What answers said about each level (its elevation, its name, or that it is right), by
    /// the level as the questions name it, upper case.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub level_answers: BTreeMap<String, LevelAnswer>,
    /// The first stage answers given with `rerun: false` changed: it runs again on the next
    /// `job.answer` or `job.next`, once for all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerun_held: Option<StageName>,
    /// The drawing's building spec when each stage started (stages store their own, and the
    /// readers use it): a stage that runs again starts from the one it had.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    spec_at_start: BTreeMap<StageName, Option<String>>,
    /// Stopped by a cancel (MCP `notifications/cancelled`, the `cancel` tool) at the stage it
    /// names; job.next goes on from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<StageName>,
    /// Answered questions of stages being run again, to carry their answers over. Kept with the
    /// job: a re-run that pauses at an earlier stage still gives the later ones their answers
    /// (Q6618: after a pull, 24 of 49 answers were asked again).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    carry: Vec<Question>,
    /// The sheet map read off the loaded sheets, in short ([`super::printset::links_summary`]):
    /// callouts resolved, enlarged plans registered, match lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<Value>,
    /// The requirements' measure as the BIM build left the model (Q6619,
    /// [`super::requirements::summary`]): each object kind's requirements, the objects each
    /// looked at and how many it left open; the RFIs are in the building spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<Value>,
    /// What the BIM build did with the marks it read, by the mark's handle (hex): left out and
    /// why, or one with another sheet's. The print inventory ([`super::inventory`]) takes it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mark_fates: BTreeMap<String, super::inventory::MarkFate>,
    /// The project the prints belong to, when one does (Q6618): it is asked for its latest
    /// documents, and the reports name the issue they were built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documents: Option<super::docsource::JobDocuments>,
}

/// A plumbing plan's fixture tag no schedule row lists, named by its letters (Q6878): the row
/// the devices stage built its fixtures by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTagFixture {
    pub tag: String,
    /// The fixture its letters (or the plan's note) name: `WATER CLOSET`.
    pub fixture: String,
    /// Why: the rules data or the note that says so.
    pub basis: String,
    /// The sheets lettering it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<String>,
}

/// How the BIM build put the job's devices onto the levels' plans (Q6645).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicePlacement {
    /// How many devices the job had when the build placed them: a reading after it (more or
    /// fewer devices) leaves the placement stale, and nothing is mapped through it.
    pub devices: usize,
    pub sheets: Vec<PlacedSheet>,
}

/// One sheet's registration onto one level's plan, as the BIM build placed its devices by it
/// (Q6645): a sheet whose views are placed apart (each by its grids) has one per transform.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacedSheet {
    pub sheet: String,
    pub level: String,
    /// `p ↦ R·p + t`, `R = [[a, −b], [b, a]]` as `[a, b, tx, ty]`: sheet to the level's plan
    /// (drawing units). `None`: no registration placed these devices ([`Self::why`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<[f64; 4]>,
    /// Its scale and turn (degrees), for the reader.
    #[serde(default)]
    pub scale: f64,
    #[serde(default)]
    pub turn_deg: f64,
    /// Why there is no transform (a typical room's plan stamps its devices into the rooms of
    /// its type; no registration holds for the sheet's view).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The job's devices placed by it (indexes into [`GuidedJob::devices`]).
    pub devices: Vec<u32>,
}

impl PlacedSheet {
    /// Where a point of the sheet goes on the level's plan (`None`: not registered).
    pub fn apply(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let [a, b, tx, ty] = self.transform?;
        let q = [a * p[0] - b * p[1] + tx, b * p[0] + a * p[1] + ty];
        (q[0].is_finite() && q[1].is_finite()).then_some(q)
    }
}

/// Most registrations kept with a job (a set of a few hundred sheets, each view apart).
const MAX_REGISTRATIONS: usize = 5_000;

/// Why a device a typical room's plan shows has no one place on a floor.
const STAMPED_WHY: &str = "a typical room's plan: its devices are stamped into every room of its type";
/// Why a device no registration places has no place on a floor.
pub(crate) const UNREGISTERED_WHY: &str = "no registration puts this sheet's view onto its level's plan";

/// The registrations the build placed `devices` by (Q6645): for each device, `None` when a typical
/// room's view takes it, else the transform its sheet's registration gives (`None`: none holds).
fn device_placement(devices: &[super::readers::ReadDevice], how: impl Fn(&super::readers::ReadDevice) -> Placed) -> DevicePlacement {
    let mut sheets: Vec<PlacedSheet> = Vec::new();
    let mut at: BTreeMap<(String, String, Option<[u64; 4]>, String), usize> = BTreeMap::new();
    for (i, dv) in devices.iter().enumerate() {
        let Ok(i) = u32::try_from(i) else { break };
        let (sim, why) = match how(dv) {
            Placed::Stamped => (None, STAMPED_WHY.to_string()),
            Placed::By(m) => (Some(m), String::new()),
            Placed::Nowhere(why) if why.is_empty() => (None, UNREGISTERED_WHY.to_string()),
            Placed::Nowhere(why) => (None, why),
        };
        let t = sim.map(|m| [m.a, m.b, m.tx, m.ty]);
        let key = (sheet_key(&dv.sheet), dv.level.to_ascii_uppercase(), t.map(|t| t.map(f64::to_bits)), why.clone());
        let k = match at.get(&key) {
            Some(k) => *k,
            None if sheets.len() < MAX_REGISTRATIONS => {
                at.insert(key, sheets.len());
                sheets.push(PlacedSheet {
                    sheet: dv.sheet.clone(),
                    level: dv.level.clone(),
                    transform: t,
                    scale: sim.map_or(0.0, |m| m.scale()),
                    turn_deg: sim.map_or(0.0, |m| m.rotation_deg()),
                    why,
                    devices: Vec::new(),
                });
                sheets.len() - 1
            }
            None => continue,
        };
        if let Some(r) = sheets.get_mut(k) {
            r.devices.push(i);
        }
    }
    DevicePlacement { devices: devices.len(), sheets }
}

/// How the build placed one device (Q6645).
enum Placed {
    /// A typical room's view: stamped into the rooms of its type.
    Stamped,
    /// By its sheet's registration.
    By(cadaddy_mepfix::tagid::Sim),
    /// No registration places it there: why ([`unplaced_why`]).
    Nowhere(String),
}

pub use cadaddy_walk3d::levels::SheetView;

impl GuidedJob {
    /// The level of the imported sheet holding `at`.
    /// A sheet printing several levels' plans is one region per view: the view holding `at`
    /// (outside every view, its notes and title block: the sheet's first region).
    pub fn level_at(&self, at: [f64; 2]) -> Option<&SheetRegion> {
        let on_sheet = |r: &&SheetRegion| at[0] >= r.rect[0] && at[0] <= r.rect[2] && at[1] >= r.rect[1] && at[1] <= r.rect[3];
        let mut here = self.sheet_regions.iter().filter(on_sheet);
        let first = here.next()?;
        if first.view.is_none() || first.in_view(at) {
            return Some(first);
        }
        Some(here.take_while(|r| r.rect == first.rect).find(|r| r.in_view(at)).unwrap_or(first))
    }
}

impl GuidedJob {
    pub fn new(pdfs: &str, goal: JobGoal) -> Self {
        let stages: Vec<StageState> = StageName::ALL
            .iter()
            .map(|&n| {
                let mut st = StageState::new(n);
                if n > goal.last_stage() {
                    st.status = StageStatus::Skipped;
                }
                st
            })
            .collect();
        Self {
            id: format!("job-{:08x}", {
                use std::collections::hash_map::DefaultHasher;
                use std::hash::{Hash, Hasher};
                let mut h = DefaultHasher::new();
                pdfs.hash(&mut h);
                // Mix in something unique enough without std::time on wasm.
                goal.last_stage().label().hash(&mut h);
                (h.finish() & 0xFFFF_FFFF) as u32
            }),
            goal,
            created: now_iso(),
            pdfs_path: pdfs.to_string(),
            stages,
            rules: Vec::new(),
            audit: Vec::new(),
            findings: Vec::new(),
            worklist: Vec::new(),
            sheets: None,
            question_seq: 0,
            finding_seq: 0,
            sheets_loaded: false,
            checkpoint: None,
            checkpoint_given: false,
            submittals: Vec::new(),
            sprinkler_files: Vec::new(),
            specs: Vec::new(),
            specs_found: None,
            specs_how: Vec::new(),
            spec_sections_read: Vec::new(),
            spec_sheets: Vec::new(),
            specs_declined: false,
            cost_db: None,
            submittal_types: Vec::new(),
            luminaire_types: Vec::new(),
            wall_luminaire_types: Vec::new(),
            prints_stamp: String::new(),
            prints_files: Vec::new(),
            index: None,
            sheet_regions: Vec::new(),
            sheet_spans: Vec::new(),
            sheet_scales: Vec::new(),
            unread_sheets: Vec::new(),
            devices: Vec::new(),
            plan_tag_fixtures: Vec::new(),
            plan_tag_left: Vec::new(),
            device_placement: None,
            mep: None,
            circuits: Vec::new(),
            auto: false,
            sheet_check: true,
            sheet_picture_dpi: super::sheetcheck::DEFAULT_DPI,
            reimport: false,
            confidence_bar: None,
            carry_in: BTreeMap::new(),
            carry_from: String::new(),
            carried: None,
            kept_out: Vec::new(),
            always_ask: BTreeSet::new(),
            assume_in_auto: BTreeSet::new(),
            storey_ft: None,
            levels_given: Vec::new(),
            level_answers: BTreeMap::new(),
            rerun_held: None,
            spec_at_start: BTreeMap::new(),
            cancelled: None,
            carry: Vec::new(),
            links: None,
            requirements: None,
            mark_fates: BTreeMap::new(),
            documents: None,
            enlarged_left_out: Vec::new(),
        }
    }

    /// Whether the plan sheets are in the job's drawing (a pull that changes them imports them again).
    pub fn sheets_loaded_flag(&self) -> bool {
        self.sheets_loaded
    }

    /// The current stage (first non-done, non-skipped).
    pub fn current_stage(&self) -> Option<&StageState> {
        self.stages.iter().find(|s| !matches!(s.status, StageStatus::Done | StageStatus::Skipped))
    }

    pub fn stage(&self, name: StageName) -> Option<&StageState> {
        self.stages.iter().find(|s| s.name == name)
    }

    pub fn stage_mut(&mut self, name: StageName) -> Option<&mut StageState> {
        self.stages.iter_mut().find(|s| s.name == name)
    }

    /// The next unanswered question across all stages.
    pub fn next_question(&self) -> Option<&Question> {
        for stage in &self.stages {
            for q in stage.questions.iter().chain(stage.verify.iter()).chain(stage.completeness.iter()) {
                if q.answer.is_none() {
                    return Some(q);
                }
            }
        }
        None
    }

    /// Is the pipeline finished?
    pub fn is_done(&self) -> bool {
        self.stages.iter().all(|s| matches!(s.status, StageStatus::Done | StageStatus::Skipped))
    }

    /// The stage an error stopped the job at, when nothing is open (Q6600): the job has ended
    /// there and runs no further on its own. Never done (nothing was built after it), never
    /// waiting (no stage runs and no question is open); a correction or an answer that runs the
    /// stage again goes on from it.
    pub fn stopped_at(&self) -> Option<&StageState> {
        if self.next_question().is_some() {
            return None;
        }
        self.current_stage().filter(|st| st.status == StageStatus::Error)
    }

    /// Fraction complete (0.0–1.0).
    pub fn progress(&self) -> f64 {
        let active: Vec<_> = self.stages.iter().filter(|s| s.status != StageStatus::Skipped).collect();
        if active.is_empty() {
            return 1.0;
        }
        let done = active.iter().filter(|s| s.status == StageStatus::Done).count();
        done as f64 / active.len() as f64
    }

    /// Generate a question id.
    pub fn next_qid(&mut self, stage: StageName) -> String {
        self.question_seq = self.question_seq.saturating_add(1);
        format!("Q-{}-{}", stage.label(), self.question_seq)
    }

    /// Add an audit entry.
    pub fn audit(&mut self, event: &str, who: &str, question_id: Option<&str>, stage: Option<StageName>, details: Option<Value>) {
        if self.audit.len() >= MAX_AUDIT {
            // Trim oldest 10%.
            let trim = MAX_AUDIT / 10;
            self.audit.drain(..trim);
        }
        self.audit.push(AuditEntry {
            when: now_iso(),
            event: event.to_string(),
            who: who.to_string(),
            question_id: question_id.map(str::to_string),
            stage,
            details,
        });
    }

    /// Generate a finding id.
    pub fn next_fid(&mut self, stage: StageName) -> String {
        self.finding_seq = self.finding_seq.saturating_add(1);
        format!("F-{}-{}", stage.label(), self.finding_seq)
    }

    /// Add a finding and a corresponding worklist item.
    pub fn add_finding(
        &mut self,
        stage: StageName,
        description: &str,
        why: &str,
        severity: u8,
        actions: Vec<String>,
        evidence: Option<QuestionEvidence>,
        blocking: bool,
    ) {
        let fid = self.next_fid(stage);
        self.findings.push(JobFinding {
            id: fid.clone(),
            stage,
            description: description.to_string(),
            why: why.to_string(),
            severity,
            actions: actions.clone(),
            evidence: evidence.clone(),
            blocking,
            corrected: None,
            check_source: None,
        });
        if self.worklist.len() < MAX_WORKLIST {
            self.worklist.push(WorkItem {
                id: fid,
                kind: "finding".into(),
                stage,
                summary: description.to_string(),
                status: if blocking { "pending".into() } else { "info".into() },
                evidence,
                choices: actions,
                resolution: None,
                undo_delta: None,
            });
        }
    }

    /// A conflict finding (Q6216): `found` conflicts, `corrected` of them built as the field
    /// installs them with the design value kept. Info (severity 1) once every one is corrected;
    /// `severity` while some are left.
    #[allow(clippy::too_many_arguments)]
    pub fn add_conflict(
        &mut self,
        stage: StageName,
        description: &str,
        why: &str,
        severity: u8,
        actions: Vec<String>,
        found: usize,
        corrected: usize,
    ) {
        let corrected = corrected.min(found);
        self.add_finding(stage, description, why, if corrected >= found { 1 } else { severity }, actions, None, false);
        if let Some(f) = self.findings.last_mut() {
            f.corrected = Some([found, corrected]);
        }
    }

    /// The conflict findings: how many, the conflicts in them and how many were corrected.
    pub fn conflicts(&self) -> Value {
        let c: Vec<[usize; 2]> = self.findings.iter().filter_map(|f| f.corrected).collect();
        let found: usize = c.iter().map(|x| x[0]).sum();
        let fixed: usize = c.iter().map(|x| x[1]).sum();
        json!({"findings": c.len(), "conflicts": found, "corrected": fixed, "left": found - fixed.min(found), "findings_fully_corrected": c.iter().filter(|x| x[1] >= x[0]).count()})
    }

    /// Add a worklist item for a question.
    pub fn add_question_to_worklist(&mut self, q: &Question) {
        if self.worklist.len() < MAX_WORKLIST {
            self.worklist.push(WorkItem {
                id: q.id.clone(),
                kind: "question".into(),
                stage: q.stage,
                summary: q.question.clone(),
                status: if q.answer.is_some() { "resolved".into() } else { "pending".into() },
                evidence: q.evidence.clone(),
                choices: q.choices.clone(),
                resolution: q.answer.clone(),
                undo_delta: None,
            });
        }
    }

    /// Learn a rule from an answer.
    pub fn learn_rule(&mut self, key: &str, value: &str, question_id: &str, stage: StageName) {
        if self.rules.len() >= MAX_RULES {
            return;
        }
        // Update existing or add new.
        if let Some(r) = self.rules.iter_mut().find(|r| r.key == key) {
            r.value = value.to_string();
            r.from_question = question_id.to_string();
        } else {
            self.rules.push(LearnedRule {
                key: key.to_string(),
                value: value.to_string(),
                from_question: question_id.to_string(),
                stage,
                auto_applied: 0,
            });
        }
    }
}

// ─── Persistence ────────────────────────────────────────────────────────────

/// Job state is stored in `Drawing.agent` under the key `"guided_job"`.
pub(crate) fn load_job(s: &Session) -> Result<Option<GuidedJob>> {
    let agent_text = match &*s.doc()?.agent {
        Some(t) if !t.trim().is_empty() => t.clone(),
        _ => return Ok(None),
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|e| bad("job", format!("corrupt agent state: {e}")))?;
    match agent.get("guided_job") {
        Some(v) if !v.is_null() => {
            let job: GuidedJob = serde_json::from_value(v.clone()).map_err(|e| bad("job", format!("corrupt job state: {e}")))?;
            Ok(Some(job))
        }
        _ => Ok(None),
    }
}

fn save_job(s: &mut Session, job: &GuidedJob) -> Result<()> {
    let doc = s.doc_mut()?;
    let mut agent: Value = doc.agent.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(json!({}));
    agent["guided_job"] = serde_json::to_value(job).unwrap_or(json!(null));
    doc.agent = Some(agent.to_string()).into();
    Ok(())
}

// ─── Progress and checkpoints ───────────────────────────────────────────────

/// Where a running job's progress lines go besides the `job.progress` events (the CLI prints
/// them on stderr while the job runs).
static PROGRESS_SINK: std::sync::RwLock<Option<fn(&str)>> = std::sync::RwLock::new(None);

/// The running job's last progress (its `job.progress` data and line), for an interface that
/// shows it while the job runs on another thread ([`live_progress`]).
static LIVE: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

/// A job is running (job.start, job.next, job.answer…): a cancel asked for now stops it.
static JOB_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A cancel the running job takes at its next sheet or stage.
static JOB_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ask the running job (if any) to stop at its next sheet or stage. Safe to call from any
/// thread (the MCP server's input thread calls it). Whether a job was running to take it.
pub fn request_cancel() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let running = JOB_RUNNING.load(Relaxed);
    if running {
        JOB_CANCEL.store(true, Relaxed);
    }
    running
}

/// Whether the running job has been asked to stop.
pub(crate) fn cancel_requested() -> bool {
    JOB_CANCEL.load(std::sync::atomic::Ordering::Relaxed)
}

/// The flag a job's long steps (classify's sheets) stop on.
pub(crate) fn cancel_flag() -> &'static std::sync::atomic::AtomicBool {
    &JOB_CANCEL
}

/// While it lives, the job counts as running (a cancel goes to it); a cancel left from before
/// is dropped.
struct Running;

impl Running {
    fn start() -> Self {
        use std::sync::atomic::Ordering::Relaxed;
        JOB_CANCEL.store(false, Relaxed);
        *LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        JOB_RUNNING.store(true, Relaxed);
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        JOB_RUNNING.store(false, Relaxed);
        JOB_CANCEL.store(false, Relaxed);
    }
}

/// What the job last reported, from any thread (an app polls it while the job runs on a worker
/// thread, Q6269): `{stage?, step?, progress?, line, running, cancel_requested}`, the last event's
/// fields and the last progress line. `None` before a job has reported anything.
pub fn live_progress() -> Option<Value> {
    use std::sync::atomic::Ordering::Relaxed;
    let mut v = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
    if let Some(o) = v.as_object_mut() {
        o.insert("running".into(), json!(JOB_RUNNING.load(Relaxed)));
        o.insert("cancel_requested".into(), json!(JOB_CANCEL.load(Relaxed)));
    }
    Some(v)
}

/// Keep `line` (and the event's fields, when given) as the job's live progress.
fn set_live(data: Option<&Value>, line: &str) {
    let mut g = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut v = g.take().unwrap_or_else(|| json!({}));
    if let (Some(o), Some(d)) = (v.as_object_mut(), data.and_then(Value::as_object)) {
        for (k, x) in d {
            o.insert(k.clone(), x.clone());
        }
    }
    if let Some(o) = v.as_object_mut() {
        o.insert("line".into(), json!(crate::clip_input(line.trim())));
    }
    *g = Some(v);
}

/// Send a running job's progress lines (one per stage and per sheet imported) to `sink`.
pub fn set_progress_sink(sink: Option<fn(&str)>) {
    if let Ok(mut g) = PROGRESS_SINK.write() {
        *g = sink;
    }
}

/// `job 3/8 rooms`: the stage and where it is in the job's pipeline.
fn progress_tag(job: &GuidedJob, stage: StageName) -> String {
    let active: Vec<StageName> = job.stages.iter().filter(|st| st.status != StageStatus::Skipped).map(|st| st.name).collect();
    let at = active.iter().position(|n| *n == stage).map_or(0, |i| i + 1);
    format!("job {at}/{} {}", active.len(), stage.label())
}

/// A line to the progress sink only (a step inside a stage, e.g. the model build's).
pub(crate) fn progress_line(line: &str) {
    set_live(None, line);
    if let Ok(g) = PROGRESS_SINK.read()
        && let Some(sink) = *g
    {
        sink(line);
    }
}

/// A step of a stage taking longer than this says so on the progress lines.
const SLOW_STEP_S: f64 = 2.0;

/// The steps of a stage, timed: one that took over [`SLOW_STEP_S`] goes to the progress lines by
/// name, so a long stage says what held it up (a stage used to print nothing for minutes after
/// its last sheet import).
pub(crate) struct StepClock {
    at: web_time::Instant,
    tag: &'static str,
}

impl StepClock {
    pub(crate) fn new(tag: &'static str) -> Self {
        Self { at: web_time::Instant::now(), tag }
    }

    /// `what` is done: said when it was slow; the next step is timed from now.
    pub(crate) fn done(&mut self, what: &str) {
        let took = self.at.elapsed().as_secs_f64();
        if took > SLOW_STEP_S {
            progress_line(&format!("  {}: {what} took {took:.1} s", self.tag));
        }
        self.at = web_time::Instant::now();
    }
}

/// A `job.progress` event, and the line to the progress sink.
fn report_progress(s: &mut Session, data: Value, line: &str) {
    set_live(Some(&data), line);
    s.event("job.progress", data);
    if let Ok(g) = PROGRESS_SINK.read()
        && let Some(sink) = *g
    {
        sink(line);
    }
}

thread_local! {
    /// The working sets the build on this thread holds for its later steps, by name (how many of
    /// each): each step's progress names them beside the memory, so a step whose memory stays up
    /// says what is still held (Q6578).
    static BUILD_HELD: std::cell::RefCell<BTreeMap<&'static str, usize>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
thread_local! {
    /// Walks of the whole model to read sheets' views (Q6442: one per build, not one per level).
    static SHEET_VIEW_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Advance the pipeline: run the current stage and generate questions. A finished job's own
/// checkpoint (in the temporary folder) is removed; one the caller named stays, the finished
/// model in it.
fn advance_pipeline(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    let _running = Running::start();
    job.cancelled = None;
    // The firestops follow each stage and each build step from the one before it (Q6781), within
    // this run of the job only.
    super::tradeatoms::firestops_steps_reset();
    let r = advance_stages(s, job);
    super::tradeatoms::firestops_steps_reset();
    if job.is_done()
        && !job.checkpoint_given
        && let Some(path) = &job.checkpoint
    {
        let _ = crate::writefile::remove(path);
    }
    // Its sheet-index packet in the temporary folder goes too (one beside a checkpoint the
    // caller named stays with it).
    if job.is_done() && !job.checkpoint_given {
        super::sheetcheck::remove_packet(job);
    }
    // And its pictures (Q6433): with nothing left open, no question shows them again.
    if job.is_done() && job.next_question().is_none() {
        super::jobtemp::remove(&job.id);
    }
    r
}

/// Let go of what the process-wide caches hold for the drawing as a stage left it: the selection
/// indexes and the element and plan-object indexes (each holds the chunks it was made from, so
/// every chunk a later step changes stays in memory twice, old and new) and the print files
/// parsed for their pages (up to 512 MB of PDF, held from classify to the end of the job). A later
/// stage that wants one makes it again from the drawing as it is then. Each stage releases what
/// the next does not need (Q6389: the job's footprint climbed stage by stage).
fn release_stage_caches() {
    crate::spatial::clear_cache();
    super::elemprops::clear_index();
    super::overrides::clear_sources();
    cadaddy_io::pdf_read::clear_cache();
}

/// The stages that read the model the build made, never the print sheets' linework: they run with
/// the sheets out of memory (Q6577).
fn reads_the_model_only(stage: StageName) -> bool {
    matches!(stage, StageName::Takeoff | StageName::Estimate | StageName::Clash)
}

/// Once the build has read the print sheets, they go out of memory, parked as the .cdy file stores
/// them ([`Session::put_out_sheets`]), for the rest of the job's command: the stages after it read
/// the model's elements, and the job held every sheet to its end (about 1.1 GB on a four-storey
/// set, Q6577). The build's checkpoint writes them as stored (not encoded again); a step that
/// reads them again loads them ([`ensure_sheets_loaded`]); and a headless session has them back
/// when the command ends ([`Session::sheets_back_after_command`]).
fn sheets_out_after_build(s: &mut Session, job: &mut GuidedJob) {
    if !job.sheets_loaded || s.has_parked_sheets() {
        return;
    }
    let started = web_time::Instant::now();
    // The print set's sheets come from the job's state in the drawing.
    let out = save_job(s, job).and_then(|()| s.put_out_sheets());
    match out {
        Ok(0) => {}
        Ok(n) => {
            // Nothing the job runs between its stages loads them again.
            s.sheets_stay_out = true;
            let secs = started.elapsed().as_secs_f64();
            let memory = super::memstat::process_mb().map_or_else(String::new, |(now, peak)| format!(" (memory {now} MB, peak {peak} MB)"));
            progress_line(&format!("  print sheets out of memory: {n} objects in {secs:.1} s{memory}"));
            let stage = job.current_stage().map(|st| st.name);
            job.audit("sheets_out", "pipeline", None, stage, Some(json!({"objects": n, "seconds": secs})));
        }
        Err(e) => progress_line(&format!("  the print sheets stay in memory: {e}")),
    }
}

/// Stop the job at `stage` for a cancel: the stage waits (pending) and job.next runs it.
fn stop_cancelled(s: &mut Session, job: &mut GuidedJob, stage: StageName) {
    JOB_CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(st) = job.stage_mut(stage) {
        st.status = StageStatus::Pending;
        st.result = None;
        st.build = None;
    }
    job.cancelled = Some(stage);
    job.audit("job_cancelled", "agent", None, Some(stage), None);
    let line = format!("job: cancelled at {}; job.next goes on from there", stage.label());
    report_progress(s, json!({"stage": stage.label(), "step": "cancelled"}), &line);
    s.echo(line);
}

fn advance_stages(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    loop {
        let stage_name = match job.current_stage() {
            Some(st) if st.status == StageStatus::Paused => {
                let name = st.name;
                // Take the defaults of the questions the job doesn't ask.
                auto_answer(job, name);
                // Still have unanswered questions with no default — pause.
                if let Some(st) = job.stage(name)
                    && !st.unanswered().is_empty()
                {
                    return Ok(());
                }
                // All questions answered — mark done, move to next.
                if let Some(st) = job.stage_mut(name) {
                    st.status = StageStatus::Done;
                    job.audit("stage_done", "pipeline", None, Some(name), None);
                }
                continue;
            }
            Some(st) if st.status == StageStatus::Pending => st.name,
            Some(st) if st.status == StageStatus::Running => st.name,
            _ => return Ok(()), // All done or error.
        };

        // A cancel stops the job here, before the stage.
        if cancel_requested() {
            stop_cancelled(s, job, stage_name);
            return Ok(());
        }

        // Apply any learned rules before running the stage.
        apply_rules_for_stage(s, job, stage_name)?;

        // Mark running.
        if let Some(st) = job.stage_mut(stage_name) {
            st.status = StageStatus::Running;
        }

        // Run the stage.
        let tag = progress_tag(job, stage_name);
        report_progress(
            s,
            json!({"stage": stage_name.label(), "step": "start", "progress": job.progress()}),
            &format!("{tag}: {}", stage_name.description()),
        );
        let started = web_time::Instant::now();
        if let Ok(d) = s.doc() {
            job.spec_at_start.insert(stage_name, d.building_spec.as_ref().cloned());
        }
        // What the job held before the stage (a stage a cancel cuts short leaves none of its
        // findings and questions behind).
        let held = (job.findings.len(), job.worklist.len());
        // After the rooms stage, the plan's rooms are what it read: no stage traces them again
        // (Q6362). While it runs (again), they are traced.
        let settled = if stage_name == StageName::Rooms { None } else { settled_rooms_of(job) };
        super::perceive::geometry::settle_rooms(s, settled);
        // A stage after the build runs with the sheets out of memory (a job resumed there from a
        // checkpoint has them all in), and nothing it runs loads them (Q6577).
        let model_only = reads_the_model_only(stage_name);
        if model_only {
            sheets_out_after_build(s, job);
        }
        s.sheets_stay_out = model_only;
        let result = match stage_name {
            StageName::Import => run_import(s, job),
            StageName::Classify => run_classify(s, job),
            StageName::Levels => run_levels(s, job),
            StageName::Rooms => run_rooms(s, job),
            StageName::Devices => run_devices(s, job),
            StageName::MepRead => run_mep_read_stage(s, job),
            StageName::BimBuild => run_bim_build(s, job),
            StageName::Takeoff => run_takeoff(s, job),
            StageName::Estimate => run_estimate(s, job),
            StageName::Clash => run_clash(s, job),
        };
        // Held out until the next stage says otherwise (what the job runs between them).
        if !model_only {
            s.sheets_stay_out = false;
        }
        super::perceive::geometry::settle_rooms(s, None);
        release_stage_caches();
        // the page readings the stage's steps shared (a build step reads a sheet's page again
        // after another step read it: kept for the stage, Q6972)
        cadaddy_io::pdf_read::clear_page_cache();
        // The firestops at the crossings of the runs and walls the stage added, moved or removed
        // (Q6781), before its checkpoint.
        super::tradeatoms::firestops_after_step(s);
        // The build has read the sheets: out of memory before its checkpoint is written, for
        // the rest of the job's command.
        if stage_name == StageName::BimBuild && result.is_ok() {
            sheets_out_after_build(s, job);
        }
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(st) = job.stage_mut(stage_name) {
            st.elapsed_ms = Some(ms);
            st.build = Some(source_stamp().to_string());
        }
        // Cut short by a cancel (classify stops at its next sheet, the sheet import at its next
        // page): the stage runs again in full when the job goes on. A stage the cancel didn't
        // cut keeps what it did, and the job stops before the next one.
        if cancel_requested() && (result.is_err() || stage_name == StageName::Classify) {
            if let Some(spec) = job.spec_at_start.get(&stage_name).cloned()
                && let Ok(d) = s.doc_mut()
            {
                d.building_spec = spec.into();
            }
            job.findings.truncate(held.0);
            job.worklist.truncate(held.1);
            if let Some(st) = job.stage_mut(stage_name) {
                st.questions.clear();
                st.verify.clear();
                st.completeness.clear();
            }
            stop_cancelled(s, job, stage_name);
            return Ok(());
        }
        let outcome = match &result {
            Ok(_) => "done".to_string(),
            Err(e) => format!("error: {e}"),
        };
        // With the memory the stage left and the peak so far (the stage where the peak jumps).
        let memory = super::memstat::process_mb();
        let mut end = json!({"stage": stage_name.label(), "step": "end", "elapsed_ms": ms, "ok": result.is_ok()});
        if let Some((now, peak)) = memory {
            end["memory_mb"] = json!(now);
            end["peak_mb"] = json!(peak);
        }
        let memory_text = memory.map_or_else(String::new, |(now, peak)| format!(" (memory {now} MB, peak {peak} MB)"));
        report_progress(s, end, &format!("{tag}: {outcome} in {:.1} s{memory_text}", ms as f64 / 1000.0));

        // Stop (the job pauses or ends in an error) or go on with the next stage.
        let stop = match result {
            Ok(v) => {
                // Check for blocking findings before marking done.
                let has_blocking = job.findings.iter().any(|f| f.stage == stage_name && f.blocking);
                // Store the result; questions asked again keep their earlier answers, and the
                // ones the job doesn't ask take their defaults.
                match job.stage_mut(stage_name) {
                    Some(st) => st.result = Some(v),
                    None => continue,
                }
                // The project's documents (Q6618): findings newer ones could answer, findings a
                // pull answered, and the moments the job asks for the latest.
                super::docsource::after_stage(job, stage_name);
                carry_answers(job, stage_name);
                auto_answer(job, stage_name);
                let unanswered_count = job.stage(stage_name).map_or(0, |st| st.unanswered().len());
                let all_answered = unanswered_count == 0;
                if all_answered && !has_blocking {
                    if let Some(st) = job.stage_mut(stage_name) {
                        st.status = StageStatus::Done;
                    }
                    job.audit("stage_done", "pipeline", None, Some(stage_name), None);
                    false
                } else if has_blocking {
                    // MUST 1: blocking finding → Error, not Done.
                    let msg = job
                        .findings
                        .iter()
                        .filter(|f| f.stage == stage_name && f.blocking)
                        .map(|f| f.description.as_str())
                        .collect::<Vec<_>>()
                        .join("; ");
                    if let Some(st) = job.stage_mut(stage_name) {
                        st.status = StageStatus::Error;
                        st.error = Some(msg.clone());
                    }
                    job.audit("stage_blocked", "pipeline", None, Some(stage_name), Some(json!({"blocking_findings": msg})));
                    true
                } else {
                    if let Some(st) = job.stage_mut(stage_name) {
                        st.status = StageStatus::Paused;
                    }
                    job.audit("stage_paused", "pipeline", None, Some(stage_name), Some(json!({"unanswered": unanswered_count})));
                    true
                }
            }
            Err(e) => {
                carry_answers(job, stage_name);
                let msg = e.to_string();
                // RW2 MUST 2: Error → worklist finding with evidence + actions
                // so the job never just stops silently.
                let actions = stage_error_actions(stage_name);
                let evidence = Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({"error": &msg, "stage": stage_name.label()})),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                });
                job.add_finding(
                    stage_name,
                    &format!("{} error: {msg}", stage_name.label()),
                    "Stage encountered an error and could not complete",
                    5,
                    actions,
                    evidence,
                    true,
                );
                if let Some(st) = job.stage_mut(stage_name) {
                    st.status = StageStatus::Error;
                    st.error = Some(msg.clone());
                }
                job.audit("stage_error", "pipeline", None, Some(stage_name), Some(json!({"error": msg})));
                true
            }
        };
        // A crash from here on loses no more than the next stage.
        if !job.is_done() {
            write_checkpoint(s, job);
        }
        if stop {
            return Ok(());
        }
    }
}

/// Recovery actions for a stage error (RW2 MUST 2).
pub fn stage_error_actions(stage: StageName) -> Vec<String> {
    let mut actions = vec!["Retry this stage".into(), "Skip this stage and continue".into()];
    match stage {
        StageName::Classify => {
            actions.push("Re-import with a different path".into());
            actions.push("Set discipline manually".into());
        }
        StageName::Levels => {
            actions.push("Set levels manually".into());
        }
        StageName::Rooms => {
            actions.push("Re-classify sheets and retry".into());
        }
        StageName::Devices => {
            actions.push("Re-classify sheets and retry".into());
        }
        _ => {}
    }
    actions
}

/// Apply learned rules (from previous answers) before running a stage.
fn apply_rules_for_stage(s: &mut Session, job: &mut GuidedJob, _stage: StageName) -> Result<()> {
    // Apply symbol → device rules as project rules.
    for rule in &mut job.rules {
        if rule.key.starts_with("symbol:") {
            // Set as project rule so the readers use it.
            let parts: Vec<&str> = rule.value.splitn(2, ':').collect();
            if parts.len() == 2 {
                let _ = s.execute(
                    "project.rules.set",
                    &json!({
                        "domain": "custom",
                        "key": &rule.key,
                        "value": &rule.value,
                        "source": "guided_job",
                        "tier": "project_rule",
                        "reason": "symbol rule from the guided job",
                    }),
                );
                rule.auto_applied = rule.auto_applied.saturating_add(1);
            }
        }
        // Words the job adds to a reader's word list (`words:rooms.sleeping`).
        if super::wordrules::is_words_key(&rule.key) {
            let set = s.execute(
                "project.rules.set",
                &json!({
                    "domain": "custom",
                    "key": &rule.key,
                    "value": &rule.value,
                    "source": "guided_job",
                    "tier": "project_rule",
                    "reason": "word list rule from the guided job",
                }),
            );
            if set.is_ok() {
                rule.auto_applied = rule.auto_applied.saturating_add(1);
            }
        }
        // Apply scale overrides.
        if rule.key.starts_with("scale:") {
            let _ = s.execute(
                "project.rules.set",
                &json!({
                    "domain": "custom",
                    "key": &rule.key,
                    "value": &rule.value,
                    "source": "guided_job",
                    "tier": "project_rule",
                    "reason": "scale override from the guided job",
                }),
            );
            rule.auto_applied = rule.auto_applied.saturating_add(1);
        }
    }
    Ok(())
}

// ─── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod model_stats_tests;

#[cfg(test)]
mod ckpt_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "guided_symbols_tests.rs"]
mod symbols_tests;

#[cfg(test)]
#[path = "guided_walltype_tests.rs"]
mod walltype_tests;

#[cfg(test)]
#[path = "guided_wallbuildup_tests.rs"]
mod wallbuildup_tests;

#[cfg(test)]
mod checkpoint_append_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod stage_cache_tests;

/// A tub's waste arm, trap and vent at its drain end, never its middle (Q6757).
#[cfg(test)]
mod tub_drain_tests;

#[cfg(test)]
mod wet_wall_leg_tests;

/// A line a plan of a level draws is inferred there only as each fixture's leg and arm (Q6883).
#[cfg(test)]
mod drawn_line_fill_tests;
