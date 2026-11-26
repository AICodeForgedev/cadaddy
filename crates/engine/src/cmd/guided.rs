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
    elemprops, equipdisc, equipsize, equipsub, exchange, exhaustrisers, exterior, famatrix, fashop, fieldview, file, fillin, finishsched, fixturefit,
    fixturetags, floorasm, floorcheck, floortypes, forms, fpsupervise, gearbuild, gearspace, grids, gridtable, hoistway, identity, inventory,
    jobtemp, keynotes, labelspot, lighting, lightsched, loadcalc, loosesym, manifolds, memstat, mep, mepatoms, modify, mountlist, onelinegear,
    panelsched, perceive, planscale, plumbing, plumbproducts, powerpacks, printcond, printfp, printmep, printset, products, propfill, propuse,
    provenance, reach, readers, recess, requirements, revcurrency, rooms3d, runtidy, schedequip, schedules, scope, sheetanswers, sheetcheck,
    sheetreg, sitegrade, sitereg, sitework, spec_import, spelled, stackfit, stairs, strokesheets, submittals, symbolshape, symtable, throughwall,
    tradeatoms, traderooms, trusslayout, ugcircuit, ugplan, ugsheets, unitmarks, unplacedequip, utilityxfmr, validate, validate_gear,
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

// ─── Command implementations ────────────────────────────────────────────────

/// `job.start {pdfs, goal}` — create and start a guided job.
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
fn cmd_start(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_start_inner(s, p))
}

fn cmd_start_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let pdfs = str_param(p, "pdfs").ok_or_else(|| bad("job.start", "`pdfs` (path) is required"))?;
    let goal_str = p.get("goal").and_then(Value::as_str).unwrap_or("estimate");
    let goal = JobGoal::from_str(goal_str)
        .ok_or_else(|| bad("job.start", format!("unknown goal '{goal_str}' — use cdy, bim, takeoff, estimate, clash or sequence")))?;

    // Check if a job already exists.
    if let Some(existing) = load_job(s)?
        && !existing.is_done()
    {
        // One an error stopped isn't running (Q6600): it says where it stopped and how to go on.
        if let Some(st) = existing.stopped_at() {
            let why: String = st.error.as_deref().unwrap_or("").chars().take(300).collect();
            return Err(bad(
                "job.start",
                format!(
                    "the job in this drawing stopped at {}: {why} — job.status says how to go on from it; another job starts in a new drawing (new)",
                    st.name.label()
                ),
            ));
        }
        let hint = if p.get("auto").and_then(Value::as_bool) == Some(true) && !existing.auto {
            "a job is already running — job.set_mode {auto: true} runs it on unattended (answers given are kept); job.status shows it"
        } else {
            "a job is already running — job.status shows it, job.set_mode {auto: true} runs it on unattended, or start a new drawing"
        };
        return Err(bad("job.start", hint));
    }

    let mut job = GuidedJob::new(pdfs, goal);
    // Left-over pictures of jobs cut off long ago go (Q6433).
    super::jobtemp::sweep_stale(s, &job.id);
    // Interactive unless asked: the job stops at each checkpoint for an answer.
    job.auto = p.get("auto").and_then(Value::as_bool).unwrap_or(false);
    // The sheet-index checkpoint (Q6517): stops for its packet unless told to go on; its page
    // pictures at `sheet_pictures` pixels a sheet inch (false: none).
    job.sheet_check = p.get("sheet_check").and_then(Value::as_bool).unwrap_or(true);
    job.sheet_picture_dpi = match p.get("sheet_pictures") {
        Some(Value::Bool(false)) => 0.0,
        Some(v) => match v.as_f64() {
            Some(d) if d.is_finite() && d > 0.0 => d.clamp(4.0, 150.0),
            _ => return Err(bad("job.start", "sheet_pictures is a number of pixels a sheet inch (4 to 150) or false")),
        },
        None => super::sheetcheck::DEFAULT_DPI,
    };
    // The answers channel (Q6836): the bar under which a sheet reading is asked about, and an
    // earlier job's answers to carry to this revision of the set.
    job.confidence_bar = match p.get("confidence_bar") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64() {
            Some(b) if b.is_finite() && (0.0..=1.0).contains(&b) => Some(b),
            _ => return Err(bad("job.start", "confidence_bar is a number from 0 (never ask) to 1 (ask on any flag)")),
        },
    };
    if let Some(from) = p.get("answers_from") {
        let path = from
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| bad("job.start", "answers_from is the path of an earlier job's drawing (.cdy) or job state (.json)"))?;
        job.carry_in = super::sheetanswers::read_earlier(path).map_err(|e| bad("job.start", e))?;
        job.carry_from = path.to_string();
    }
    job.submittals = match p.get("submittals") {
        Some(Value::String(one)) if !one.trim().is_empty() => vec![one.trim().to_string()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).take(64).collect(),
        _ => Vec::new(),
    };
    // `specs: false` (or "none"): the job goes on without one, as answering "none" does.
    job.specs_declined = matches!(p.get("specs"), Some(Value::Bool(false)))
        || p.get("specs").and_then(Value::as_str).is_some_and(|t| t.trim().eq_ignore_ascii_case("none"));
    job.specs = match p.get("specs") {
        _ if job.specs_declined => Vec::new(),
        Some(Value::String(one)) if !one.trim().is_empty() => vec![one.trim().to_string()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).take(64).collect(),
        _ => Vec::new(),
    };
    job.cost_db = p.get("cost_db").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    // The checkpoint: a path, false (none), else the default in the temporary folder.
    job.checkpoint = match p.get("checkpoint") {
        Some(Value::Bool(false)) => None,
        Some(Value::String(path)) if !path.trim().is_empty() => {
            let path = path.trim().to_string();
            // The caller's own drawing (or any file that isn't a job's checkpoint) is never
            // written over or removed.
            if std::path::Path::new(&path).exists() && !is_job_checkpoint(&path) {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} is an existing file that is not a job checkpoint: the job would write over it. Give a new path (or a job's checkpoint to resume)"
                    ),
                ));
            }
            job.checkpoint_given = true;
            Some(path)
        }
        _ => default_checkpoint(&job.id),
    };
    job.prints_files = print_files(pdfs);
    job.prints_stamp = prints_stamp(&job.prints_files);
    // A job of these prints cut off before it finished goes on from its last stage: the same
    // prints by content, wherever they are now (`resume: "any"`: whatever they are).
    let any = match p.get("resume") {
        None | Some(Value::Null | Value::Bool(true)) => Some(false),
        Some(Value::Bool(false)) => None,
        Some(Value::String(v)) if v.trim().eq_ignore_ascii_case("any") => Some(true),
        Some(other) => return Err(bad("job.start", format!("resume is true, false or \"any\", not {other}"))),
    };
    let refresh = parse_refresh(p)?;
    // A checkpoint whose drawing another build read: the job starts again from the prints.
    let mut started_over: Option<Value> = None;
    if let Some(status) = resume_job(any, &mut job, pdfs, refresh, s, &mut started_over)? {
        return Ok(status);
    }
    let units_note = prints_units(s)?;
    if let Some(n) = &units_note {
        s.echo(format!("job: {n}"));
    }
    job.audit("job_start", "pipeline", None, None, Some(json!({"pdfs": pdfs, "goal": goal_str, "auto": job.auto, "units_note": units_note})));
    // The project the prints belong to: asked for its latest documents before they are read.
    super::docsource::attach(s, &mut job);

    // Run the pipeline until it pauses or finishes.
    advance_pipeline(s, &mut job)?;
    save_job(s, &job)?;

    let stats = model_stats_from_session(s);
    let mut status = job_status_value(&job, stats.as_ref());
    add_inconsistencies(s, &job, &mut status);
    if let Some(n) = units_note {
        status["units_note"] = json!(n);
    }
    if let Some(r) = started_over {
        status["resumed"] = json!(false);
        if let Some(n) = r.get("why").and_then(Value::as_str) {
            status["resume_note"] = json!(format!("the checkpoint {n}: the job started again from the prints, keeping its answers"));
        }
        status["refreshed"] = r;
    }
    Ok(status)
}

