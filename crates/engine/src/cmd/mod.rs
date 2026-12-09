//! The command registry. Ids are AutoCAD command names in lower case; menu paths follow
//! AutoCAD's menu bar so the catalog doubles as the parity metric.

pub mod adcenter;
pub(crate) mod airmount;
pub(crate) mod airserve;
pub(crate) mod annoscale;
pub(crate) mod annotate;
pub(crate) mod appvent;
pub mod array;
pub mod asbuilt;
pub(crate) mod ask;
mod attipedit;
mod audit;
pub mod automation;
pub mod autospec;
pub(crate) mod bathgear;
pub mod bimlook;
pub mod bimprops;
pub mod bimviews;
pub mod bimwork;
pub mod blockdetect;
pub(crate) mod blocks;
pub mod bom;
pub(crate) mod bomrefs;
pub mod bspec;
pub mod buildings;
pub(crate) mod buildrec;
pub mod calibrate;
mod cam;
pub(crate) mod ceilfinish;
pub(crate) mod ceilheight;
pub mod ceilings;
pub(crate) mod ceilingseat;
pub mod classic;
pub(crate) mod clip_partners;
pub mod clipboard;
pub mod codebook;
pub mod coderules;
pub mod colorbook;
pub mod constraints;
pub mod coordination;
pub mod copricing;
pub mod cover;
mod dampers;
mod dash_styles;
pub mod dimcheck;
pub(crate) mod dimreader;
pub(crate) mod dimspot;
mod doc_objects;
pub(crate) mod doccheck;
pub mod docsource;
pub mod doorside;
mod draw;
mod draw2;
mod draworder;
pub(crate) mod ductcaps;
pub(crate) mod ductflex;
pub(crate) mod ductrisers;
mod edit;
mod edit3d;
pub mod elemprops;
pub(crate) mod elevwindows;
mod equipconn;
mod equipdisc;
pub mod equipsize;
pub mod equipsub;
pub mod estimate;
mod exact_ends;
mod exchange;
pub mod exhaustrisers;
mod express;
mod express4;
pub mod exterior;
mod famatrix;
pub(crate) mod fashop;
pub mod fidelity;
mod field;
pub mod file;
pub mod find;
pub mod forms;
mod frames;
pub mod grids;
mod gripcmds;
mod griphot;
pub mod groups;
pub(crate) mod hatch;
pub mod help_texts;
pub mod history;
pub(crate) mod hostfollow;
pub mod hyperlink;
pub mod identity;
mod imageattach;
mod imageclip;
pub mod import_check;
mod inline;
pub(crate) mod inquiry;
pub mod inventory;
mod layer;
pub mod levels;
pub(crate) mod loosesym;
pub mod lowvolt;
pub mod markup;
pub mod mountlist;
pub(crate) mod outline;
pub(crate) mod panelheader;
pub mod panelsched;
pub mod paramconv;
pub(crate) mod planscale;
pub mod planview;
pub mod pointcloud;
pub mod pricebook;
pub mod procure;
pub mod products;
pub mod progress;
pub mod project;
pub mod project_hub;
pub mod propfill;
pub mod propuse;
mod rasterout;
pub(crate) mod refrigsize;
pub mod rfi;
mod roofitems;
pub(crate) mod roofstack;
pub(crate) mod roomfit;
pub mod schedequip;
pub mod schedules;
pub mod scope;
mod setbylayer;
pub(crate) mod sheetreg;
pub mod spec_import;
pub mod submittals;
pub mod symtable;
pub mod tags;
pub(crate) mod trussbody;
pub(crate) mod trusslayout;
mod vpsync;
pub mod wholejob;
pub mod windowtypes;
pub mod wordrules;
mod xplode;
/// The layers a layer filter shows (the Layer Properties Manager's filter tree).
pub use layer::filters::layers_of as layer_filter_layers;
pub use layer::merge::{objects_per_layer, removal_refusal as layer_removal_refusal};
pub use layer::notify::unreconciled as unreconciled_layers;
pub use qselect::wildcard;
pub use render::apply_environment;
pub use underlay::forget_pages as forget_underlay_pages;
pub(crate) mod accsched;
pub mod agentready;
pub(crate) mod archauthority;
pub mod archread;
pub mod arexport;
pub mod bcf;
pub mod breakers;
pub mod callouts;
pub mod casework;
pub(crate) mod caseworklights;
pub(crate) mod circuitcell;
pub(crate) mod circuitlinks;
pub mod clashreport;
pub mod cobie;
pub mod concrete;
pub mod conduitroute;
pub(crate) mod crossdisc;
pub mod dgn;
pub mod dimmodes;
pub mod drywall;
pub mod dwgprops;
pub mod elementadd;
pub(crate) mod feederfollow;
pub mod fieldview;
pub mod finishes;
pub(crate) mod finishsched;
pub(crate) mod fixturebody;
pub(crate) mod fixturecopies;
pub(crate) mod fixturefit;
pub(crate) mod fixturetags;
pub(crate) mod floorasm;
pub(crate) mod floorcheck;
pub(crate) mod floortypes;
pub mod fourd;
pub(crate) mod fpsupervise;
pub mod framing;
pub mod furnish;
pub(crate) mod furniture;
pub mod gear;
pub mod gearbuild;
pub(crate) mod gearspace;
pub mod geo;
pub mod gridtable;
pub mod grounding;
pub mod guided;
pub(crate) mod hoistway;
pub(crate) mod hoistway_equip;
pub mod ifcmodel;
pub mod ifcref;
pub mod imagetrace;
pub mod keynotes;
pub mod labels;
pub(crate) mod layout;
pub mod lightbake;
pub mod lighting;
pub mod lights;
pub mod lightsched;
pub(crate) mod linelegend;
mod lisp;
pub mod loadcalc;
pub(crate) mod manifolds;
pub mod materials;
mod measuregeom;
pub(crate) mod memstat;
pub mod mep;
pub mod mepatoms;
pub mod mepedit;
pub mod mepqty;
mod merge;
mod mleader_content;
pub(crate) mod mleader_edit;
mod models3d;
mod modify;
mod modify2;
mod mtext_opts;
pub(crate) mod names;
pub(crate) mod onelinegear;
mod overkill;
pub mod overrides;
pub mod p2meval;
pub mod part;
pub mod parts;
pub mod pdfplans;
mod perceive;
pub(crate) mod pipefollow;
pub mod review_impact;
pub mod walledit;
pub mod wiretable;
/// The plan's rooms as last traced, by drawing state (kept in each drawing's state).
pub(crate) use perceive::geometry::TraceCache as RoomTraceCache;
pub(crate) mod branchfeed;
pub(crate) mod civilsvc;
pub(crate) mod elemtrade;
pub(crate) mod fillin;
mod labelspot;
pub(crate) mod pipeaccess;
mod pline_opts;
pub(crate) mod plotstamp;
pub mod plotters;
pub mod plugins_cmd;
pub mod plumbing;
pub(crate) mod plumbproducts;
pub(crate) mod powerpacks;
pub(crate) mod printcond;
pub(crate) mod printfp;
pub(crate) mod printmep;
pub mod printrev;
pub mod printset;
pub mod projrules;
mod props;
pub(crate) mod provenance;
pub(crate) mod ptdesign;
pub mod pulllist;
pub(crate) mod reach;
pub mod readers;
pub(crate) mod recess;
pub mod redline;
pub mod relevel;
pub(crate) mod requirements;
pub(crate) mod revcurrency;
pub mod revise3d;
pub(crate) mod rhai_cmd;
pub(crate) mod risercut;
pub(crate) mod roofunits;
pub mod rooms3d;
pub(crate) mod runtidy;
pub mod sheetanswers;
pub mod sheetcheck;
pub mod sheetfacts;
pub mod sheetsout;
pub(crate) mod sitegrade;
pub(crate) mod sitereg;
pub mod sitetakeoff;
pub(crate) mod sitework;
pub mod spell;
mod spelled;
pub(crate) mod stackfit;
pub mod stairs;
pub(crate) mod storey;
pub mod strokesheets;
pub mod symbol;
pub(crate) mod symbolshape;
mod takeoff;
pub(crate) mod throughwall;
pub mod tours;
pub mod tradeatoms;
pub(crate) mod traderooms;
pub(crate) mod ugcircuit;
pub(crate) mod ugplan;
pub mod ugsheets;
pub(crate) mod underceiling;
pub(crate) mod underlay;
mod unitmarks;
mod unittypes;
mod unplacedequip;
pub(crate) mod utilityxfmr;
pub mod validate;
pub(crate) mod validate_basis;
pub mod validate_conduit;
pub(crate) mod validate_coverage;
pub(crate) mod validate_docs;
pub mod validate_equip;
pub(crate) mod validate_fixtures;
pub mod validate_gear;
pub(crate) mod validate_govern;
pub mod validate_height;
pub mod validate_keynote;
pub mod validate_kind;
pub mod validate_lighting;
pub mod validate_packet;
pub mod validate_prescreen;
pub(crate) mod validate_present;
pub(crate) mod validate_product;
pub mod validate_register;
pub mod validate_rules;
pub mod validate_run;
pub mod validate_tr;
pub mod validate_trend;
pub mod validate_underground;
pub mod validate_value;
pub mod valueeng;
pub mod verify;
pub mod walkpub;
pub(crate) mod wallbuildup;
pub(crate) mod wallcheck;
pub(crate) mod wallfinish;
pub mod wallgen;
pub mod walllayout;
pub(crate) mod walltypes;
pub(crate) mod waterfill;
pub use props::MatchProps;
pub(crate) use props::{current_color_value, set_current_color_value};
pub mod actions;
pub(crate) mod qselect;
pub(crate) mod render;
pub mod rulemodel;
mod sections;
mod selecttools;
pub mod sequence;
mod settings;
mod solids;
mod solview;
mod spline_opts;
pub mod standards;
mod surfaces;
pub(crate) mod table;
/// Excel workbooks for data links and table export.
pub use table::xlsx;
pub mod tolerance;
mod trimextend;
mod ucs;
mod utility;
pub(crate) mod view;
/// The steering wheel's wedges and the quick views' thumbnails, for the app.
pub use view::{navwheel, quickview};