/// Resume a job from its checkpoint when asked to: the stages it holds kept, the refreshed ones run again, and its status said (a step of [`cmd_start_inner`]).
fn resume_job(
    any: Option<bool>,
    job: &mut GuidedJob,
    pdfs: &str,
    refresh: Refresh,
    s: &mut Session,
    started_over: &mut Option<Value>,
) -> Result<Option<Value>> {
    if let Some(any) = any
        && let Some(path) = job.checkpoint.clone()
        && let Some(mut saved) = read_checkpoint(&path, &job.goal)
    {
        let check = check_prints(&saved, pdfs, &job.prints_files);
        let note = match &check {
            PrintsCheck::Same { moved: false } => None,
            PrintsCheck::Same { moved: true } => {
                Some(format!("the prints moved from {} to {pdfs} (the same files, content and all)", saved.pdfs_path))
            }
            PrintsCheck::Differs(diff) if any => Some(format!("resumed with other prints, as asked (resume: \"any\"): {}", diff.join("; "))),
            PrintsCheck::Unchecked { why, missing } if any => Some(format!(
                "resumed unchecked, as asked (resume: \"any\"): {why}{}",
                if missing.is_empty() { "; every sheet file it read is here".to_string() } else { format!("; not here: {}", missing.join(", ")) }
            )),
            PrintsCheck::Differs(diff) => {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} was made from other prints: {}. resume: false starts the job over (writing over the checkpoint); resume: \"any\" goes on from it anyway",
                        diff.join("; ")
                    ),
                ));
            }
            PrintsCheck::Unchecked { why, missing } => {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} can't be matched to these prints: {why}{}. resume: \"any\" goes on from it anyway (its prints taken to be these); resume: false starts the job over (writing over the checkpoint)",
                        if missing.is_empty() { String::new() } else { format!("; sheet files it read that aren't here: {}", missing.join(", ")) }
                    ),
                ));
            }
        };
        let other = other_build_stages(&saved);
        let from = refresh_from(&saved, refresh);
        let why = |from: StageName| match refresh {
            Refresh::From(_) => format!("runs again from {} on, as asked (refresh: \"{}\")", from.label(), from.label()),
            _ => format!(
                "holds stages another build read ({}; this build is {}): they run again, from {} on",
                labels(&other).join(", "),
                source_stamp(),
                from.label()
            ),
        };
        if let Some(from) = from.filter(|f| refresh_starts_over(*f)) {
            // Its drawing is that build's reading of the plans too: this build reads the prints
            // again, as a whole job does, and the answers carry over.
            let why = why(from);
            carry_into(job, &saved);
            let line = format!(
                "job: the checkpoint {path} {why}: the job starts again from the prints, keeping its answers (writing over the checkpoint){}",
                note.as_deref().map_or_else(String::new, |n| format!("; {n}"))
            );
            let data = json!({"step": "refreshed", "checkpoint": path, "from": from.label(), "other_build": labels(&other), "note": note});
            report_progress(s, data, &line);
            s.echo(line);
            job.audit("job_refreshed", "pipeline", None, Some(from), Some(json!({"checkpoint": path, "other_build": labels(&other), "why": why})));
            *started_over = Some(json!({"from": from.label(), "other_build": labels(&other), "started_over": true, "why": why, "prints_note": note}));
        } else {
            let (d, seed) = checkpoint_drawing(&path)?;
            *s.doc_mut()? = d;
            let held = seed.and_then(|seed| super::file::CdySaved::new(&path, std::sync::Arc::new(seed)));
            s.state_mut()?.job_checkpoint = held;
            // The print set's project lives in the session, not the drawing.
            s.execute("printset.open", &json!({"path": pdfs}))?;
            for st in saved.stages.iter_mut().filter(|st| st.status == StageStatus::Running) {
                st.status = StageStatus::Pending;
            }
            let moved_from = (saved.pdfs_path != pdfs).then(|| saved.pdfs_path.clone());
            // From here the job's prints are these: the rest of it reads them, and the next resume
            // checks against them.
            saved.pdfs_path = pdfs.to_string();
            saved.prints_files = job.prints_files.clone();
            saved.prints_stamp = job.prints_stamp.clone();
            saved.checkpoint = Some(path.clone());
            saved.checkpoint_given = job.checkpoint_given;
            saved.auto = job.auto;
            if !job.submittals.is_empty() {
                // The same submittal files somewhere else keep what was read from them.
                let same_files = saved.submittals.len() == job.submittals.len()
                    && saved.submittals.iter().zip(&job.submittals).all(|(a, b)| path_leaf(a) == path_leaf(b));
                if !same_files {
                    saved.submittal_types.clear();
                    saved.luminaire_types.clear();
                    saved.wall_luminaire_types.clear();
                }
                saved.submittals = job.submittals.clone();
            } else if let Some(gone) = saved.submittals.iter().find(|p| !std::path::Path::new(p).exists()) {
                s.echo(format!("job: the checkpoint's submittals ({gone}) aren't on this machine: job.start {{submittals}} gives them"));
            }
            // The specifications: given now, else looked for when the checkpoint is from before the
            // search or what it found isn't on this machine (the build reads them; past classify,
            // none found is a finding, not a question).
            if !job.specs.is_empty() {
                saved.specs = job.specs.clone();
            }
            if job.specs_declined {
                saved.specs = Vec::new();
                saved.specs_declined = true;
            }
            let again = saved.specs_found.as_ref().is_none_or(|f| f.is_empty() || f.iter().any(|p| !std::path::Path::new(p).exists()));
            let built = saved.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done);
            if !built && !saved.specs_declined && (again || !job.specs.is_empty()) {
                look_for_specs(s, &mut saved, false);
            }
            // Stages another build read run again (with the ones after them); any kept is said.
            let mut refreshed = None;
            let mut notes: Vec<String> = note.iter().cloned().collect();
            if let Some(from) = from {
                let why = why(from);
                let reset = rerun_from_stage(s, &mut saved, from, &json!({"refresh": why}), None)?;
                let names: Vec<&str> = reset.iter().map(|(n, _)| n.label()).collect();
                notes.push(format!("the checkpoint {why}"));
                refreshed = Some(json!({"from": from.label(), "stages": names, "other_build": labels(&other), "started_over": false, "why": why}));
            }
            let kept: Vec<StageName> = other.iter().copied().filter(|n| from.is_none_or(|f| *n < f)).collect();
            if let Some(first) = kept.first() {
                let what = format!("{} stage(s) kept from a checkpoint another build read: {}", kept.len(), labels(&kept).join(", "));
                notes.push(format!("{what} (refresh: \"stale\" reads them again)"));
                saved.add_finding(
                *first,
                &what,
                &format!(
                    "what they read is that build's reading of the prints, not this build's ({}): a measure of this build reads them again (job.start {{refresh: \"stale\"}})",
                    source_stamp()
                ),
                2,
                vec!["Resume with refresh: \"stale\" (the default) to read them again".into()],
                None,
                false,
            );
            }
            let note = (!notes.is_empty()).then(|| notes.join("; "));
            let done: Vec<&str> = saved.stages.iter().filter(|st| st.status == StageStatus::Done).map(|st| st.name.label()).collect();
            let line = format!(
                "job: resumed from {path} ({} stage(s) done: {}){}",
                done.len(),
                done.join(", "),
                note.as_deref().map_or_else(String::new, |n| format!("; {n}"))
            );
            let data = json!({"step": "resumed", "checkpoint": path, "stages_done": done, "prints_moved_from": moved_from, "note": note});
            report_progress(s, data, &line);
            s.echo(line);
            saved.audit("job_resumed", "pipeline", None, None, Some(json!({"checkpoint": path, "prints_moved_from": moved_from, "note": note})));
            // The project's latest documents are asked for before the job goes on (Q6618).
            super::docsource::attach(s, &mut saved);
            super::docsource::ask_on_resume(s, &mut saved);
            advance_pipeline(s, &mut saved)?;
            save_job(s, &saved)?;
            let stats = model_stats_from_session(s);
            let mut status = job_status_value(&saved, stats.as_ref());
            add_inconsistencies(s, &saved, &mut status);
            status["resumed"] = json!(true);
            status["prints_check"] = json!(match check {
                PrintsCheck::Same { .. } => "same",
                PrintsCheck::Differs(_) => "differs",
                PrintsCheck::Unchecked { .. } => "unchecked",
            });
            if let Some(from) = moved_from {
                status["prints_moved_from"] = json!(from);
            }
            if let Some(n) = note {
                status["resume_note"] = json!(n);
            }
            if let Some(r) = refreshed {
                status["refreshed"] = r;
            }
            return Ok(Some(status));
        }
    }
    Ok(None)
}

/// The job's drawing in the prints' units. The sheets are read in inches and every reader's
/// reach is in sheet inches, so a drawing in other units (a metric one: mm) built a model 25.4
/// times too small, with no rooms (soak S5-001). An empty drawing takes the prints' units (the
/// model, rooms and takeoff are in feet and inches either way); one with work in it is refused,
/// so nothing is built at the wrong size.
fn prints_units(s: &mut Session) -> Result<Option<String>> {
    let d = s.doc()?;
    let per_inch = super::perceive::units_per_inch(d);
    if (per_inch - 1.0).abs() < 1e-9 {
        return Ok(None);
    }
    let units = match d.header.i64("INSUNITS", 0) {
        2 => "feet",
        5 => "centimetres",
        6 => "metres",
        _ => "millimetres",
    };
    if !d.model.is_empty() {
        return Err(bad(
            "job.start",
            format!(
                "this drawing is in {units} and has work in it: the job reads the prints in inches and would build the model at the wrong size. Start the job in a new imperial drawing (new_drawing), or in an empty one"
            ),
        ));
    }
    let h = &mut s.doc_mut()?.header;
    h.set_i64("INSUNITS", 1);
    h.set_i64("MEASUREMENT", 0);
    Ok(Some(format!(
        "the drawing was in {units} and empty: it now uses inches, the prints' units, so the model, rooms and takeoff come out at full size"
    )))
}

/// `job.next` — return the next question, or "done".
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
fn cmd_next(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_next_inner(s, p))
}

fn cmd_next_inner(s: &mut Session, _p: &Value) -> Result<Value> {
    let mut job = load_job(s)?.ok_or_else(|| bad("job.next", "no job running — call job.start first"))?;

    // Answers given with `rerun: false`: their stages run again now, once.
    let mut rerun = Vec::new();
    if let Some(from) = job.rerun_held.take() {
        let reset = rerun_from_stage(s, &mut job, from, &json!("held answers"), None)?;
        advance_pipeline(s, &mut job)?;
        save_job(s, &job)?;
        rerun = reset;
    }
    // Try to advance if no questions pending (a job an error stopped stays stopped: nothing
    // runs until a correction or an answer runs its stage again).
    if job.next_question().is_none() && !job.is_done() && job.stopped_at().is_none() {
        advance_pipeline(s, &mut job)?;
        save_job(s, &job)?;
    }
    let changed = rerun_changes(&job, &rerun);
    let rerun_value = (!rerun.is_empty()).then(|| json!({"stages": rerun.iter().map(|(n, _)| n.label()).collect::<Vec<_>>(), "changed": changed}));
    let mut out = cmd_next_value(s, &job);
    if let (Some(r), Some(o)) = (rerun_value, out.as_object_mut()) {
        o.insert("rerun".into(), r);
    }
    Ok(out)
}