pub mod curves;
pub mod helpers;
pub(crate) mod jobtemp;
pub mod machines;
pub mod options;
pub mod typed_ask;

use cadaddy_doc::Handle;
use cadaddy_geom::Vec2;
use serde::Serialize;
use serde_json::Value;

use crate::{EngineError, Interactive, Result, Session};

pub type Run = fn(&mut Session, &Value) -> Result<Value>;
pub type Enabled = fn(&Session) -> std::result::Result<(), String>;
pub type Factory = fn(&Session) -> Result<Box<dyn Interactive>>;

pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Menu placement, e.g. `["Draw", "Circle", "Center, Radius"]`. Empty = not in menus.
    pub menu: &'static [&'static str],
    pub shortcut: Option<&'static str>,
    pub aliases: &'static [&'static str],
    pub params: &'static str,
    pub enabled: Enabled,
    pub run: Run,
    pub undoable: bool,
    /// The command restores a drawing from the undo/redo history: the follow-ups (associative
    /// dimensions, groups, tables, fields…) must not run on the restored drawing.
    pub restores_history: bool,
    pub interactive: Option<Factory>,
    /// Can run inside another command with a leading apostrophe.
    pub transparent: bool,
    /// Hand-written help text for the command (empty = auto-generated only).
    pub help: &'static str,
    /// What it reaches beyond the drawing, when its parameters don't say ([`CommandSpec::reach`]).
    pub access: Option<Access>,
    /// It can run for seconds to minutes (a job, a stage, a model build, a takeoff): an interface
    /// runs it off its UI thread ([`CommandSpec::long`]).
    pub long: bool,
}