/// What a job an error stopped says (Q6600), in `job.next`, `job.answer` and `job.status`: it
/// has ended at that stage, with the error and how to go on. Terminal: a client that asks again
/// gets the same answer, never `waiting` (no stage runs, no question is open), and never `done`
/// (nothing after the stage was built: Q6382).
pub fn stopped_value(job: &GuidedJob) -> Option<Value> {
    let st = job.stopped_at()?;
    let message = st.error.clone().unwrap_or_default();
    // How to go on: the actions of the stage's blocking findings, else the stage's own.
    let mut actions: Vec<String> = Vec::new();
    for f in job.findings.iter().filter(|f| f.stage == st.name && f.blocking) {
        for a in &f.actions {
            if !actions.contains(a) {
                actions.push(a.clone());
            }
        }
    }
    if actions.is_empty() {
        actions = stage_error_actions(st.name);
    }
    Some(json!({
        "stage": st.name.label(),
        "message": message,
        "terminal": true,
        "how_to_go_on": actions,
        "note": "the job stopped here and runs no further on its own: job.next answers the same until a correction or an answer runs the stage again",
    }))
}

/// What `job.next` says: the next question, done, stopped by an error, or waiting.
fn cmd_next_value(s: &mut Session, job: &GuidedJob) -> Value {
    if let Some(stopped) = stopped_value(job) {
        return json!({
            "done": false,
            "waiting": false,
            "status": "error",
            "progress": job.progress(),
            "stage": stopped["stage"],
            // The message, as the error of a stage was said before (Q6382).
            "error": stopped["message"],
            "stopped": stopped,
        });
    }
    match job.next_question() {
        Some(q) => json!({
            "question": question_value(job, q),
            "progress": job.progress(),
            "stage": job.current_stage().map(|s| s.name.label()),
            "answers": answers_value(job),
        }),
        None if job.is_done() => {
            let stats = model_stats_from_session(s);
            json!({
                "done": true,
                "progress": 1.0,
                "summary": job_summary(s, job, stats.as_ref()),
            })
        }
        // A stage still running (another caller's job.next, a job run off the UI thread).
        None => json!({
            "waiting": true,
            "progress": job.progress(),
            "stage": job.current_stage().map(|s| s.name.label()),
            "status": job.current_stage().map(|s| format!("{:?}", s.status)),
        }),
    }
}

/// Most answers one `job.answer` takes.
const MAX_ANSWERS_PER_CALL: usize = 500;

/// `job.answer {id, answer} | {answers: [{id, answer}…]}` — answer one question or many. Each
/// answer stands alone: one whose question is gone (merged, or not asked again after a re-run)
/// is a warning and the others are kept and saved. The stages the answers change run again
/// once, from the first of them (`rerun: false` holds that until the next answer or job.next).
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
fn cmd_answer(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_answer_inner(s, p))
}