/// What a command reaches beyond the drawing: plug-ins need a grant for files or the network
/// (PLUGINS grant).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The open drawing (and the session) only.
    Drawing,
    /// Reads or writes files.
    Files,
    /// Uses the network.
    Network,
}

impl Access {
    /// The grant a plug-in needs for it (`None`: none).
    pub fn grant(self) -> Option<&'static str> {
        match self {
            Access::Drawing => None,
            Access::Files => Some("files"),
            Access::Network => Some("network"),
        }
    }
}

/// Parameter names that are a file or a folder (`{path}`, `{output}`, `{pdf: path}`…).
const FILE_PARAMS: &[&str] = &[
    "path",
    "paths",
    "file",
    "files",
    "filename",
    "folder",
    "dir",
    "directory",
    "output",
    "save",
    "pdf",
    "dwg",
    "dxf",
    "png",
    "svg",
    "csv",
    "xlsx",
    "lin",
    "pat",
    "font",
    "zip",
    "destination",
];
/// Parameter names that are a place on the network.
const NETWORK_PARAMS: &[&str] = &["url", "urls", "uri", "endpoint", "server", "feed"];

impl CommandSpec {
    pub const fn new(id: &'static str, label: &'static str, run: Run) -> Self {
        CommandSpec {
            id,
            label,
            menu: &[],
            shortcut: None,
            aliases: &[],
            params: "",
            enabled: has_doc,
            run,
            undoable: true,
            restores_history: false,
            interactive: None,
            transparent: false,
            help: "",
            access: None,
            long: false,
        }
    }
    /// It can run for seconds to minutes: an interface runs it on a worker thread, keeps its
    /// window live and shows the job's progress with a Cancel (Q6269).
    pub const fn long(mut self) -> Self {
        self.long = true;
        self
    }
    /// It reads or writes files though no parameter names one (QSAVE: the drawing's own file).
    pub const fn files(mut self) -> Self {
        self.access = Some(Access::Files);
        self
    }
    /// It uses the network.
    pub const fn network(mut self) -> Self {
        self.access = Some(Access::Network);
        self
    }
    /// What it reaches: as marked, else as its parameters say (a file or folder parameter: files;
    /// an address: the network), else only the drawing. The one place plug-in host calls are
    /// classified ([`crate::plugins`]).
    pub fn reach(&self) -> Access {
        if let Some(a) = self.access {
            return a;
        }
        let names = crate::param_words(self.params);
        let any = |list: &[&str]| names.iter().any(|n| list.iter().any(|k| n.eq_ignore_ascii_case(k)));
        if any(NETWORK_PARAMS) {
            Access::Network
        } else if any(FILE_PARAMS) {
            Access::Files
        } else {
            Access::Drawing
        }
    }
    pub const fn menu(mut self, m: &'static [&'static str]) -> Self {
        self.menu = m;
        self
    }
    pub const fn key(mut self, k: &'static str) -> Self {
        self.shortcut = Some(k);
        self
    }
    pub const fn alias(mut self, a: &'static [&'static str]) -> Self {
        self.aliases = a;
        self
    }
    pub const fn params(mut self, p: &'static str) -> Self {
        self.params = p;
        self
    }
    pub const fn enabled(mut self, e: Enabled) -> Self {
        self.enabled = e;
        self
    }
    pub const fn noundo(mut self) -> Self {
        self.undoable = false;
        self
    }
    /// It restores a drawing from the undo/redo history: the after-command follow-ups must not
    /// run on the restored drawing (they would take restored objects for moved ones).
    pub const fn restores_history(mut self) -> Self {
        self.restores_history = true;
        self
    }
    pub const fn interactive(mut self, f: Factory) -> Self {
        self.interactive = Some(f);
        self
    }
    pub const fn transparent(mut self) -> Self {
        self.transparent = true;
        self
    }
    pub const fn help(mut self, h: &'static str) -> Self {
        self.help = h;
        self
    }
    /// Whether the id, label or an alias contains `filter` (any case): what `list_commands` and
    /// `engine.commands {filter}` select by, before anything is serialised.
    pub fn matches(&self, filter: &str) -> bool {
        let f = filter.trim().to_ascii_lowercase();
        let has = |t: &str| t.to_ascii_lowercase().contains(&f);
        f.is_empty() || has(self.id) || has(self.label) || self.aliases.iter().any(|a| has(a))
    }

    pub fn info(&self, s: &Session) -> CommandInfo {
        let e = (self.enabled)(s);
        CommandInfo {
            id: self.id,
            label: self.label,
            menu: self.menu.to_vec(),
            shortcut: self.shortcut,
            aliases: self.aliases.to_vec(),
            params: self.params,
            interactive: self.interactive.is_some(),
            enabled: e.is_ok(),
            disabled_reason: e.err(),
            long: self.long,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: Vec<&'static str>,
    pub shortcut: Option<&'static str>,
    pub aliases: Vec<&'static str>,
    pub params: &'static str,
    pub interactive: bool,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    /// It can run long; the app runs it off its UI thread (listed only when true).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub long: bool,
}

/// A generated help page for a command.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelpPage {
    pub id: String,
    pub label: &'static str,
    pub aliases: Vec<String>,
    pub menu_path: String,
    pub shortcut: String,
    pub params: &'static str,
    pub interactive: bool,
    pub transparent: bool,
    /// What the command does: the hand-written text, else one generated from its parameters.
    pub help_text: String,
    /// Whether `help_text` was generated (no hand-written text yet).
    pub generated: bool,
    /// A copy-paste example from a shell (`cadaddy-cli run …`).
    pub example: String,
    /// The same call through MCP's `execute` tool.
    pub mcp_example: String,
    /// The keywords of the command's first prompt, as the command line offers them
    /// ("Ttr (tan tan radius)" is typed TTR or T); empty when it offers none.
    pub options: Vec<String>,
    /// What the command asks first, as the command line shows it
    /// ("Specify center point for circle or [3P/2P/Ttr (tan tan radius)]:").
    pub prompts: Vec<String>,
}

impl CommandSpec {
    /// Generate a help page for this command.
    pub fn help_page(&self) -> HelpPage {
        let first = first_prompt(self);
        HelpPage {
            id: self.id.to_ascii_uppercase(),
            label: self.label,
            aliases: self.aliases.iter().map(|a| a.to_ascii_uppercase()).collect(),
            menu_path: if self.menu.is_empty() { String::new() } else { self.menu.join(" > ") },
            shortcut: self.shortcut.unwrap_or("").to_string(),
            params: self.params,
            interactive: self.interactive.is_some(),
            transparent: self.transparent,
            help_text: self.help_text(),
            generated: self.help.is_empty(),
            example: self.example(),
            mcp_example: format!("execute {{command: \"{}\", params: {}}}", self.id, self.example_params()),
            options: first.as_ref().map(|p| p.keywords.clone()).unwrap_or_default(),
            prompts: first.iter().map(crate::Prompt::display).collect(),
        }
    }
}

/// One parameter as a command's documentation lists it at the top level of its first `{…}`.
#[derive(Clone, Debug, PartialEq)]
pub struct DocParam {
    pub name: String,
    pub optional: bool,
    /// What the documentation says after `name:` (empty when it says nothing).
    pub kind: String,
}

/// The top-level parameters of a params doc (`{center: [x,y], radius?: number} → …`): the
/// names in its first `{…}` before `→`, with `?` for optional ones. Empty for a doc with none.
pub fn doc_params(doc: &str) -> Vec<DocParam> {
    let input = doc.split('→').next().unwrap_or(doc);
    let Some(open) = input.find('{') else { return Vec::new() };
    let body = input.get(open + 1..).unwrap_or_default();
    // Split at depth 0 commas, up to the brace that closes the list.
    let mut parts = Vec::new();
    let (mut depth, mut start, mut quoted) = (0usize, 0usize, false);
    let mut end = body.len();
    for (i, c) in body.char_indices() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '{' | '[' | '(' => depth += 1,
            '}' if depth == 0 => {
                end = i;
                break;
            }
            '}' | ']' | ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(body.get(start..i).unwrap_or_default());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(body.get(start..end).unwrap_or_default());
    let mut out: Vec<DocParam> = Vec::new();
    for part in parts {
        let part = part.trim();
        let name_len = part.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(part.len());
        let Some(name) = part.get(..name_len).filter(|n| n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')) else {
            continue;
        };
        let rest = part.get(name_len..).unwrap_or_default().trim_start();
        let optional = rest.starts_with('?');
        let rest = rest.trim_start_matches('?').trim_start();
        // `name: kind`, a bare `name`, or `name (a note)`; anything else is prose, not a name.
        let kind = match rest.strip_prefix(':') {
            Some(k) => k.trim().to_string(),
            None if rest.is_empty() || rest.starts_with('(') => rest.to_string(),
            None => continue,
        };
        if !out.iter().any(|p| p.name == name) {
            out.push(DocParam { name: name.to_string(), optional, kind });
        }
    }
    out
}

/// A value to put in an example for a parameter documented as `kind`: the first literal the
/// documentation gives, else a stand-in of the right type.
fn example_value(name: &str, kind: &str) -> Value {
    let k = kind.trim();
    if let Some(rest) = k.strip_prefix('"') {
        return Value::String(rest.split('"').next().unwrap_or_default().to_string());
    }
    let first = k.split(|c: char| c.is_whitespace() || matches!(c, '|' | ',' | '(' | ')')).next().unwrap_or_default();
    if let Ok(n) = first.parse::<i64>() {
        return n.into();
    }
    if let Ok(n) = first.parse::<f64>()
        && let Some(n) = serde_json::Number::from_f64(n)
    {
        return Value::Number(n);
    }
    let lower = k.to_ascii_lowercase();
    if k.starts_with("[[") {
        return serde_json::json!([[0, 0], [10, 0]]);
    }
    if k.starts_with('[') {
        let inner = k.trim_start_matches('[');
        return if inner.starts_with(['x', 'X', '0']) { serde_json::json!([0, 0]) } else { serde_json::json!([]) };
    }
    if k.starts_with('{') {
        return serde_json::json!({});
    }
    let word = first.to_ascii_lowercase();
    match word.as_str() {
        "bool" | "boolean" | "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        "number" | "num" | "int" | "integer" | "float" | "real" | "count" | "n" => return 1.into(),
        _ => {}
    }
    let n = name.to_ascii_lowercase();
    // A bare or loosely typed name: its meaning in drafting decides the stand-in.
    let generic = word.is_empty() || matches!(word.as_str(), "point" | "pt" | "number" | "num" | "real" | "value" | "any");
    if generic || lower.starts_with("point") {
        if matches!(n.as_str(), "points" | "vertices" | "path_points") {
            return serde_json::json!([[0, 0], [10, 0]]);
        }
        if matches!(
            n.as_str(),
            "center"
                | "point"
                | "p"
                | "p1"
                | "pt"
                | "base"
                | "basepoint"
                | "start"
                | "insert"
                | "at"
                | "position"
                | "pos"
                | "origin"
                | "from"
                | "first"
                | "corner"
        ) {
            return serde_json::json!([0, 0]);
        }
        if matches!(n.as_str(), "p2" | "end" | "to" | "second" | "target" | "p3" | "third") {
            return if n == "p3" || n == "third" { serde_json::json!([10, 10]) } else { serde_json::json!([10, 0]) };
        }
        if matches!(
            n.as_str(),
            "radius"
                | "diameter"
                | "height"
                | "width"
                | "length"
                | "distance"
                | "dist"
                | "angle"
                | "rotation"
                | "scale"
                | "size"
                | "count"
                | "offset"
                | "ratio"
                | "factor"
                | "elevation"
                | "thickness"
                | "gap"
                | "spacing"
                | "rows"
                | "columns"
                | "n"
        ) {
            return 1.into();
        }
    }
    if lower.contains("path") || lower.contains("folder") || n.contains("path") || n == "file" || n == "folder" {
        return Value::String("FILE".into());
    }
    if n == "handle" || n.ends_with("handle") {
        return Value::String("1A".into());
    }
    if n == "handles" {
        return serde_json::json!(["1A"]);
    }
    // One of a list of words (`level|trade|system`): the first.
    let listed = k.get(first.len()..).is_some_and(|r| r.trim_start().starts_with('|'));
    if listed
        && !word.is_empty()
        && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !matches!(word.as_str(), "string" | "str" | "text" | "name" | "id" | "value" | "any")
    {
        return Value::String(first.to_string());
    }
    Value::String("TEXT".into())
}