fn cmd_answer_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let mut items: Vec<(String, Value)> = Vec::new();
    match p.get("answers") {
        Some(Value::Array(list)) => {
            if list.len() > MAX_ANSWERS_PER_CALL {
                return Err(bad("job.answer", format!("at most {MAX_ANSWERS_PER_CALL} answers per call ({} given)", list.len())));
            }
            for (i, a) in list.iter().enumerate() {
                let id = a.get("id").and_then(Value::as_str).map(str::trim).unwrap_or("");
                items.push((if id.is_empty() { format!("#{i}") } else { id.to_string() }, a.get("answer").cloned().unwrap_or(Value::Null)));
            }
            if items.is_empty() {
                return Err(bad("job.answer", "`answers` is empty — give [{id, answer}…]"));
            }
        }
        Some(_) => return Err(bad("job.answer", "`answers` must be a list of {id, answer}")),
        None => {
            let qid = str_param(p, "id").ok_or_else(|| bad("job.answer", "`id` (question id from job.next, e.g. Q-rooms-12) is required"))?;
            let answer = p.get("answer").cloned().unwrap_or(Value::Null);
            if answer.is_null() {
                return Err(bad("job.answer", "`answer` is required"));
            }
            items.push((qid.to_string(), answer));
        }
    }
    let batch = p.get("answers").is_some();
    let run_now = p.get("rerun").and_then(Value::as_bool).unwrap_or(true);
    // Who gives the answers (Q6836): kept with each one (and each sheet correction).
    let by = super::sheetanswers::answer_by(p).map_err(|e| bad("job.answer", e))?;

    let mut job = load_job(s)?.ok_or_else(|| bad("job.answer", "no job running"))?;

    let mut applied: Vec<Applied> = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();
    for (qid, answer) in items {
        match apply_answer(&mut job, &qid, answer, &by) {
            Ok(a) => applied.push(a),
            Err(w) => warnings.push(json!({"id": qid, "warning": w})),
        }
    }
    // Not one answer taken because of an unknown question or an answer that doesn't fit: an
    // error, the job as it was. (A question no longer open — an earlier answer's re-run dropped
    // it — stays a warning: a script's later lines still run.)
    let fatal: Vec<&str> = warnings.iter().filter_map(|w| w["warning"].as_str()).filter(|t| !t.contains("is no longer open")).collect();
    if applied.is_empty() && !fatal.is_empty() {
        return Err(bad("job.answer", fatal.join("; ")));
    }
    // A pull request's answer (Q6618): the pulled manifest imported, only what it changed re-run.
    let mut reopened = Vec::new();
    for a in applied.iter_mut().filter(|a| super::docsource::is_pull_question(&a.question)) {
        let taken = super::docsource::take_answer(s, &mut job, &a.question)?;
        if taken.prints_changed {
            job.prints_files = print_files(&job.pdfs_path);
            job.prints_stamp = prints_stamp(&job.prints_files);
        }
        if taken.reopen {
            reopened.push(a.qid.clone());
            warnings.push(json!({"id": a.qid, "warning": taken.effect.clone()}));
        }
        a.rerun_from = taken.rerun_from;
        a.effect = taken.effect;
    }
    for qid in &reopened {
        if let Some(q) = find_question(&job, qid).and_then(|loc| question_mut(&mut job, loc)) {
            q.answer = None;
            q.answered_by = None;
            q.answered_at = None;
        }
        if let Some(w) = job.worklist.iter_mut().find(|w| w.id == *qid) {
            w.status = "pending".into();
            w.resolution = None;
        }
    }
    applied.retain(|a| !reopened.contains(&a.qid));

    // The answers' re-runs (and one held by an earlier `rerun: false`), as one.
    let wanted = applied.iter().filter_map(|a| a.rerun_from).chain(job.rerun_held).min();
    let mut reset = Vec::new();
    let mut held = None;
    match wanted {
        Some(from) if run_now => {
            job.rerun_held = None;
            let reasons: Vec<&str> = applied.iter().filter(|a| a.rerun_from.is_some()).map(|a| a.effect.as_str()).collect();
            let first = applied.iter().find(|a| a.rerun_from == Some(from)).map(|a| a.qid.clone());
            reset = rerun_from_stage(s, &mut job, from, &json!(reasons.join("; ")), first.as_deref())?;
        }
        Some(from) => {
            // Held: the stage runs when the answers are all in.
            let ran = job.stages.iter().any(|st| st.name >= from && !matches!(st.status, StageStatus::Skipped | StageStatus::Pending));
            if ran {
                job.rerun_held = Some(from);
                held = Some(from);
            }
        }
        None => {}
    }
    // A stage whose questions are all answered is done.
    let touched: BTreeSet<StageName> = applied.iter().filter_map(|a| a.stage).collect();
    for sn in touched {
        if let Some(st) = job.stage_mut(sn)
            && st.status == StageStatus::Paused
            && st.unanswered().is_empty()
        {
            st.status = StageStatus::Done;
            job.audit("stage_done", "pipeline", None, Some(sn), None);
        }
    }
    // A held re-run waits: the stages after it would only run again.
    if held.is_none() {
        advance_pipeline(s, &mut job)?;
    }

    let changed = rerun_changes(&job, &reset);
    // Read again and still nothing: the reader misses what the answer says is there.
    for a in &applied {
        if a.question.answer.as_ref().and_then(Value::as_str).is_some_and(|t| t.starts_with("There should be"))
            && let Some(sn) = a.stage
            && reset.iter().any(|(n, _)| *n == sn)
            && !changed.iter().any(|c| c["stage"] == sn.label())
        {
            job.add_finding(
                sn,
                &format!("{}: read again after your answer and still nothing found", sn.label()),
                "The answer says the sheets have them; the reader doesn't find them on this set",
                5,
                vec!["Look at the sheets named in the question".into()],
                a.question.evidence.clone(),
                false,
            );
        }
    }
    // Level names and confirmations reach a model already built.
    let mut level_changes = Vec::new();
    if applied.iter().any(|a| a.stage == Some(StageName::Levels))
        && job.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done)
        && !reset.iter().any(|(n, _)| *n == StageName::BimBuild)
    {
        level_changes = apply_level_answers(s, &job);
    }
    sync_worklist(&mut job);
    save_job(s, &job)?;

    let rerun: Vec<&str> = reset.iter().map(|(n, _)| n.label()).collect();
    let applies_to = wanted.filter(|_| reset.is_empty() && held.is_none()).map(StageName::label);
    let ids: Vec<&str> = applied.iter().map(|a| a.qid.as_str()).collect();
    let answered = match (batch, ids.as_slice()) {
        (false, [one]) => json!(one),
        (false, _) => Value::Null,
        _ => json!(ids),
    };
    let mut out = match job.next_question() {
        Some(q) => json!({
            "answered": answered,
            "next": question_value(&job, q),
            "progress": job.progress(),
        }),
        None if job.is_done() => {
            let stats = model_stats_from_session(s);
            json!({
                "answered": answered,
                "done": true,
                "progress": 1.0,
                "summary": job_summary(s, &job, stats.as_ref()),
            })
        }
        None => match stopped_value(&job) {
            // The answer's re-run ended on an error: the job stopped there (Q6600).
            Some(stopped) => json!({
                "answered": answered,
                "done": false,
                "status": "error",
                "progress": job.progress(),
                "stage": stopped["stage"],
                "error": stopped["message"],
                "stopped": stopped,
            }),
            None => json!({
                "answered": answered,
                "progress": job.progress(),
                "stage": job.current_stage().map(|s| s.name.label()),
            }),
        },
    };
    let effects: Vec<&str> = applied.iter().map(|a| a.effect.as_str()).collect();
    out["effect"] = match (batch, effects.as_slice()) {
        (false, [one]) => json!(one),
        (false, []) => json!(""),
        _ => json!(applied.iter().map(|a| json!({"id": a.qid, "effect": a.effect})).collect::<Vec<_>>()),
    };
    out["rerun"] = json!(rerun);
    out["changed"] = json!(changed);
    if let Some(stage) = applies_to {
        out["applies_to"] = json!(stage);
    }
    if let Some(from) = held {
        out["rerun_held"] = json!({
            "from": from.label(),
            "note": "held (rerun: false): it runs once on the next job.answer or job.next",
        });
    }
    if !level_changes.is_empty() {
        out["levels_changed"] = json!(level_changes);
    }
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    out["answers"] = answers_value(&job);
    Ok(out)
}

/// `job.set_mode {auto}` — switch a job between interactive and unattended. Answers already
/// given are kept; going to auto takes the defaults of the open questions and runs on.
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
fn cmd_set_mode(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_set_mode_inner(s, p))
}

fn cmd_set_mode_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let auto = p.get("auto").and_then(Value::as_bool).ok_or_else(|| bad("job.set_mode", "`auto` (true or false) is required"))?;
    let mut job = load_job(s)?.ok_or_else(|| bad("job.set_mode", "no job running — job.start {pdfs, auto: true} starts one unattended"))?;
    let was = job.auto;
    job.auto = auto;
    job.audit("set_mode", "agent", None, None, Some(json!({"auto": auto, "was": was})));
    let mut reset = Vec::new();
    if auto && !job.is_done() {
        // A held re-run runs first: the defaults go to the questions it asks.
        if let Some(from) = job.rerun_held.take() {
            reset = rerun_from_stage(s, &mut job, from, &json!("held answers"), None)?;
        }
        advance_pipeline(s, &mut job)?;
    }
    save_job(s, &job)?;
    let stats = model_stats_from_session(s);
    let mut status = job_status_value(&job, stats.as_ref());
    add_inconsistencies(s, &job, &mut status);
    status["mode"] = json!({"from": if was { "auto" } else { "interactive" }, "to": if auto { "auto" } else { "interactive" }});
    if !reset.is_empty() {
        status["rerun"] = json!(reset.iter().map(|(n, _)| n.label()).collect::<Vec<_>>());
    }
    Ok(status)
}