impl CommandSpec {
    /// The command's help text: the hand-written text, else one generated from its label,
    /// parameter documentation and menu, so no command has empty help.
    pub fn help_text(&self) -> String {
        if !self.help.is_empty() {
            return self.help.to_string();
        }
        let mut t = format!("{}.", self.label.trim_end_matches(['.', '…']));
        let doc = crate::params_doc(self);
        let params = doc_params(doc);
        if params.is_empty() && doc.trim().is_empty() {
            t.push_str(" Takes no parameters: run it with {}.");
        } else if params.is_empty() {
            t.push_str(&format!(" Parameters: {}", doc.trim()));
        } else {
            let list: Vec<String> = params.iter().map(|p| format!("{} ({})", p.name, if p.optional { "optional" } else { "required" })).collect();
            t.push_str(&format!(" JSON parameters: {}.", list.join(", ")));
            if let Some((_, out)) = doc.split_once('→') {
                let out = out.trim();
                let short: String = out.chars().take(160).collect();
                let more = if short.len() < out.len() { "…" } else { "" };
                t.push_str(&format!(" Returns {short}{more}."));
            }
        }
        if self.interactive.is_some() {
            t.push_str(" Typed at the command line it asks for its input step by step.");
        }
        if !self.menu.is_empty() {
            t.push_str(&format!(" Menu: {}.", self.menu.join(" > ")));
        }
        t
    }

    /// Example JSON parameters: the required ones with a documented or stand-in value.
    pub fn example_params(&self) -> Value {
        let mut m = serde_json::Map::new();
        for p in doc_params(crate::params_doc(self)).into_iter().filter(|p| !p.optional) {
            let v = example_value(&p.name, &p.kind);
            m.insert(p.name, v);
        }
        Value::Object(m)
    }

    /// A copy-paste example from a shell: run the command on a drawing (and save it when the
    /// command changes the drawing).
    pub fn example(&self) -> String {
        let save = if self.undoable { " --save DRAWING.dxf" } else { "" };
        format!("cadaddy-cli run DRAWING.dxf --cmd '{} {}'{save}", self.id, self.example_params())
    }
}

/// The first prompt of an interactive command, read from the command's own machine on a fresh
/// drawing. Only the factory and `prompt` run, and both only read the session, so nothing is
/// drawn, saved or opened. `None` for a command with no prompts, or one that can't start on an
/// empty drawing (it needs a selection, say).
pub fn first_prompt(spec: &CommandSpec) -> Option<crate::Prompt> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let factory = spec.interactive?;
    let s = Session::new();
    let machine = catch_unwind(AssertUnwindSafe(|| factory(&s))).ok()?.ok()?;
    catch_unwind(AssertUnwindSafe(|| machine.prompt(&s))).ok()
}

/// Find a command by id or alias.
pub fn find_by_id_or_alias(name: &str) -> Option<&'static CommandSpec> {
    let l = name.to_ascii_lowercase();
    command_specs().iter().find(|c| c.id == l || c.aliases.contains(&l.as_str()))
}

/// Whether `name` (an id or an alias) is a command that can run long ([`CommandSpec::long`]).
pub fn is_long(name: &str) -> bool {
    find_by_id_or_alias(name).is_some_and(|c| c.long)
}

/// Return all command ids that have no hand-written help text.
pub fn commands_without_help() -> Vec<&'static str> {
    command_specs().iter().filter(|c| c.help.is_empty()).map(|c| c.id).collect()
}

pub fn always(_: &Session) -> std::result::Result<(), String> {
    Ok(())
}
pub fn has_doc(s: &Session) -> std::result::Result<(), String> {
    s.state().map(|_| ()).map_err(|_| "no drawing open".into())
}
pub fn has_selection(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.selection().is_empty() { Err("nothing selected".into()) } else { Ok(()) }
}