/// ISO 8601 timestamp (UTC).
pub(crate) fn now_iso() -> String {
    // Use web-time for wasm compat.
    let epoch = web_time::SystemTime::now().duration_since(web_time::SystemTime::UNIX_EPOCH).unwrap_or_default();
    let secs = epoch.as_secs();
    // Simple ISO format without pulling in chrono.
    let days = secs / 86400;
    let rem = secs % 86400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let sec = rem % 60;
    // Approximate date from days since epoch.
    let (y, mo, d) = days_to_ymd(days);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{sec:02}Z")
}

/// Convert days since Unix epoch to (year, month, day).
pub fn days_to_ymd(days: u64) -> (u64, u64, u64) {
    // Civil calendar from days: Algorithms from Howard Hinnant.
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64 + era * 400) as u64;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// `job.sheets.set {"<number>": {type?, level?, title?, discipline?, scale?, plan_view?,
/// not_built?, tables?}}` (or `{sheets: {...}}`) — correct the job's reading of many sheets in one
/// call (Q6517): the sheet-index checkpoint's answer. Each correction is a learned rule over the
/// readers; the levels stage on runs again (the sheets imported again when they already were).
fn cmd_sheets_set(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_sheets_set_inner(s, p))
}

fn cmd_sheets_set_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let mut job = load_job(s)?.ok_or_else(|| bad("job.sheets.set", "no job running"))?;
    let given = match p.get("sheets") {
        Some(v) => v.clone(),
        None => {
            let mut o = p.as_object().cloned().unwrap_or_default();
            o.remove("rerun");
            o.remove("by");
            Value::Object(o)
        }
    };
    let by = super::sheetanswers::answer_by(p).map_err(|e| bad("job.sheets.set", e))?;
    let corrections = super::sheetcheck::parse_corrections(&job, &given).map_err(|e| bad("job.sheets.set", e))?;
    // The checkpoint's question takes them as its answer (asked again when it was answered).
    let qid = job.stages.iter().flat_map(|st| st.questions.iter()).find(|q| is_sheet_index_question(q)).map(|q| q.id.clone());
    if let Some(qid) = qid {
        let mut params = json!({"id": qid, "answer": given, "by": by});
        if let Some(r) = p.get("rerun") {
            params["rerun"] = r.clone();
        }
        return cmd_answer_inner(s, &params);
    }
    // A job whose classify ran before the checkpoint: the corrections all the same.
    if job.index.is_none() {
        return Err(bad("job.sheets.set", "the job has not read its sheet index yet (classify runs first)"));
    }
    let effect = super::sheetcheck::learn(&mut job, corrections, "job.sheets.set", &by);
    if job.sheets_loaded {
        job.reimport = true;
    }
    let reset = rerun_from_stage(s, &mut job, StageName::Levels, &json!(effect), None)?;
    advance_pipeline(s, &mut job)?;
    sync_worklist(&mut job);
    save_job(s, &job)?;
    let changed = rerun_changes(&job, &reset);
    let mut out = cmd_next_value(s, &job);
    out["effect"] = json!(effect);
    out["rerun"] = json!(reset.iter().map(|(n, _)| n.label()).collect::<Vec<_>>());
    out["changed"] = json!(changed);
    Ok(out)
}

/// `job.questions` — every question the job asked, open first, each with its picture (Q6836).
fn cmd_questions(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.questions", "no job running"))?;
    Ok(super::sheetanswers::questions(&job, p.get("all").and_then(Value::as_bool).unwrap_or(false)))
}

/// `job.sheets.review {sheet}` — everything the job read on one sheet (Q6836).
fn cmd_sheets_review(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.sheets.review", "no job running"))?;
    let sheet = str_param(p, "sheet").ok_or_else(|| bad("job.sheets.review", "`sheet` (a sheet number of the set's index) is required"))?;
    if job.index.is_none() {
        return Err(bad("job.sheets.review", "the job has not read its sheet index yet (classify runs first)"));
    }
    super::sheetanswers::review(&job, sheet).map_err(|e| bad("job.sheets.review", e))
}

/// `job.worklist` — the unified worklist of questions, findings, and actions (MUST 5 REFRAME).
fn cmd_worklist(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.worklist", "no job running"))?;
    let status_filter = p.get("status").and_then(Value::as_str);
    let stage_filter = p.get("stage").and_then(Value::as_str);

    let items: Vec<Value> = job
        .worklist
        .iter()
        .filter(|w| status_filter.is_none_or(|sf| w.status == sf))
        .filter(|w| stage_filter.is_none_or(|sf| w.stage.label() == sf))
        .map(|w| {
            json!({
                "id": w.id,
                "kind": w.kind,
                "stage": w.stage.label(),
                "summary": w.summary,
                "status": w.status,
                "choices": w.choices,
                "evidence": w.evidence,
                "resolution": w.resolution,
                "has_undo": w.undo_delta.is_some(),
                // A finding newer documents could answer: the request to check the source (Q6618).
                "check_source": job.findings.iter().find(|f| f.id == w.id).and_then(|f| f.check_source.clone()),
            })
        })
        .collect();

    let pending = job.worklist.iter().filter(|w| w.status == "pending").count();
    let resolved = job.worklist.iter().filter(|w| w.status == "resolved").count();
    let total = job.worklist.len();

    Ok(json!({
        "items": items,
        "total": total,
        "pending": pending,
        "resolved": resolved,
    }))
}