pub fn command_specs() -> &'static [CommandSpec] {
    static SPECS: std::sync::OnceLock<Vec<CommandSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        let mut v = Vec::new();
        v.extend(file::specs());
        v.extend(file::alias_specs());
        v.extend(audit::specs());
        v.extend(edit::specs());
        v.extend(classic::specs());
        v.extend(qselect::specs());
        v.extend(selecttools::specs());
        v.extend(view::specs());
        v.extend(draw::specs());
        v.extend(draw2::specs());
        v.extend(annotate::specs());
        v.extend(mleader_edit::specs());
        v.extend(annoscale::specs());
        v.extend(hatch::specs());
        v.extend(overkill::specs());
        v.extend(blocks::specs());
        v.extend(blockdetect::specs());
        v.extend(modify::specs());
        v.extend(draworder::specs());
        v.extend(hyperlink::specs());
        v.extend(lights::specs());
        v.extend(geo::specs());
        v.extend(lightbake::specs());
        v.extend(materials::specs());
        v.extend(wallgen::specs());
        v.extend(walltypes::specs());
        v.extend(revise3d::specs());
        v.extend(overrides::specs());
        v.extend(bspec::specs());
        v.extend(buildings::specs());
        v.extend(planview::specs());
        v.extend(p2meval::specs());
        v.extend(schedules::specs());
        v.extend(pdfplans::specs());
        v.extend(grids::specs());
        v.extend(wholejob::specs());
        v.extend(calibrate::specs());
        v.extend(levels::specs());
        v.extend(estimate::specs());
        v.extend(progress::specs());
        v.extend(copricing::specs());
        v.extend(bom::specs());
        v.extend(procure::specs());
        v.extend(tags::specs());
        v.extend(mep::specs());
        v.extend(mepedit::specs());
        v.extend(elementadd::specs());
        v.extend(walledit::specs());
        v.extend(callouts::specs());
        v.extend(clashreport::specs());
        v.extend(concrete::specs());
    v.extend(ugsheets::specs());
    v.extend(valueeng::specs());
    v.extend(loadcalc::specs());
    v.extend(breakers::specs());
    v.extend(sheetsout::specs());
        v.extend(gear::specs());
        v.extend(labels::specs());
        v.extend(sitetakeoff::specs());
        v.extend(framing::specs());
        v.extend(grounding::specs());
        v.extend(mepqty::specs());
        v.extend(mepatoms::specs());
        v.extend(provenance::specs());
        v.extend(conduitroute::specs());
        v.extend(pulllist::specs());
        v.extend(tradeatoms::specs());
        v.extend(ifcref::specs());
        v.extend(ifcmodel::specs());
        v.extend(bcf::specs());
        v.extend(part::specs());
        v.extend(cobie::specs());
        v.extend(printset::specs());
        v.extend(readers::specs());
        v.extend(sheetfacts::specs());
        v.extend(validate::specs());
        v.extend(validate_rules::specs());
        v.extend(validate_packet::specs());
        v.extend(validate_prescreen::specs());
        v.extend(validate_trend::specs());
        v.extend(validate_run::specs());
        v.extend(automation::specs());
        v.extend(printrev::specs());
        v.extend(ceilings::specs());
        v.extend(rfi::specs());
        v.extend(exterior::specs());
        v.extend(elevwindows::specs());
        v.extend(stairs::specs());
        v.extend(hoistway::specs());
        v.extend(pipeaccess::specs());
        v.extend(ptdesign::specs());
        v.extend(autospec::specs());
        v.extend(verify::specs());
        v.extend(imagetrace::specs());
        v.extend(crate::agent::specs());
        v.extend(dimmodes::specs());
        v.extend(redline::specs());
        v.extend(tours::specs());
        v.extend(fourd::specs());
        v.extend(sequence::specs());
        v.extend(walkpub::specs());
        v.extend(imageclip::specs());
        v.extend(array::specs());
        v.extend(symbol::specs());
        v.extend(parts::specs());
        v.extend(express::specs());
        v.extend(express4::specs());
        v.extend(express4::trim_specs());
        v.push(
            CommandSpec::new("spell", "Spelling", spell::run)
                .menu(&["Tools", "Spelling"])
                .alias(&["sp", "-spell"])
                .params("{action?: \"check\" (default) | \"suggest\" | \"change\" | \"changeAll\" | \"ignoreAll\" | \"add\", handles? (default every object in the current space), suggestions?: bool (default true), word?, to?, handle?, where? (\"text\" | \"dimension\" | \"multileader\" | {attribute: n} | {cell: [row, col]}) for one change, all?: bool} → check: {misspelled: [{handle, where, word, context, suggestions}], checked}; change: {changed}")
                .interactive(|_| Ok(Box::new(spell::SpellM::default()))),
        );
        v.extend(models3d::specs());
        v.extend(furnish::specs());
        v.extend(accsched::specs());
        v.extend(casework::specs());
        v.extend(archread::specs());
        v.extend(perceive::specs());
        v.extend(rooms3d::specs());
        v.extend(bimprops::specs());
        v.extend(elemprops::specs());
        v.extend(forms::specs());
        v.extend(symtable::specs());
        v.extend(propfill::specs());
        v.extend(walllayout::specs());
        v.extend(doorside::specs());
        v.extend(propuse::specs());
        v.extend(identity::specs());
        v.extend(inventory::specs());
        v.extend(bimlook::specs());
        v.extend(bimviews::specs());
        v.extend(relevel::specs());
        v.extend(fidelity::specs());
        v.extend(projrules::specs());
        v.extend(codebook::specs());
        v.extend(spec_import::specs());
        v.extend(submittals::specs());
        v.extend(equipsize::specs());
        v.extend(fashop::specs());
        v.extend(products::specs());
        v.extend(scope::specs());
    v.extend(coderules::specs());
    v.extend(pricebook::specs());
    v.extend(panelsched::specs());
        v.extend(dimcheck::specs());
        v.extend(agentready::specs());
        v.extend(review_impact::specs());
        v.extend(arexport::specs());
        v.extend(underlay::specs());
        v.extend(dgn::specs());
        v.extend(takeoff::specs());
        v.extend(drywall::specs());
        v.extend(unittypes::specs());
        v.extend(finishes::specs());
    v.extend(fieldview::specs());
    v.extend(asbuilt::specs());
    v.extend(cover::specs());
    v.extend(bimwork::specs());
        v.extend(imageattach::specs());
        v.extend(dash_styles::specs());
        v.extend(modify2::specs());
        v.extend(groups::specs());
        v.extend(gripcmds::specs());
        v.extend(file::compare::specs());
        v.extend(file::convert::specs());
        v.extend(layer::specs());
        v.extend(layout::specs());
        v.extend(plotstamp::specs());
        v.extend(dwgprops::specs());
        v.extend(crate::script_tools::specs());
        v.extend(cam::specs());
        v.extend(exchange::specs());
        v.extend(import_check::specs());
        v.extend(rasterout::specs());
        v.extend(props::specs());
        v.extend(inquiry::specs());
        v.extend(settings::specs());
        v.extend(options::specs());
        v.extend(utility::specs());
        v.extend(table::specs());
        v.extend(field::specs());
        v.extend(ucs::specs());
        v.extend(tolerance::specs());
        v.extend(pointcloud::specs());
        v.extend(markup::specs());
        v.extend(adcenter::specs());
        v.extend(history::specs());
        v.extend(standards::specs());
        v.extend(colorbook::specs());
        v.extend(constraints::specs());
        v.extend(paramconv::specs());
        v.extend(lisp::specs());
        v.extend(crate::secureload::specs());
        v.extend(solids::specs());
    v.extend(surfaces::specs());
        v.extend(sections::specs());
        v.extend(solview::specs());
        v.extend(render::specs());
        v.extend(actions::specs());
        v.extend(edit3d::specs());
        v.extend(setbylayer::specs());
        v.extend(xplode::specs());
        v.extend(vpsync::specs());
        v.extend(attipedit::specs());
        v.extend(frames::specs());
        v.extend(coordination::specs());
        v.extend(guided::specs());
        v.extend(project::specs());
        v.extend(docsource::specs());
        v.extend(project_hub::specs());
        v.extend(rhai_cmd::specs());
        v.extend(plugins_cmd::specs());
        v.extend(rulemodel::specs());
        v.extend(lowvolt::specs());
        // Apply hand-written help texts.
        for spec in &mut v {
            let text = help_texts::lookup(spec.id);
            if !text.is_empty() {
                spec.help = text;
            }
        }
        v
    })
}