/// `job.undo {id}` — undo a resolved worklist item if it has a delta (MUST 5 REFRAME).
fn cmd_undo(s: &mut Session, p: &Value) -> Result<Value> {
    let wid = str_param(p, "id").ok_or_else(|| bad("job.undo", "`id` (worklist item id) is required"))?;

    let mut job = load_job(s)?.ok_or_else(|| bad("job.undo", "no job running"))?;

    let wi = job.worklist.iter_mut().find(|w| w.id == *wid).ok_or_else(|| bad("job.undo", format!("worklist item '{wid}' not found")))?;

    if wi.status != "resolved" {
        return Err(bad("job.undo", format!("item '{wid}' is not resolved (status: {})", wi.status)));
    }

    if let Some(delta) = wi.undo_delta.take() {
        // Execute the undo command.
        if let Some(cmd) = delta.get("command").and_then(Value::as_str) {
            let params = delta.get("params").cloned().unwrap_or(json!({}));
            s.execute(cmd, &params)?;
        }
    }

    wi.status = "pending".into();
    wi.resolution = None;
    job.audit("undo", "agent", Some(wid), None, None);

    save_job(s, &job)?;
    Ok(json!({"undone": wid}))
}

// ─── Command specs ──────────────────────────────────────────────────────────

pub fn specs() -> Vec<CommandSpec> {
    vec![
        // From the menu (no parameters) the app opens its Job panel's start form (Q6266).
        CommandSpec::new("job.start", "Start Guided Job", cmd_start).long()
            .menu(&["Tools", "Guided Job", "Start Job..."])
            .files()
            .params("{pdfs: path (folder of PDFs or DWGs), goal?: \"cdy\"|\"bim\"|\"takeoff\"|\"estimate\" (default)|\"clash\"|\"sequence\" (clash, then the construction sequence), auto?: bool (default false: the job stops at each checkpoint — a low-confidence reading, a count to confirm, a spot check — until job.answer; true: every question with a default takes it and the job runs to the end, except a stage that found nothing where it should, a plan whose scale nothing gives (no note, no dimension strings, no plan of its floor that prints its scale and has its outline) and a level too small to be a building (under the rules data's smallest footprint or wall length), which are always asked), resume?: true | false | \"any\" (default true: a job of the same goal cut off before it finished goes on from its checkpoint when its prints are these by content — names, sizes, contents; another folder or machine is fine, the job's print path is remapped and the result says prints_moved_from; other prints are refused naming the files that differ; \"any\": goes on from it whatever the prints, saying how they differ; false: starts over, writing over the checkpoint), refresh?: \"stale\" (default) | \"none\" | a stage (what a resumed job does with the stages its checkpoint holds: \"stale\" runs again, from the first of them on, every stage another build read (each stage records the build that ran it; a checkpoint from before that counts as another build), so a rebuild from a checkpoint reads the prints as a whole job of this build does; from the rooms stage or before, the job starts again from the prints, keeping its answers; \"none\" keeps them all, said in resume_note and a finding; a stage name runs again from it on), submittals?: path | [path] (submittal PDFs, or folders of them: the types they give products for are device types on the electrical sheets, and after the build each device, fixture and equipment element gets its type's product — maker, catalog number, dimming — with the submittal page as the source), specs?: path | [path] | false (specification section PDFs, a project manual, or folders of them; default: the job looks in the prints folder, the folders beside it and beside the submittals' for a folder or file named like a specification or project manual, else a PDF whose pages carry CSI section headers (as SECTION 26 05 19), and says where; none found: it asks at classify for the path or \"none\" (auto mode: goes on with a high finding); false or \"none\": on without one (a high finding); the build reads Divisions 22, 23, 26, 27 and 28: each element's product record — the section's makers, rating, configuration, colour, features — with section and page as the source; job.report's specifications lists the sections read), cost_db?: path (the company's cost DB as .csv or .json — item, size, unit, material_unit, labor_unit, labor in DOLLARS, `# manpower_rate:` — a private file: value engineering prices both ways from it and writes the rows the job needs beside the drawing), checkpoint?: path | false (the job's drawing, saved after each stage; default a .cdy in the temporary folder, removed when the job is done; a path you give stays, with the finished model, and must be new or a job's checkpoint: an existing drawing is refused, never written over), sheet_check?: bool (default true: right after classify the job writes its reading of every sheet — type, level, discipline, scale and its source, the views with their rectangles, the tables read, a picture of each page and a contact sheet — as one packet, sheet-index.json, with the flags it raises itself, and stops at that checkpoint question for \"Correct\" or one object of corrections as job.sheets.set takes; false: it goes on, and job.report lists every flag as built on an unchecked reading, as auto mode does), sheet_pictures?: pixels a sheet inch (default 40) | false (no page pictures), confidence_bar?: 0..1 (Q6836: a sheet reading less sure than this — each flag the checkpoint raises weighs against it, rule data sheetanswers.json — makes the checkpoint always asked, in auto mode too, with the low readings' pictures; 0: never; default the rule data's), answers_from?: path (an earlier job's drawing .cdy — its checkpoint or finished model — or job state .json: its sheet answers carry to this set's sheets of the same number, title and discipline as read, those tied to places on the page only on paper of the same size; classify's result says what carried and what didn't and why)} → {job_id, goal, progress, done, current_stage, stages: [{stage, status, questions, unanswered, elapsed_ms?}], elapsed_ms, open_questions, rules_learned, answers: {mode, automatic, by_you, open, note}, question?: the question the job waits on, resumed?, resume_note?, refreshed?: {from, stages?, other_build, started_over, why}}; progress: job.progress events (and lines on the CLI's stderr) per stage and per sheet imported"),
        CommandSpec::new("job.next", "Next Job Question", cmd_next).long()
            .params("{} → {question?: {id (e.g. Q-classify-1, Q-levels-4, Q-rooms-23), stage, question, why, choices, evidence, sheet?, crop?, default, kind, always_asked, if_changed: {reruns, about_s, note} | {applies_to} | null (what an answer other than the default runs again, and about how long)}, answers, done?, progress, stage?, rerun?: {stages, changed} (answers held with rerun: false ran now)}")
            .noundo(),
        CommandSpec::new("job.sheets.set", "Correct Job Sheet Index", cmd_sheets_set).long()
            .params("{\"<sheet number>\": {type?: plan|enlarged_plan|rcp|schedule|cover|section|elevation|detail|diagram|specification|other, level?: \"2\" | \"Level 2\", title?, discipline?: A|E|M|P…, scale?: a note as printed (1/4\" = 1'-0\") | drawing inches a sheet inch (48), plan_view?: [x0, y0, x1, y1] (sheet inches from the page's lower-left corner: the plan's rectangle on a sheet that also prints details), not_built?: bool, tables?: {panel_schedules?: [{panel, circuits: [...]}], fixture_schedule?: [{tag, description, ...}], legend?: {\"<type>\": \"<description>\"}, opening_schedule?: [{kind: door|window, mark, width_in?, height_in?, type?, frame?, fire_rating?, hardware?}], finish_schedule?: [{number, name?, floor?, base?, walls?, ceiling?, ceiling_ft?}]} (rows the readers could not read, as they produce them: their source is \"answer, from the sheet image\"), views?: [{rect: [x0, y0, x1, y1], is: plan|enlarged_plan|rcp|detail|section|elevation|schedule|legend|notes|key_plan|diagram|title_block|other, level?, title?}] (what each rectangle of a mixed sheet is: each plan one region of the build on its level, the others kept out of the reading as sheetanswers.json says for their kind), not_linework?: [{rect? | layer?, not: wall|device|any}] (linework that is no wall, no device or nothing at all, left out of the reading), registration?: {to: \"<plan sheet>\", pairs: [{sheet: [x, y], plan: [x, y]}, …2 or more], view?: [x0, y0, x1, y1] (one view of the sheet, as an enlarged view at its own scale; to may then be the sheet itself)} (where this sheet or view lies on the plan: the placer takes it over its own), symbols?: [{rect, kind, mark?, mounting?}] (a legend symbol read off its picture: its drawing found on the plans as that kind)}, …} | {sheets: {…}}, by?: agent (default) | user | a name (kept with each correction), rerun?: bool → as job.answer: the sheet-index checkpoint's answer (Q6517). Each correction is a learned rule (sheet:<number>, over the readers, kept on resume, shown in job.explain {stage: \"classify\"}); the levels stage on runs again, the sheets imported again when they already were. An unknown sheet, an unknown field, a bad rectangle or a scale of 0 or less is an error"),
        CommandSpec::new("job.answer", "Answer Job Question", cmd_answer).long()
            .params("{id: \"Q-rooms-23\" (the question id job.next gives: Q-stage-number, as Q-levels-3; not needed with answers), answer: \"Correct\" | text | object (a choice, the default, your own value; a level question takes an elevation in feet — 12.5, or feet and inches — and a name: {elevation_ft: 12.5, name: \"Mezzanine\"}; \"Correct\" confirms it as yours), by?: agent (default) | user | a name (who answers: kept with each answer and sheet correction), answers?: [{id, answer}] (many at once: each stands alone — an unknown or merged id is a warning and the rest are kept — and the stages they change run again once), rerun?: bool (default true; false holds the re-run until the next job.answer or job.next, to answer several questions of one stage first); a pull request (the \"Pull the latest documents\" question, Q6618) takes \"pulled\" | {answer: \"pulled\", manifest} (the pulled manifest is imported and only the new and changed sheets are read again) | \"nothing newer\" | \"skip\"} → {answered: id | [ids], effect: what the answer changes | [{id, effect}], rerun: [stages run again], changed: [{stage, what, before, after}], applies_to?: a stage still to run that will read it, rerun_held?: {from, note}, levels_changed?, warnings?: [{id, warning}], next?: question, done?, progress, answers}"),
        CommandSpec::new("job.set_mode", "Set Job Mode", cmd_set_mode).long()
            .params("{auto: bool (true: the running job goes on unattended, every open question with a default takes it; false: it stops at each checkpoint again)} → {mode: {from, to}, rerun?, …job.status}"),
        CommandSpec::new("job.questions", "List Job Questions", cmd_questions)
            .params("{all?: bool (default false: the open ones; true: the answered ones too, with who answered and when)} → {open, listed, total, questions: [{id, stage, question, why, choices, default, kind, always_asked, crop (the picture to look at), sheet, evidence, answer?, answered_by?, answered_at?}], answer} (Q6836: every question the job asked, open first, each with its picture, for an agent to answer in one go with job.answer {answers: [...]})")
            .noundo(),
        CommandSpec::new("job.sheets.review", "Review Job Sheet Reading", cmd_sheets_review)
            .params("{sheet: \"<sheet number>\"} → {sheet, reading: {title, type, discipline, level, levels, level_source, corrected, not_built, plan_view, plan_views}, page: {paper, scale, scale_source, views: [{title, scale_text, scale, rect}], tables, picture, px_per_inch}, confidence, confidence_bar, flags, answers: {given, fields, by, at, carried_from, from_question}, kept_out, import: {scale, regions: [{level, levels, kind, rect, view, not_built}]}, tables_answered, devices: {count, by_kind, listed}, registration: {answered, placed}, open_questions, answer} (Q6836: everything the job read on one sheet, as it reads it now, and the one answer form that corrects any of it: job.sheets.set)")
            .noundo(),
        CommandSpec::new("job.status", "Job Status", cmd_status)
            .params("{} → {job_id, goal, progress, done, current_stage, stages: [{stage, status, questions, unanswered, elapsed_ms?}], elapsed_ms, checkpoint?, open_questions, findings, worklist_pending, rules_learned}")
            .noundo(),
        CommandSpec::new("job.explain", "Explain Job Stage", cmd_explain)
            .params("{stage?: name} → {stage, description, status, questions_total, questions_answered, result} or {stages}")
            .noundo(),
        CommandSpec::new("job.rules", "Job Learned Rules", cmd_rules)
            .params("{} → {rules: [{key, value, from_question, stage, auto_applied}], count, word_lists: {file, lists, added: {list: [word]}, unknown: [list], problems, missing: [list]}} (word_lists: the readers' word lists (wordrules.json) with the words this job adds through `words:<list>` project rules)")
            .noundo(),
        CommandSpec::new("job.report", "Job Report", cmd_report)
            .params("{} → {job_id, goal, done, progress, stages, totals, warnings, missing_inputs: the inputs the documents call for and the job wasn't given — [{input (sprinkler shop drawings), trade, required_by (the code sheet's text or the specification section), deferred_submittal, offered (such files found in the project folder, not read unasked)}], rules_learned, audit_entries, inventory: the print inventory's coverage once the BIM build took it — {coverage: {marks, classified, classified_pct, object_marks, objects, objects_built, built_pct, unexplained}, by_trade, by_sheet, sheets_not_read} (bim.inventory lists the marks)}")
            .noundo(),
        CommandSpec::new("job.worklist", "Job Worklist", cmd_worklist)
            .params("{status?: \"pending\"|\"resolved\"|\"info\", stage?: name} → {items, total, pending, resolved}")
            .noundo(),
        CommandSpec::new("job.undo", "Undo Job Action", cmd_undo)
            .params("{id: worklist item id} → {undone}"),
    ]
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