pub fn find_command(id: &str) -> Option<&'static CommandSpec> {
    let l = id.to_ascii_lowercase();
    command_specs().iter().find(|c| c.id == l)
}

/// Resolve a typed name or alias (AutoCAD-style short names such as `L`, `C`, `PL`) to an id.
/// Command names win; the user's aliases (ALIASEDIT, REINIT) come before the built-in ones.
pub fn resolve_alias(name: &str) -> String {
    let l = name.to_ascii_lowercase();
    if find_command(&l).is_some() {
        return l;
    }
    if let Some(id) = file::user_alias(&l) {
        return id;
    }
    command_specs().iter().find(|c| c.aliases.iter().any(|a| a.eq_ignore_ascii_case(&l))).map(|c| c.id.to_string()).unwrap_or(l)
}

// ---------- param helpers ----------

pub(crate) fn bad(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::BadParams { cmd: cmd.into(), msg: msg.into() }
}
pub(crate) fn f64_or(p: &Value, key: &str, default: f64) -> f64 {
    p.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default)
}
pub(crate) fn f64_req(cmd: &str, p: &Value, key: &str) -> Result<f64> {
    p.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or_else(|| bad(cmd, format!("`{key}` (number) is required")))
}
/// An optional size: `None` when absent or null, else a finite number above zero (or zero too
/// with `zero_ok`). Anything else is refused, not clamped or made absolute, so a bad value never
/// makes a degenerate object.
pub(crate) fn size_param(cmd: &str, p: &Value, key: &str, zero_ok: bool) -> Result<Option<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_f64().filter(|x| x.is_finite()) {
            Some(x) if x > 0.0 || (zero_ok && x == 0.0) => Ok(Some(x)),
            // Not a number at all (`"5"`, `{}`): that is the problem, not its sign.
            None if !v.is_number() => Err(bad(cmd, format!("`{key}` must be a number"))),
            _ => Err(bad(cmd, format!("`{key}` must be {}", if zero_ok { "zero or positive" } else { "positive" }))),
        },
    }
}
/// An optional whole-number count parameter in `min..=max`. Absent or null gives `None`; a
/// fraction, a negative number, a non-number or a value out of range is refused, naming the
/// parameter and the rule (as the typed prompts do).
pub(crate) fn count_param(cmd: &str, p: &Value, key: &str, min: u64, max: u64) -> Result<Option<u64>> {
    let v = match p.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let n = v.as_u64().or_else(|| v.as_f64().filter(|x| x.is_finite() && x.fract() == 0.0 && *x >= 0.0 && *x <= 1e15).map(|x| x as u64));
    match n {
        Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
        _ if max == u64::MAX => Err(bad(cmd, format!("`{key}` must be a whole number of {min} or more"))),
        _ => Err(bad(cmd, format!("`{key}` must be a whole number from {min} to {max}"))),
    }
}
/// `pts` without consecutive repeats (closer than `1e-12`), as the interactive LINE ignores a
/// point picked twice.
pub(crate) fn distinct_points(pts: &[Vec2]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
    for p in pts {
        if !out.last().is_some_and(|l| l.near(*p, 1e-12)) {
            out.push(*p);
        }
    }
    out
}
/// An optional true/false parameter: absent or null gives `None`; anything but a boolean
/// (`12345`, `"yes"`) is refused, naming it.
pub(crate) fn bool_param(cmd: &str, p: &Value, key: &str) -> Result<Option<bool>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(bad(cmd, format!("`{key}` must be true or false"))),
    }
}
pub(crate) fn bool_or(p: &Value, key: &str, default: bool) -> bool {
    p.get(key).and_then(Value::as_bool).unwrap_or(default)
}
pub(crate) fn str_param<'a>(p: &'a Value, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Value::as_str)
}
/// A parameter documented `number or name` (a room): its text, or a JSON number as written
/// (`101` and `"101"` are the same room). `None` when missing, blank or not a single value.
pub(crate) fn number_or_name_param(p: &Value, key: &str) -> Option<String> {
    match p.get(key)? {
        Value::String(s) => Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_string),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
pub fn point_value(v: &Value) -> Option<Vec2> {
    if let Some(a) = v.as_array() {
        let x = a.first()?.as_f64()?;
        let y = a.get(1)?.as_f64()?;
        let p = Vec2::new(x, y);
        return p.is_finite().then_some(p);
    }
    if let Some(s) = v.as_str() {
        return crate::prompt::parse_point(s, Vec2::ZERO);
    }
    let x = v.get("x")?.as_f64()?;
    let y = v.get("y")?.as_f64()?;
    let p = Vec2::new(x, y);
    p.is_finite().then_some(p)
}
pub(crate) fn point_param(p: &Value, key: &str) -> Option<Vec2> {
    p.get(key).and_then(point_value)
}
pub(crate) fn point_req(cmd: &str, p: &Value, key: &str) -> Result<Vec2> {
    point_param(p, key).ok_or_else(|| bad(cmd, format!("`{key}` ([x, y]) is required")))
}
pub(crate) fn points_param(p: &Value, key: &str) -> Option<Vec<Vec2>> {
    p.get(key)?.as_array()?.iter().map(point_value).collect()
}
/// A point that may be in space: `[x, y]` or `[x, y, z]`, `{x, y, z?}` or `"x,y[,z]"` (z 0 when
/// left out). A height that is there but not a finite number, or a fourth coordinate, is an
/// error: never dropped (Q6656).
pub(crate) fn point3_strict(cmd: &str, key: &str, v: &Value) -> Result<cadaddy_geom::Vec3> {
    let what = || bad(cmd, format!("`{key}` must be [x, y] or [x, y, z]"));
    if let Some(t) = v.as_str()
        && let Some(q) = crate::prompt::parse_point3(t, cadaddy_geom::Vec3::ZERO)
    {
        return Ok(q);
    }
    let p = point_value(v).ok_or_else(what)?;
    let z = match v {
        Value::Array(a) if a.len() > 3 => return Err(what()),
        Value::Array(a) => a.get(2),
        Value::Object(o) => o.get("z"),
        _ => None,
    };
    let z = match z {
        None => 0.0,
        Some(z) => z.as_f64().filter(|z| z.is_finite()).ok_or_else(what)?,
    };
    Ok(p.to3(z))
}
/// [`point3_strict`] of `p[key]`; `None` when it is left out.
pub(crate) fn point3_param_strict(cmd: &str, p: &Value, key: &str) -> Result<Option<cadaddy_geom::Vec3>> {
    p.get(key).filter(|v| !v.is_null()).map(|v| point3_strict(cmd, key, v)).transpose()
}
/// A command whose displacement is a plan one (STRETCH, a grip): a height in `delta`, or a `to`
/// at another height than `from`/`base`, is refused, never dropped (Q6656).
pub(crate) fn refuse_rise(cmd: &str, p: &Value) -> Result<()> {
    let z = |key: &str| -> Result<f64> { Ok(point3_param_strict(cmd, p, key)?.map_or(0.0, |q| q.z)) };
    let rise = match point3_param_strict(cmd, p, "delta")? {
        Some(d) => d.z,
        None if p.get("to").is_some() => z("to")? - if p.get("from").is_some() { z("from")? } else { z("base")? },
        None => 0.0,
    };
    if rise.abs() > 0.0 {
        return Err(bad(cmd, "moves objects in plan only: a height can't be used here (3dmove raises or lowers objects)"));
    }
    Ok(())
}
/// A displacement in space: `delta` ([dx, dy] or [dx, dy, dz]), or `to` − `from` (points of two
/// or three coordinates). Copies and moves take the height as 3DMOVE does (Q6656).
pub(crate) fn delta3_param(cmd: &str, p: &Value) -> Result<cadaddy_geom::Vec3> {
    if let Some(d) = point3_param_strict(cmd, p, "delta")? {
        return Ok(d);
    }
    let need = |key: &str| {
        point3_param_strict(cmd, p, key)?.ok_or_else(|| bad(cmd, format!("`delta` or `from` and `to` are required (`{key}` is missing)")))
    };
    let (a, b) = (need("from")?, need("to")?);
    Ok(b - a)
}
/// Handles from `handles` (hex strings or numbers), `handle`, or else the current selection. A
/// `handle`/`handles` that can't be read is an error, never a silent fall back to the selection.
/// Evaluate a DIESEL expression (as RTEXT does).
pub fn express_diesel(s: &Session, expr: &str) -> String {
    express::rtext::diesel(s, expr)
}

pub(crate) fn targets(s: &Session, p: &Value) -> Result<Vec<Handle>> {
    let handle = |v: &Value| v.as_str().and_then(Handle::parse_hex).or_else(|| v.as_u64().map(Handle));
    let not_handle = |key: &str, v: &Value| EngineError::Other(format!("`{key}`: {v} is not an object handle (a hex string such as \"1A2\")"));
    match p.get("handles") {
        None | Some(Value::Null) => {}
        Some(Value::Array(a)) => return a.iter().map(|v| handle(v).ok_or_else(|| not_handle("handles", v))).collect(),
        Some(v) => return Err(EngineError::Other(format!("`handles` must be an array of object handles, got {v}"))),
    }
    match p.get("handle") {
        None | Some(Value::Null) => Ok(s.selection()),
        Some(v) => Ok(vec![handle(v).ok_or_else(|| not_handle("handle", v))?]),
    }
}
pub(crate) fn ok() -> Result<Value> {
    Ok(Value::Null)
}
