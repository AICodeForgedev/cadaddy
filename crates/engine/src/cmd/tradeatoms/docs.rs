//! What the trades' documents say (`bim.atoms.docs`): the facts the pieces are laid out from,
//! read out of submittals and specification sections by their wording, each with its file,
//! page and the words it was read from.
//!
//! A document's trade is what its name and words are about (concrete mix, post-tensioning,
//! joists, trusses, insulation, paint, flooring, door hardware, toilet accessories…). What is
//! read from each:
//! - concrete: the mix and its strength (`3500 PSI`), post-tensioning, the strand (`1/2"
//!   dia. seven wire`), tendon and chair spacing (`CHAIRS @ 3'-0" O.C.`), slab thickness, vapor
//!   barrier (`10 MIL`), welded wire style, gypsum underlayment thickness;
//! - framing: floor framing (an I-joist or floor truss document) with its spacing, depth and the
//!   joists its layout lists (`A1 - 12 @ 16"`) or its material list, roof trusses with their
//!   spacing (`Spacing: 24.0`) and the quantities their designs list (`Qty: 2`);
//! - finishes: paint coats (`two (2) coats`), flooring products and their piece size;
//! - insulation: the R-values listed;
//! - openings: door hardware sets and the openings each lists, their size and frame;
//! - specialties: toilet accessories by tag, model and quantity, and which rooms they are for
//!   (the document's title: guest rooms, public toilets).
//!
//! A document read again in a later revision replaces the earlier's quantities (a quantity is
//! kept once per thing it counts, from the last file read in path order).

use super::*;
use cadaddy_mepfix::key;

/// Most files read, pages per file, facts kept.
const MAX_FILES: usize = 400;
const MAX_FACTS: usize = 2_000;
/// Most bytes of text read from a file.
const MAX_TEXT: usize = 8_000_000;

/// One thing a document says.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Fact {
    pub trade: String,
    /// What it is (`concrete.strength_psi`, `framing.joists_listed`, `specialties.accessory`).
    pub key: String,
    pub value: String,
    pub number: Option<f64>,
    /// The file and page.
    pub source: String,
    /// The words it was read from.
    pub quote: String,
    /// What it is for: a hardware set's id, an accessory's tag and rooms.
    pub scope: String,
}

impl Fact {
    pub(super) fn new(key: &str, value: impl Into<String>, number: Option<f64>, source: &str, quote: &str) -> Fact {
        Fact {
            trade: key.split('.').next().unwrap_or_default().to_string(),
            key: key.to_string(),
            value: value.into().chars().take(160).collect(),
            number: number.filter(|n| n.is_finite()),
            source: source.chars().take(200).collect(),
            quote: quote.trim().chars().take(160).collect(),
            scope: String::new(),
        }
    }
    pub(super) fn scoped(mut self, scope: &str) -> Fact {
        self.scope = scope.chars().take(120).collect();
        self
    }
    pub(crate) fn to_json(&self) -> Value {
        let mut j = json!({"trade": self.trade, "key": self.key, "value": self.value, "source": self.source, "quote": self.quote});
        if let Some(n) = self.number {
            j["number"] = json!(n);
        }
        if !self.scope.is_empty() {
            j["scope"] = json!(self.scope);
        }
        j
    }
    fn from_json(v: &Value) -> Option<Fact> {
        let t = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().chars().take(200).collect::<String>();
        let key = t("key");
        if key.is_empty() {
            return None;
        }
        Some(Fact {
            trade: t("trade"),
            key,
            value: t("value"),
            number: v.get("number").and_then(Value::as_f64).filter(|n| n.is_finite()),
            source: t("source"),
            quote: t("quote"),
            scope: t("scope"),
        })
    }
    /// Its source as a property's: a submittal, a specification section or a print.
    pub(crate) fn source_of(&self) -> Source {
        let doc = if self.quote.is_empty() {
            self.source.clone()
        } else {
            format!("{} (\"{}\")", self.source, self.quote.chars().take(60).collect::<String>())
        };
        Source::from_doc(doc_kind(&self.source), &doc)
    }
}

/// The facts a spec keeps.
pub(crate) fn facts_of(sp: &BuildingSpec) -> Vec<Fact> {
    sp.trades.get("facts").and_then(Value::as_array).map(|a| a.iter().take(MAX_FACTS).filter_map(Fact::from_json).collect()).unwrap_or_default()
}

/// The scope a print schedule's row is kept under (Q6798): `scheduled <sheet> <mark>`, one fact a
/// row (a later reading of the same row replaces it).
pub(crate) const SCHEDULED: &str = "scheduled ";

/// What names the room a countertop's or casework's row goes in, in its scope.
pub(crate) const SCHEDULED_ROOM: &str = "in ";

/// The key a print schedule's row of a trade is kept under.
pub(crate) fn scheduled_key(trade: super::super::accsched::Trade) -> &'static str {
    use super::super::accsched::Trade;
    match trade {
        Trade::Accessory => "specialties.accessory",
        Trade::Partition => "specialties.partition",
        Trade::Countertop | Trade::Casework => "specialties.casework",
    }
}

/// Keep the toilet accessory, partition, countertop and casework rows the print set's schedules
/// list (Q6798) as facts beside the submittals': each row its mark and words (`XA-1 SOAP
/// DISPENSER, SURFACE MOUNTED`), its QTY as the number, the sheet and table as the source, its
/// trade's word in the scope's end (`… (casework)` for a counter's). The rows read before are
/// replaced whole (the set read again); the submittals' facts are never touched. Rows of no trade
/// here and rows not used are left out. How many rows are kept.
pub(crate) fn store_scheduled(sp: &mut BuildingSpec, rows: &[(super::super::accsched::Row, super::super::accsched::Trade)]) -> usize {
    use super::super::accsched::Trade;
    let mut facts: Vec<Fact> = Vec::new();
    for (r, trade) in rows.iter().filter(|(r, _)| !r.not_used) {
        let value = format!("{} {}", r.mark, r.words);
        let mut f = Fact::new(scheduled_key(*trade), value, r.qty, &r.source(), &r.words);
        // A countertop and casework share a key: the trade said in the scope.
        // (and the room its sheet names, `in <room>`).
        let room = if r.room.trim().is_empty() { String::new() } else { format!(" {SCHEDULED_ROOM}{}", r.room.trim()) };
        let scope = match trade {
            Trade::Countertop => format!("{SCHEDULED}{} {} (countertop){room}", r.sheet, r.mark),
            Trade::Casework => format!("{SCHEDULED}{} {} (casework){room}", r.sheet, r.mark),
            _ => format!("{SCHEDULED}{} {}", r.sheet, r.mark),
        };
        f = f.scoped(&scope);
        if !facts.iter().any(|o| o.key == f.key && o.scope == f.scope) {
            facts.push(f);
        }
    }
    let kept: Vec<Fact> = facts_of(sp).into_iter().filter(|f| !f.scope.starts_with(SCHEDULED)).collect();
    let n = facts.len();
    let mut all = kept;
    all.extend(facts);
    if all.len() > MAX_FACTS {
        all.drain(..all.len() - MAX_FACTS);
    }
    let mut t = if sp.trades.is_object() { sp.trades.clone() } else { json!({}) };
    t["facts"] = Value::Array(all.iter().map(Fact::to_json).collect());
    sp.trades = t;
    n
}

/// The roof framing the roof plans' notes give (the spec's exterior framing, Q6314), as the facts
/// a truss submittal would give: that the roof is trussed, and the spacing a note read. A key the
/// trades' documents already give is theirs (a submittal beats a plan note).
pub(crate) fn roof_plan_facts(sp: &BuildingSpec, have: &[Fact]) -> Vec<Fact> {
    let mut out = Vec::new();
    let has = |k: &str| have.iter().any(|f| f.key == k);
    for f in sp.exterior.framing.iter().filter(|f| f.member == "truss").take(1) {
        let src = if f.source.is_empty() { format!("{} roof plan", f.level) } else { f.source.clone() };
        if !has("framing.roof_framing") {
            out.push(Fact::new("framing.roof_framing", "trusses", None, &src, &src));
        }
        if !has("framing.truss_spacing_in") && f.spacing_status == Some(cadaddy_walk3d::ValueStatus::Read) {
            out.push(Fact::new("framing.truss_spacing_in", format!("{}\" o.c.", num_text(f.spacing_in)), Some(f.spacing_in), &src, &src));
        }
    }
    // The roof deck a roof plan's note (or a project rule) gives any framed roof: the sheathing
    // panels laid on its members are that thick.
    for f in sp.exterior.framing.iter().filter(|f| f.deck_status == Some(cadaddy_walk3d::ValueStatus::Read)).take(1) {
        let src = if f.source.is_empty() { format!("{} roof plan", f.level) } else { f.source.clone() };
        if let Some(v) = f.deck_in.filter(|v| v.is_finite() && *v > 0.0)
            && !has("framing.roof_sheathing_in")
        {
            out.push(Fact::new("framing.roof_sheathing_in", format!("{}\"", num_text(v)), Some(v), &src, &src));
        }
    }
    out
}

/// The floor framing each floor's framing plans' notes give (the spec's floor framing), as the
/// facts a joist submittal's level heading would give, kept to the level: that it is framed, with
/// what, and the depth and spacing a note read. A joist submittal's own facts for the level come
/// first (they are read before these).
pub(crate) fn floor_plan_facts(sp: &BuildingSpec, have: &[Fact]) -> Vec<Fact> {
    let mut out = Vec::new();
    let any_floor = have.iter().any(|f| f.key == "framing.floor_framing" && scope_level(f).is_none());
    for f in sp.floor_framing.iter().take(1000) {
        if f.level.trim().is_empty() {
            continue;
        }
        let scope = level_scope(&f.level);
        let src = if f.source.is_empty() { format!("{} framing plan", f.level) } else { f.source.clone() };
        let what = if f.member == "truss" { "floor trusses" } else { "joists" };
        if !any_floor && out.is_empty() {
            out.push(Fact::new("framing.floor_framing", what, None, &src, &src));
        }
        out.push(Fact::new("framing.floor_framing", what, None, &src, &src).scoped(&scope));
        out.push(Fact::new("framing.floor_member", f.member.clone(), None, &src, &src).scoped(&scope));
        if f.depth_status == Some(cadaddy_walk3d::ValueStatus::Read) && f.depth_in.is_finite() {
            out.push(Fact::new("framing.joist_depth_in", inches_text(f.depth_in), Some(f.depth_in), &src, &src).scoped(&scope));
        }
        if f.spacing_status == Some(cadaddy_walk3d::ValueStatus::Read) && f.spacing_in.is_finite() {
            out.push(
                Fact::new("framing.joist_spacing_in", format!("{}\" o.c.", num_text(f.spacing_in)), Some(f.spacing_in), &src, &src).scoped(&scope),
            );
        }
    }
    out
}

/// Whether a level code or name a fact is kept to is the level `name` (`2`, `L2`, `Level 2`,
/// `SECOND FLOOR` are one level).
pub(crate) fn same_level(code: &str, name: &str) -> bool {
    if code.trim().eq_ignore_ascii_case(name.trim()) {
        return true;
    }
    let canon = |s: &str| cadaddy_walk3d::levels::level_or_code(s).map(|(c, _)| c);
    canon(code).is_some_and(|c| canon(name).is_some_and(|n| n == c))
}

/// The trade rule a fact's number sets, when it sets one.
pub(crate) fn rule_path(key: &str) -> Option<&'static str> {
    Some(match key {
        "concrete.strand_in" => "concrete.tendon_strand_in",
        "concrete.chair_spacing_ft" => "concrete.chair_spacing_ft",
        "concrete.tendon_spacing_ft" => "concrete.tendon_spacing_ft",
        "concrete.vapor_mil" => "concrete.vapor_barrier_mil",
        "framing.joist_spacing_in" => "framing.joist_spacing_in",
        "framing.joist_depth_in" => "framing.joist_depth_in",
        "framing.truss_spacing_in" => "framing.truss_spacing_in",
        "framing.roof_sheathing_in" => "framing.roof_sheathing_in",
        "framing.girder_bearing_studs" => "framing.girder_bearing_studs",
        "framing.girder_pack_continuous" => "framing.girder_pack_continuous",
        "finishes.paint_coats" => "finishes.paint_coats",
        _ => return None,
    })
}

/// What a read gave.
#[derive(Default)]
pub(crate) struct Read {
    pub files: Vec<Value>,
    pub facts: Vec<Fact>,
    pub unread: Vec<Value>,
    /// The framing layouts its joist documents draw (Q6688), one per layout page.
    pub layouts: Vec<super::layout::Layout>,
}

/// The trades a document is about, by the words of its name (and first page).
fn trades_of(name: &str) -> Vec<&'static str> {
    let up = name.to_ascii_uppercase();
    let mut out = Vec::new();
    let has = |ws: &[&str]| ws.iter().any(|w| up.contains(w));
    if has(&["CONCRETE", "MIX DESIGN", "POST-TENSION", "POST TENSION", "PT SLAB", "TENDON", "REINFORC", "SLAB DESIGN", "UNDERLAYMENT"]) {
        out.push("concrete");
    }
    if has(&["JOIST", "TRUSS", "EWP", "FRAMING", "CARPENTRY", "SHEATHING"]) {
        out.push("framing");
    }
    if has(&["INSULATION"]) {
        out.push("insulation");
    }
    if has(&["PAINT", "COATING", "FLOORING", "FLOOR TILE", "RESILIENT", "CARPET", "CEILING TILE", "ACOUSTICAL"]) {
        out.push("finishes");
    }
    if has(&["GYPSUM", "DRYWALL", "GYP BOARD", "GYP. BOARD"]) {
        out.push("drywall");
    }
    if has(&["DOOR", "HARDWARE", "FRAMES", "WINDOW"]) {
        out.push("openings");
    }
    if has(&["TOILET ACCESSOR", "BATH ACCESSOR", "ACCESSORIES"]) {
        out.push("specialties");
    }
    out
}

/// Every PDF and text file under the paths (folders searched 5 deep), sorted.
fn files_under(paths: &[String]) -> Vec<String> {
    fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<String>) {
        if depth > 5 || out.len() >= MAX_FILES * 4 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
        items.sort();
        let dirs: Vec<&std::path::PathBuf> = items.iter().filter(|p| p.is_dir()).collect();
        // A package exported a folder per revision (`Rev 1-0`, `Rev 1-1`): the latest replaces
        // the others.
        let revs: Vec<(Vec<u32>, &std::path::PathBuf)> = dirs.iter().filter_map(|p| revision(p).map(|r| (r, *p))).collect();
        let latest =
            (revs.len() > 1 && revs.len() == dirs.len()).then(|| revs.iter().max_by(|a, b| a.0.cmp(&b.0)).map(|(_, p)| (*p).clone())).flatten();
        let files: Vec<&std::path::PathBuf> = items
            .iter()
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf") || x.eq_ignore_ascii_case("txt")))
            .collect();
        // A reviewed or stamped copy beside its plain one: the plain one.
        let plain: Vec<&&std::path::PathBuf> = files.iter().filter(|p| !review_copy(p)).collect();
        for f in files.iter().filter(|p| plain.is_empty() || !review_copy(p)) {
            out.push(f.to_string_lossy().to_string());
        }
        for d in dirs {
            if latest.as_ref().is_none_or(|l| l == d) {
                walk(d, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for given in paths.iter().take(64) {
        let p = std::path::Path::new(given.trim());
        if p.is_dir() {
            walk(p, 0, &mut out);
        } else if p.is_file() {
            out.push(given.trim().to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A revision folder's number (`Rev 5-1` → [5, 1], `REV 2` → [2]).
fn revision(p: &std::path::Path) -> Option<Vec<u32>> {
    let name = p.file_name()?.to_string_lossy().to_ascii_uppercase();
    let rest = name.strip_prefix("REV")?.trim_start_matches(['.', ' ', '_']);
    let nums: Vec<u32> = rest.split(['-', '.', ' ', '_']).filter(|x| !x.is_empty()).map(|x| x.parse::<u32>().ok()).collect::<Option<Vec<u32>>>()?;
    (!nums.is_empty()).then_some(nums)
}

/// Whether a file is a reviewed, stamped or marked-up copy (by its name).
fn review_copy(p: &std::path::Path) -> bool {
    let n = p.file_stem().map(|s| s.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
    ["REVIEWED", "REVIEW", "STAMPED", "MARKUP", "MARKED UP", "COMMENTS", "RETURNED"].iter().any(|w| n.contains(w))
}

/// A file's text: a text file as it is, a PDF's pages (`--- page N of M ---` between them).
fn text_of(path: &str) -> std::result::Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > 400_000_000 {
        return Err("file over 400 MB".into());
    }
    if path.to_ascii_lowercase().ends_with(".txt") {
        let mut t = String::from_utf8_lossy(&bytes).to_string();
        t.truncate(t.char_indices().nth(MAX_TEXT).map_or(t.len(), |(i, _)| i));
        return Ok(t);
    }
    super::super::spec_import::pdf_text(&bytes, path).map_err(|e| e.to_string())
}

/// Most pages of a project manual read for its door hardware sets (Division 08 comes well before
/// its last pages; hostile files).
const MAX_MANUAL_PAGES: u32 = 1_500;

/// Whether a file's name says it is a whole specification (`Project Manual.pdf`,
/// `Specifications Combined.pdf`).
fn is_manual(name: &str) -> bool {
    let u = name.to_ascii_uppercase();
    u.ends_with(".PDF") && ["SPECIFICATION", "PROJECT MANUAL", "MANUAL", "SPECS"].iter().any(|w| u.contains(w))
}

/// A project manual's text, its pages up to [`MAX_MANUAL_PAGES`].
fn manual_text(path: &str) -> std::result::Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > 400_000_000 {
        return Err("file over 400 MB".into());
    }
    super::super::spec_import::pdf_text_pages(&bytes, path, MAX_MANUAL_PAGES).map_err(|e| e.to_string())
}

/// Whether a text lists door hardware sets (a set heading followed by its id).
fn has_hardware_sets(text: &str) -> bool {
    let hs = set_headings();
    text.lines().take(2_000_000).any(|l| set_header(&hs, l).is_some())
}

/// Read the trades' facts from the files at `paths`.
pub(crate) fn read(_s: &mut Session, paths: &[String], show_text: usize) -> Read {
    let mut out = Read::default();
    let files = files_under(paths);
    let mut read_n = 0usize;
    // A door, frame or hardware document among them (by its name): a project manual is not read
    // for its hardware sets as well.
    let has_openings = files.iter().any(|f| {
        let p = std::path::Path::new(f);
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let parent = p.parent().and_then(|p| p.parent()).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        trades_of(&format!("{name} {parent}")).contains(&"openings")
    });
    for f in files {
        let name = std::path::Path::new(&f).file_name().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        // The document's trades by its own name and its folder's (a project's export names the
        // package: `Building Concrete Mix/Rev 1/…`).
        let parent = std::path::Path::new(&f)
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut trades = trades_of(&format!("{name} {parent}"));
        // A whole project manual (its name names no trade): its door hardware sets (Q6835), when
        // no door hardware document is given beside it.
        let manual = trades.is_empty() && !has_openings && is_manual(&name);
        if trades.is_empty() && !manual {
            continue;
        }
        if read_n >= MAX_FILES {
            out.unread.push(json!({"file": name, "why": format!("past the {MAX_FILES} files read")}));
            continue;
        }
        read_n += 1;
        let read_text = if manual { manual_text(&f) } else { text_of(&f) };
        if manual && read_text.as_ref().is_ok_and(|t| has_hardware_sets(t)) {
            trades.push("openings");
        }
        let text = match read_text {
            Ok(t) => t,
            Err(e) => {
                out.unread.push(json!({"file": name, "why": e}));
                continue;
            }
        };
        let label = if parent.is_empty() { name.clone() } else { format!("{parent} / {name}") };
        let before = out.facts.len();
        let title = format!("{name} {parent}");
        facts_from(&text, &label, &title, &trades, &mut out.facts);
        let got = out.facts.len() - before;
        let mut fj = json!({"file": label, "trades": trades, "facts": got});
        // A joist document's layout pages: the members each draws (Q6688).
        let tup = title.to_ascii_uppercase();
        if trades.contains(&"framing") && (tup.contains("JOIST") || tup.contains("EWP")) {
            let pages = super::layout::layout_pages(&text);
            let src = |p: u32| {
                let s = format!("submittal {label} p.{p}");
                if tup.contains("SUBMITTAL") { s } else { s.replacen("submittal ", "specification ", 1) }
            };
            let (layouts, errs) = super::layout::read_pages(&f, &pages, &src);
            fj["layouts"] = json!(layouts.iter().map(|l| json!({"source": l.source, "levels": l.levels, "members": l.members.len(), "rows": l.rows.len(), "scale_from": l.scale_from})).collect::<Vec<_>>());
            if !errs.is_empty() {
                out.unread.push(json!({"file": label, "why": format!("layout pages: {}", errs.join("; "))}));
            }
            out.layouts.extend(layouts);
            out.layouts.truncate(super::layout::MAX_LAYOUTS);
        }
        if show_text > 0 {
            fj["text"] = json!(text.chars().take(show_text).collect::<String>());
        }
        out.files.push(fj);
    }
    out.facts = keep_latest(std::mem::take(&mut out.facts));
    out.facts.truncate(MAX_FACTS);
    out
}

/// A submittal's number in a file's name (`#033000-5.1`): its base (`033000-5`) and revision (1).
pub(crate) fn submittal_number(text: &str) -> Option<(String, u32)> {
    let i = text.find('#')?;
    let tok: String = text.get(i + 1..)?.chars().take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.').collect();
    let tok = tok.trim_end_matches(['.', '-']);
    if !tok.contains('-') || !tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    match tok.rsplit_once('.') {
        Some((base, rev)) if base.contains('-') => Some((base.to_string(), rev.parse().unwrap_or(0))),
        _ => Some((tok.to_string(), 0)),
    }
}

/// One fact per thing (key and scope): the latest revision's (a submittal's number), else the
/// last file's read.
fn keep_latest(facts: Vec<Fact>) -> Vec<Fact> {
    let mut by: BTreeMap<(String, String), (usize, Fact)> = BTreeMap::new();
    let rev = |f: &Fact| submittal_number(&f.source).map_or(0, |(_, r)| r);
    for (i, f) in facts.into_iter().enumerate() {
        let k = (f.key.clone(), f.scope.clone());
        // The same document read twice (a reviewed copy beside it): the later file wins whole,
        // unless the one kept is a later revision of its submittal.
        if let Some((_, old)) = by.get(&k)
            && rev(old) > rev(&f)
        {
            continue;
        }
        by.insert(k, (i, f));
    }
    let mut v: Vec<(usize, Fact)> = by.into_values().collect();
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, f)| f).collect()
}

/// The document a fact's source names (`submittal <file> p.3` → `<file>`).
fn document_of(source: &str) -> &str {
    let s = source.strip_prefix("submittal ").or_else(|| source.strip_prefix("specification ")).unwrap_or(source);
    match s.rsplit_once(" p.") {
        Some((doc, page)) if !page.is_empty() && page.chars().all(|c| c.is_ascii_digit()) => doc,
        _ => s,
    }
}

/// Keep the facts in the spec (Q6626): what was read adds to what the spec already keeps, it
/// never clears another trade's or another document's facts. A kept fact gives way to one just
/// read of the same key and scope (unless the kept one is a later revision of its submittal), and
/// a document read again replaces its own earlier facts whole. `replace` (an explicit request)
/// clears every kept fact first. How many facts the spec keeps now.
pub(crate) fn store(sp: &mut BuildingSpec, read: &Read, replace: bool) -> usize {
    let mut t = if sp.trades.is_object() { sp.trades.clone() } else { json!({}) };
    let file_of = |v: &Value| v.get("file").and_then(Value::as_str).unwrap_or_default().to_string();
    let read_now: BTreeSet<String> = read.files.iter().map(file_of).filter(|f| !f.is_empty()).collect();
    let (kept, kept_files): (Vec<Fact>, Vec<Value>) = if replace {
        (Vec::new(), Vec::new())
    } else {
        let kept = facts_of(sp).into_iter().filter(|f| !read_now.contains(document_of(&f.source))).collect();
        let files = t
            .get("read")
            .and_then(Value::as_array)
            .map(|a| a.iter().take(MAX_FILES).filter(|v| !read_now.contains(&file_of(v))).cloned().collect())
            .unwrap_or_default();
        (kept, files)
    };
    let mut all = kept;
    all.extend(read.facts.iter().cloned());
    let mut all = keep_latest(all);
    // Over the cap: the oldest kept give way.
    if all.len() > MAX_FACTS {
        all.drain(..all.len() - MAX_FACTS);
    }
    let mut files = kept_files;
    files.extend(read.files.iter().cloned());
    if files.len() > MAX_FILES {
        files.drain(..files.len() - MAX_FILES);
    }
    t["facts"] = Value::Array(all.iter().map(Fact::to_json).collect());
    t["read"] = Value::Array(files);
    // The layouts: those of the documents read now replace their earlier reading.
    let mut layouts: Vec<super::layout::Layout> =
        if replace { Vec::new() } else { super::layout::layouts_of(sp).into_iter().filter(|l| !read_now.contains(document_of(&l.source))).collect() };
    layouts.extend(read.layouts.iter().cloned());
    if layouts.len() > super::layout::MAX_LAYOUTS {
        layouts.drain(..layouts.len() - super::layout::MAX_LAYOUTS);
    }
    if layouts.is_empty() {
        if let Some(o) = t.as_object_mut() {
            o.remove("layouts");
        }
    } else {
        t["layouts"] = Value::Array(layouts.iter().map(super::layout::Layout::to_json).collect());
    }
    sp.trades = t;
    all.len()
}

/// The page a byte offset of the text is on (`--- page N of M ---` markers).
fn page_at(text: &str, at: usize) -> Option<usize> {
    let head = text.get(..at.min(text.len()))?;
    let i = head.rfind("--- page ")?;
    let rest = head.get(i + 9..)?;
    rest.split_whitespace().next()?.parse().ok()
}

/// A number with its fraction (`1/2`, `3 1/2`, `11 7/8`, `4.5`) at the end of `s`.
fn tail_number(s: &str) -> Option<f64> {
    let tail: String = s
        .trim_end()
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '/' | ' ' | '.' | '-'))
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let tail = tail.trim().replace('-', " ");
    whole_and_fraction(&tail)
}

/// The number the last words of `t` make: a whole number, a fraction, or a whole number and a
/// fraction (`6`, `5/8`, `11 7/8`); a number before a whole number is another number (`1 6`: 6).
pub(super) fn whole_and_fraction(t: &str) -> Option<f64> {
    let parts: Vec<&str> = t.split_whitespace().collect();
    let last = *parts.last()?;
    let frac = |p: &str| -> Option<f64> {
        let (a, b) = p.split_once('/')?;
        let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
        (b > 0.0).then(|| a / b)
    };
    let v = match frac(last) {
        Some(f) => {
            f + parts.len().checked_sub(2).and_then(|i| parts.get(i)).and_then(|w| w.parse::<f64>().ok()).filter(|w| w.fract() == 0.0).unwrap_or(0.0)
        }
        None => last.parse::<f64>().ok()?,
    };
    v.is_finite().then_some(v)
}

/// Feet and inches as printed (`4'-0"`, `4'`, `18"`), in feet.
pub(super) fn feet_inches(s: &str) -> Option<f64> {
    let t = s.trim().replace(['’', '′'], "'").replace(['”', '″'], "\"");
    if let Some((f, rest)) = t.split_once('\'') {
        let ft: f64 = f.trim().parse().ok()?;
        let inch = rest.trim().trim_start_matches('-').trim().trim_end_matches('"').trim();
        let inch = if inch.is_empty() { 0.0 } else { tail_number(inch).unwrap_or(0.0) };
        return Some(ft + inch / 12.0);
    }
    let inch = t.strip_suffix('"')?;
    tail_number(inch).map(|v| v / 12.0)
}

/// The most frequent value of a list (ties: the first seen), and how often.
fn most_common(vals: &[(f64, String)]) -> Option<(f64, String, usize)> {
    let mut counts: Vec<(f64, String, usize)> = Vec::new();
    for (v, q) in vals {
        match counts.iter_mut().find(|c| (c.0 - v).abs() < 1e-6) {
            Some(c) => c.2 += 1,
            None => counts.push((*v, q.clone(), 1)),
        }
    }
    counts.into_iter().max_by(|a, b| a.2.cmp(&b.2).then(std::cmp::Ordering::Greater))
}

/// The facts a document's text gives for its trades.
fn facts_from(text: &str, label: &str, title: &str, trades: &[&str], out: &mut Vec<Fact>) {
    let src = |at: usize| match page_at(text, at) {
        Some(p) => format!("submittal {label} p.{p}"),
        None => format!("submittal {label}"),
    };
    // A specification section names itself so.
    let src = |at: usize| {
        let s = src(at);
        if title.to_ascii_uppercase().contains("SUBMITTAL") || label.to_ascii_uppercase().contains("SUBMITTAL") {
            s
        } else {
            s.replacen("submittal ", "specification ", 1)
        }
    };
    let up = text.to_ascii_uppercase();
    let lines: Vec<(usize, &str)> = {
        let mut v = Vec::new();
        let mut at = 0usize;
        for l in text.split('\n').take(400_000) {
            v.push((at, l));
            at += l.len() + 1;
        }
        v
    };
    let tup = title.to_ascii_uppercase();
    if trades.contains(&"concrete") {
        concrete_facts(text, &up, &lines, &tup, &src, out);
    }
    if trades.contains(&"framing") {
        framing_facts(&lines, &tup, &src, out);
    }
    if trades.contains(&"finishes") {
        finish_facts(&lines, &tup, &src, out);
    }
    if trades.contains(&"insulation") {
        let mut rs: Vec<(f64, String)> = Vec::new();
        for (at, l) in &lines {
            let u = l.to_ascii_uppercase();
            let mut rest = u.as_str();
            while let Some(i) = rest.find("R-") {
                let num: String = rest.get(i + 2..).unwrap_or_default().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                let num = num.trim_end_matches('.').to_string();
                if let Ok(v) = num.parse::<f64>()
                    && (3.0..=60.0).contains(&v)
                    && rs.iter().all(|(x, _)| (x - v).abs() > 1e-6)
                {
                    rs.push((v, src(*at)));
                    out.push(Fact::new("insulation.r_value", format!("R-{num}"), Some(v), &src(*at), l));
                }
                rest = rest.get(i + 2..).unwrap_or_default();
            }
        }
    }
    if trades.contains(&"openings") {
        hardware_facts(&lines, &src, out);
    }
    if trades.contains(&"specialties") {
        accessory_facts(&lines, &tup, &src, out);
    }
}

fn concrete_facts(text: &str, up: &str, lines: &[(usize, &str)], title: &str, src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    // Strength: the most named `NNNN PSI` of 2500-10000 in a mix document. A site's or a
    // utility's mix (paving, curbs, structures outside) is its own, not the building's.
    // A mix document says so in its title (a specification section names many strengths, for
    // many things).
    let mixdoc = title.contains("MIX");
    let _ = up;
    let site = ["SITE", "UTILITY", "PAVING", "SIDEWALK", "CURB"].iter().any(|w| title.contains(w));
    // Each mix submittal is its own mix (its revisions replace it): scoped by its number.
    let number = submittal_number(title).map(|(base, _)| base).unwrap_or_default();
    let scope_text = format!("{}{number}", if site { "site " } else { "" });
    let scope = scope_text.as_str();
    if mixdoc {
        let mut psis: Vec<(f64, String)> = Vec::new();
        let mut mix_line: Option<(usize, String)> = None;
        for (at, l) in lines {
            let u = l.to_ascii_uppercase();
            let compact = u.replace(' ', "");
            let mut rest = compact.as_str();
            while let Some(i) = rest.find("PSI") {
                let num: String =
                    rest.get(..i).unwrap_or_default().chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect();
                if let Ok(v) = num.parse::<f64>()
                    && (2500.0..=10_000.0).contains(&v)
                {
                    psis.push((v, format!("{}|{}", src(*at), l.trim())));
                    if mix_line.is_none() && (u.contains("SLAB") || u.contains("SK") || u.contains("MIX")) {
                        mix_line = Some((*at, l.trim().to_string()));
                    }
                }
                rest = rest.get(i + 3..).unwrap_or_default();
            }
        }
        if let Some((v, q, _)) = most_common(&psis) {
            let (s, quote) = q.split_once('|').unwrap_or((&q, ""));
            out.push(Fact::new("concrete.strength_psi", format!("{} psi", v.round()), Some(v), s, quote).scoped(scope));
        }
        if let Some((at, l)) = mix_line {
            out.push(Fact::new("concrete.mix", l.clone(), None, &src(at), &l).scoped(scope));
        }
    }
    // Post-tensioning.
    if let Some(i) = up.find("POST-TENSION").or_else(|| up.find("POST TENSION")).or_else(|| up.find("TENDON")) {
        let q = text.get(i..(i + 60).min(text.len())).unwrap_or_default().lines().next().unwrap_or_default().to_string();
        out.push(Fact::new("concrete.pt", "post-tensioned", None, &src(i), &q));
    }
    for (at, l) in lines {
        let u = l.to_ascii_uppercase().replace(['”', '″'], "\"").replace(['’', '′'], "'");
        // Strand: `1/2" DIAMETER, SEVEN WIRE` (a text copy can lose the slash: `1 2"`).
        if (u.contains("SEVEN WIRE") || u.contains("7-WIRE") || u.contains("7 WIRE") || u.contains("STRAND"))
            && u.contains('"')
            && let Some(q) = u.find('"')
        {
            let head = u.get(..q).unwrap_or_default();
            let lost_slash = head.trim_end().ends_with(" 1 2") || head.trim_end() == "1 2";
            let v = if lost_slash { Some(0.5) } else { tail_number(head) };
            if let Some(v) = v.filter(|v| [0.375, 0.5, 0.6].iter().any(|s| (s - v).abs() < 1e-6)) {
                out.push(Fact::new("concrete.strand_in", format!("{}\" strand", num_text(v)), Some(v), &src(*at), l));
            }
        }
        // Chairs: `CHAIRS @ 4'-0" O.C.`, `CHAIR SPACING SHALL BE 4'-0" MAX`.
        if u.contains("CHAIR")
            && let Some(v) = spacing_after(&u, &["CHAIRS @", "CHAIR SPACING SHALL BE", "CHAIRS AT", "CHAIR SPACING"])
            && (1.0..=10.0).contains(&v)
        {
            out.push(Fact::new("concrete.chair_spacing_ft", format!("{}' o.c.", num_text(v)), Some(v), &src(*at), l));
        }
        // Tendon spacing: `TENDONS @ 4'-0" O.C.`.
        if u.contains("TENDON")
            && u.contains("O.C")
            && let Some(v) = spacing_after(&u, &["TENDONS @", "TENDONS AT", "TENDON SPACING"])
            && (1.0..=30.0).contains(&v)
        {
            out.push(Fact::new("concrete.tendon_spacing_ft", format!("{}' o.c.", num_text(v)), Some(v), &src(*at), l));
        }
        // Vapor barrier: `15 MIL` beside VAPOR.
        if let Some(v) = vapor_mil(&u) {
            out.push(Fact::new("concrete.vapor_mil", format!("{} mil", num_text(v)), Some(v), &src(*at), l));
        }
        // Slab thickness: `5" SLAB`, `5" THICK SLAB`, `SLAB THICKNESS = 5"`.
        if u.contains("SLAB")
            && u.contains('"')
            && let Some(v) = slab_inches(&u)
        {
            out.push(Fact::new("concrete.slab_thickness_in", format!("{}\" slab", num_text(v)), Some(v), &src(*at), l));
        }
        // Welded wire: `6x6-W2.9xW2.9`.
        if let Some(st) = wire_style(&u) {
            out.push(Fact::new("concrete.mesh", st, None, &src(*at), l));
        }
        // Gypsum underlayment thickness.
        if u.contains("UNDERLAYMENT")
            && u.contains('"')
            && let Some(q) = u.find('"')
            && let Some(v) = tail_number(u.get(..q).unwrap_or_default()).filter(|v| (0.25..=3.0).contains(v))
        {
            out.push(Fact::new("concrete.underlayment_in", format!("{}\" underlayment", num_text(v)), Some(v), &src(*at), l));
        }
    }
}

/// A vapor barrier's mils in a line (upper case): `15 MIL` beside VAPOR (`10-MIL VAPOR
/// RETARDER`).
fn vapor_mil(u: &str) -> Option<f64> {
    if !u.contains("VAPOR") {
        return None;
    }
    let i = u.find("MIL")?;
    let num: String =
        u.get(..i)?.trim_end().trim_end_matches('-').chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect();
    num.parse::<f64>().ok().filter(|v| (4.0..=40.0).contains(v))
}

/// What one of the drawings' notes says of the slab on grade under the lowest storey: its vapor
/// barrier (`15 MIL VAPOR BARRIER`), its welded wire (`6x6 W2.9xW2.9 WWR`) and its granular base
/// (`6" CRUSHED STONE BASE`), each from `source` (the sheet).
pub(crate) fn slab_note_facts(text: &str, source: &str) -> Vec<Fact> {
    let u = text.to_ascii_uppercase().replace(['\u{201d}', '\u{2033}'], "\"").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = Vec::new();
    if let Some(v) = vapor_mil(&u) {
        out.push(Fact::new("concrete.vapor_mil", format!("{} mil", num_text(v)), Some(v), source, text));
    }
    if let Some(st) = wire_style(&u) {
        out.push(Fact::new("concrete.mesh", st, None, source, text));
    }
    if let Some((v, what)) = super::super::floorasm::base_of(text) {
        out.push(Fact::new("concrete.base_in", format!("{}\" {what}", num_text(v)), Some(v), source, text));
    }
    out
}

/// The slab on grade's facts the drawings' notes give it (the spec's floor notes for the lowest
/// storey, structural sheets first): its vapor barrier, welded wire and granular base, the first
/// note to give each. A key the trades' documents already give is theirs (a submittal or a
/// specification section beats a drawing's note).
pub(crate) fn slab_notes_facts(sp: &BuildingSpec, have: &[Fact]) -> Vec<Fact> {
    let lowest = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && !super::super::wallgen::roof_level(&sp.levels, &l.name))
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    let Some(lowest) = lowest else { return Vec::new() };
    let mut out: Vec<Fact> = Vec::new();
    for n in sp.floor_notes_of(&lowest.name).into_iter().take(64) {
        let src = if n.source.is_empty() { format!("{} floor notes", lowest.name) } else { n.source.clone() };
        for f in slab_note_facts(&n.text, &src) {
            if !have.iter().chain(out.iter()).any(|h| h.key == f.key) {
                out.push(f);
            }
        }
    }
    out
}

/// The spacing printed after one of `leads` (`4'-0"`, `48"`), feet.
fn spacing_after(u: &str, leads: &[&str]) -> Option<f64> {
    for lead in leads {
        if let Some(i) = u.find(lead) {
            let rest = u.get(i + lead.len()..)?.trim_start();
            let tok: String = rest.chars().take_while(|c| c.is_ascii_digit() || matches!(c, '\'' | '"' | '-' | ' ' | '/' | '.')).collect();
            let tok = tok.trim().trim_end_matches('-').trim();
            if let Some(v) = feet_inches(tok).or_else(|| feet_inches(&format!("{tok}\""))) {
                return Some(v);
            }
        }
    }
    None
}

/// A slab thickness in a line (`5" SLAB`, `5" THICK SLAB`, `SLAB THICKNESS: 5"`), inches.
fn slab_inches(u: &str) -> Option<f64> {
    for pat in ["\" SLAB", "\" THICK SLAB", "\" CONCRETE SLAB", "\" PT SLAB", "\" POST-TENSIONED SLAB", "\" THK SLAB"] {
        if let Some(i) = u.find(pat) {
            let v = tail_number(u.get(..i)?)?;
            if (3.0..=16.0).contains(&v) {
                return Some(v);
            }
        }
    }
    let i = u.find("SLAB THICKNESS")?;
    let rest = u.get(i + 14..)?;
    let q = rest.find('"')?;
    let v = tail_number(rest.get(..q)?)?;
    (3.0..=16.0).contains(&v).then_some(v)
}

/// A welded wire style in a line (`6X6-W2.9XW2.9`).
fn wire_style(u: &str) -> Option<String> {
    let c: Vec<char> = u.chars().collect();
    for i in 0..c.len() {
        let rest: String = c.get(i..(i + 24).min(c.len()))?.iter().collect();
        let mut it = rest.splitn(2, 'X');
        let (Some(a), Some(b)) = (it.next(), it.next()) else { continue };
        if a.is_empty() || !a.chars().all(|x| x.is_ascii_digit()) || a.len() > 2 || i > 0 && c.get(i - 1).is_some_and(char::is_ascii_digit) {
            continue;
        }
        let b2: String = b.chars().take_while(|x| x.is_ascii_digit()).collect();
        let after = b.get(b2.len()..).unwrap_or_default();
        if b2.is_empty() || !(after.starts_with("-W") || after.starts_with(" W") || after.starts_with("W")) {
            continue;
        }
        let gauges: String = after.trim_start_matches(['-', ' ']).chars().take_while(|x| x.is_ascii_alphanumeric() || *x == '.').collect();
        if gauges.starts_with('W') && gauges.contains("XW") {
            return Some(format!("{a}x{b2}-{}", gauges.replace("XW", "xW")));
        }
    }
    None
}

fn framing_facts(lines: &[(usize, &str)], title: &str, src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    let joist_doc = title.contains("JOIST") || title.contains("EWP");
    let truss_doc = title.contains("TRUSS");
    // A girder's stud pack a framing section or truss document calls for (Q6754).
    super::bearings::line_facts(lines, src, out);
    // The stud packs at wall intersections, corners and engineered headers' jambs (Q6792).
    super::wallpacks::line_facts(lines, src, out);
    if joist_doc {
        let at = lines.first().map_or(0, |l| l.0);
        out.push(Fact::new("framing.floor_framing", "I-joists", None, &src(at), title.trim()));
        // The whole document's, then each floor's its layout headings name (`2ND FLOOR FRAMING`):
        // a building's floors can be framed with joists of different depths.
        joist_layout_facts(lines, src, "", out);
        let under = line_levels(lines, src);
        let codes: BTreeSet<&String> = under.iter().flatten().collect();
        for code in codes.into_iter().take(64) {
            let mine: Vec<(usize, &str)> = lines.iter().zip(&under).filter(|(_, u)| u.contains(code)).map(|(l, _)| *l).collect();
            joist_layout_facts(&mine, src, &level_scope(code), out);
        }
    }
    if truss_doc {
        let at = lines.first().map_or(0, |l| l.0);
        out.push(Fact::new("framing.roof_framing", "trusses", None, &src(at), title.trim()));
        let mut spacings: Vec<(f64, String)> = Vec::new();
        let mut qty = 0.0;
        let mut q_src = String::new();
        // The number just after a label anywhere in a row (`Ply: 1   Qty: 2`).
        let after = |u: &str, label: &str| -> Option<f64> {
            let i = u.find(label)?;
            let rest = u.get(i + label.len()..)?.trim_start();
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            num.parse::<f64>().ok()
        };
        for (at, l) in lines {
            let u = l.trim().to_ascii_uppercase();
            if let Some(v) = after(&u, "SPACING:").filter(|v| (12.0..=96.0).contains(v)) {
                spacings.push((v, format!("{}|{}", src(*at), l.trim())));
            }
            if let Some(v) = after(&u, "QTY:").filter(|v| (1.0..=500.0).contains(v)) {
                qty += v;
                if q_src.is_empty() {
                    q_src = src(*at);
                }
            }
        }
        if let Some((v, q, _)) = most_common(&spacings) {
            let (s, quote) = q.split_once('|').unwrap_or((&q, ""));
            out.push(Fact::new("framing.truss_spacing_in", format!("{}\" o.c.", num_text(v)), Some(v), s, quote));
        }
        if qty > 0.0 {
            out.push(Fact::new("framing.trusses_listed", format!("{qty} trusses"), Some(qty), &q_src, "the truss designs' Qty"));
        }
    }
}

/// The scope of a fact about one level only (`level:2`): the set's level code.
pub(crate) fn level_scope(code: &str) -> String {
    format!("{LEVEL_SCOPE}{}", code.trim())
}

/// The prefix of a fact's scope that keeps it to one level.
pub(crate) const LEVEL_SCOPE: &str = "level:";

/// The level a fact is kept to (`level:2` → `2`), if it is.
pub(crate) fn scope_level(f: &Fact) -> Option<&str> {
    f.scope.strip_prefix(LEVEL_SCOPE).map(str::trim).filter(|c| !c.is_empty())
}

/// The levels a heading of a joist layout names, as the set's level codes: `2ND FLOOR FRAMING`,
/// `Level: THIRD & FOURTH FLOOR FRAMING`, `LEVEL 2 JOIST LAYOUT` (a short line about the framing,
/// never a layout's label or a note's sentence).
pub(super) fn heading_levels(line: &str) -> Option<Vec<String>> {
    let u = line.trim().to_ascii_uppercase();
    if u.is_empty() || u.len() > 80 || u.contains('@') {
        return None;
    }
    let about = cadaddy_mepfix::wordrules::words("framing.layout_heading_words").iter().any(|w| u.contains(w)) || u.starts_with("LEVEL");
    if !about {
        return None;
    }
    let mut codes: Vec<String> = Vec::new();
    for c in cadaddy_mepfix::sheet_reader::detect_levels(&u) {
        if c != "T" && !codes.contains(&c) {
            codes.push(c);
        }
    }
    (!codes.is_empty()).then_some(codes)
}

/// The levels each line of a joist layout is under: the floor its page's headings name; on a page
/// whose headings name different floors, the last heading above the line (the page's first for
/// the lines over it); none on a page with no heading.
fn line_levels(lines: &[(usize, &str)], src: &dyn Fn(usize) -> String) -> Vec<Vec<String>> {
    let heads: Vec<Option<Vec<String>>> = lines.iter().map(|(_, l)| heading_levels(l)).collect();
    let pages: Vec<String> = lines.iter().map(|(at, _)| src(*at)).collect();
    let mut out: Vec<Vec<String>> = vec![Vec::new(); lines.len()];
    let mut start = 0usize;
    while start < lines.len() {
        let page = pages.get(start).cloned().unwrap_or_default();
        let len = pages.iter().skip(start).take_while(|p| **p == page).count().max(1);
        let on: Vec<&Vec<String>> = heads.iter().skip(start).take(len).flatten().collect();
        if let Some(first) = on.first().copied() {
            let one = on.iter().all(|h| *h == first);
            let mut cur = first.clone();
            for (h, slot) in heads.iter().skip(start).take(len).zip(out.iter_mut().skip(start)) {
                if !one && let Some(h) = h {
                    cur = h.clone();
                }
                *slot = cur.clone();
            }
        }
        start += len;
    }
    out
}

/// A joist layout's facts from its lines: the spacing, depth, series and quantities its labels
/// and material list give, each kept to `scope` (a level's, or the whole document's when empty).
fn joist_layout_facts(lines: &[(usize, &str)], src: &dyn Fn(usize) -> String, scope: &str, out: &mut Vec<Fact>) {
    let fact = |key: &str, value: String, number: Option<f64>, s: &str, quote: &str| Fact::new(key, value, number, s, quote).scoped(scope);
    let mut spacings: Vec<(f64, String)> = Vec::new();
    let mut listed: BTreeMap<String, f64> = BTreeMap::new();
    let mut listed_src = String::new();
    let mut depths: Vec<(f64, String)> = Vec::new();
    let mut material: Vec<(String, String, f64, f64, String, String)> = Vec::new();
    for (at, l) in lines {
        let u = l.trim().to_ascii_uppercase().replace(['”', '″'], "\"");
        // A layout's labels: `A1 - 12 @ 16"`, `A4- 12 @ 16"`: 12 joists of mark A4 at 16"
        // (a row of the text can hold several).
        let labels = layout_labels(&u);
        for (mark, n, spv) in &labels {
            *listed.entry(mark.clone()).or_default() += n;
            spacings.push((*spv, format!("{}|{mark}- {n} @ {spv}\"", src(*at))));
            if listed_src.is_empty() {
                listed_src = src(*at);
            }
        }
        if !labels.is_empty() {
            continue;
        }
        // A material list's row: mark, product, width, depth, quantity (plies and the pieces
        // they make), length (`A4   XJ 40   2.5   14   30   16-0-0`).
        if let Some((mark, product, depth, pieces)) = material_row(l) {
            material.push((mark, product, depth, pieces, src(*at), l.trim().to_string()));
            continue;
        }
        if (u.contains("O.C") || u.contains(" OC"))
            && let Some(q) = u.find('"')
            && let Some(v) = tail_number(u.get(..q).unwrap_or_default()).filter(|v| [12.0, 16.0, 19.2, 24.0].iter().any(|s| (s - v).abs() < 1e-6))
        {
            spacings.push((v, format!("{}|{}", src(*at), l.trim())));
        }
        for d in [9.5, 11.875, 14.0, 16.0, 18.0, 20.0, 24.0] {
            let txt = inches_text(d);
            if u.contains(&txt) && (u.contains("JOIST") || u.trim() == txt) {
                depths.push((d, format!("{}|{}", src(*at), l.trim())));
            }
        }
    }
    if let Some((v, q, _)) = most_common(&spacings) {
        let (s, quote) = q.split_once('|').unwrap_or((&q, ""));
        out.push(fact("framing.joist_spacing_in", format!("{}\" o.c.", num_text(v)), Some(v), s, quote));
    }
    // The material list's joists: the marks the layout labels (its beams and blocking are
    // other marks).
    if !listed.is_empty() {
        material.retain(|m| listed.contains_key(&m.0));
    }
    // The depth and series the material list gives (by its pieces), else the depth named
    // most beside the joists.
    let mut by_depth: Vec<(f64, f64, String)> = Vec::new();
    for m in &material {
        match by_depth.iter_mut().find(|x| (x.0 - m.2).abs() < 1e-6) {
            Some(x) => x.1 += m.3,
            None => by_depth.push((m.2, m.3, format!("{}|{}", m.4, m.5))),
        }
    }
    let heaviest = by_depth.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(d, _, q)| (d, q));
    if let Some((v, q)) = heaviest.or_else(|| most_common(&depths).map(|(v, q, _)| (v, q))) {
        let (s, quote) = q.split_once('|').unwrap_or((&q, ""));
        out.push(fact("framing.joist_depth_in", inches_text(v), Some(v), s, quote));
    }
    let mut series: BTreeMap<String, f64> = BTreeMap::new();
    for m in &material {
        *series.entry(m.1.clone()).or_default() += m.3;
    }
    if let Some((name, _)) = series.iter().max_by(|a, b| a.1.total_cmp(b.1))
        && let Some(m) = material.iter().find(|m| &m.1 == name)
    {
        out.push(fact("framing.joist_series", name.clone(), None, &m.4, &m.5));
    }
    if !material.is_empty() {
        let total: f64 = material.iter().map(|m| m.3).sum();
        let mut by: BTreeMap<String, f64> = BTreeMap::new();
        for m in &material {
            *by.entry(m.0.clone()).or_default() += m.3;
        }
        let marks = by.iter().map(|(m, n)| format!("{m} {n}")).collect::<Vec<_>>().join(", ");
        let first = material.first().map(|m| m.4.clone()).unwrap_or_default();
        out.push(fact("framing.joists_material", format!("{total} pieces ({marks})"), Some(total), &first, "the material list's quantities"));
    }
    if !listed.is_empty() {
        let total: f64 = listed.values().sum();
        let marks = listed.iter().map(|(m, n)| format!("{m} {n}")).collect::<Vec<_>>().join(", ");
        out.push(fact(
            "framing.joists_listed",
            format!("{total} joists ({marks})"),
            Some(total),
            &listed_src,
            "the layout's labels (mark - count @ spacing)",
        ));
    }
}

/// Whether a word is a framing mark (`A4`, `B12`, `T01`): letters then digits, short.
fn is_mark(w: &str) -> bool {
    let w = w.trim();
    (2..=6).contains(&w.len())
        && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && w.chars().any(|c| c.is_ascii_digit())
        && w.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A layout's labels in a row: `A4- 12 @ 16"`, `A1 - 12 @ 16"`: (mark, count, spacing).
pub(super) fn layout_labels(u: &str) -> Vec<(String, f64, f64)> {
    let mut out = Vec::new();
    for (i, _) in u.match_indices('@').take(200) {
        let left = u.get(..i).unwrap_or_default().trim_end();
        let n: String = left.chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect();
        let Ok(count) = n.parse::<f64>() else { continue };
        let left = left.get(..left.len() - n.len()).unwrap_or_default().trim_end();
        let Some(left) = left.strip_suffix('-') else { continue };
        let left = left.trim_end();
        let mark: String = left.chars().rev().take_while(char::is_ascii_alphanumeric).collect::<String>().chars().rev().collect();
        if !is_mark(&mark) || !(1.0..=500.0).contains(&count) {
            continue;
        }
        let right = u.get(i + 1..).unwrap_or_default().trim_start();
        let sp: String = right.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if !right.get(sp.len()..).unwrap_or_default().trim_start().starts_with('"') {
            continue;
        }
        if let Ok(v) = sp.parse::<f64>().map(|v| v.clamp(4.0, 96.0)) {
            out.push((mark, count, v));
        }
    }
    out
}

/// A material list's row (`A4   XJ 40   2.5   14   30   16-0-0`): mark, product, depth
/// (inches) and pieces (the last count before the length: plies' pieces when given).
fn material_row(line: &str) -> Option<(String, String, f64, f64)> {
    let cells: Vec<&str> = line.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect();
    let length_cell = |c: &str| {
        let p: Vec<&str> = c.split('-').collect();
        p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.chars().all(|ch| ch.is_ascii_digit()))
    };
    let last = cells.len().checked_sub(1)?;
    if !length_cell(cells.get(last)?) {
        return None;
    }
    let k = (0..last).find(|&k| {
        cells.get(k).is_some_and(|c| is_mark(c)) && cells.get(k + 1).is_some_and(|c| c.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic()))
    })?;
    let nums: Vec<f64> = cells.get(k + 2..last)?.iter().map(|c| c.parse::<f64>().ok()).collect::<Option<Vec<f64>>>()?;
    if nums.len() < 3 {
        return None;
    }
    let depth = *nums.get(1)?;
    let pieces = *nums.last()?;
    let (mark, product) = ((*cells.get(k)?).to_string(), (*cells.get(k + 1)?).to_string());
    ((4.0..=48.0).contains(&depth) && (1.0..=100_000.0).contains(&pieces)).then_some((mark, product, depth, pieces))
}

/// The coats a paint text names (`two (2) coats`, `3 finish coats`), if it names them.
fn coats_named(upper: &str) -> Option<f64> {
    for (w, n) in [("ONE", 1.0), ("TWO", 2.0), ("THREE", 3.0), ("1", 1.0), ("2", 2.0), ("3", 3.0)] {
        for pat in [format!("{w} COATS"), format!("{w} (2) COATS"), format!("{w} FINISH COATS"), format!("({w}) COATS")] {
            if upper.contains(&pat) && !(w == "TWO" && pat.contains("(2)") && n != 2.0) {
                return Some(n);
            }
        }
    }
    None
}

/// A lettered paragraph's label (`A.`, `C. `): the text after it, when the line starts one.
fn lettered(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let mut c = t.chars();
    let (a, dot) = (c.next()?, c.next()?);
    let rest = t.get(2..)?;
    (a.is_ascii_uppercase() && dot == '.' && rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// The paint systems of a painting section's schedule (Q6775): each lettered paragraph whose
/// title names a substrate (`Interior Gypsum Board Walls (...)`, `Interior Metals`, the
/// substrates' words in the rules' `finishes.paint_substrates`) and its coats, as a
/// `finishes.paint_system` fact scoped to the substrate and the surface it names (`walls`,
/// `ceilings`); the first paragraph of a scope gives it. A primer the section calls for counts
/// as a coat, as for the section's coats.
fn paint_systems(lines: &[(usize, &str)], primer: bool, src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    let rules = super::Rules::default();
    let substrates: Vec<(String, Vec<String>)> = rules
        .list("finishes.paint_substrates")
        .iter()
        .take(32)
        .filter_map(|v| {
            let name = v.get("name")?.as_str()?.trim().to_ascii_lowercase();
            let words: Vec<String> = v.get("words")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(32).collect();
            (!name.is_empty() && !words.is_empty()).then_some((name, words))
        })
        .collect();
    if substrates.is_empty() {
        return;
    }
    // The paragraphs: a lettered line to the next lettered line or article heading.
    let mut paras: Vec<(usize, String, String)> = Vec::new(); // at, title line, all its text
    for (at, l) in lines.iter().take(400_000) {
        let t = l.trim();
        let article = t.split_whitespace().next().is_some_and(|w| w.contains('.') && w.chars().all(|c| c.is_ascii_digit() || c == '.'))
            || t.to_ascii_uppercase().starts_with("PART ");
        if let Some(rest) = lettered(l) {
            if paras.len() >= 2_000 {
                break;
            }
            paras.push((*at, rest.to_string(), rest.to_ascii_uppercase()));
        } else if article {
            paras.push((*at, String::new(), String::new()));
        } else if let Some(p) = paras.last_mut().filter(|p| !p.1.is_empty() && p.2.len() < 4_000) {
            p.2.push(' ');
            p.2.push_str(&t.to_ascii_uppercase());
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (at, title, text) in paras.iter().filter(|p| !p.1.is_empty()) {
        // Its title: the words before the product in brackets or the sentence's end.
        let head = title.split(['(', '.', ':']).next().unwrap_or_default().trim().to_ascii_uppercase();
        let Some((name, _)) = substrates.iter().find(|(_, words)| words.iter().any(|w| head.contains(w.as_str()))) else { continue };
        let Some(n) = coats_named(text) else { continue };
        let surface = if head.contains("WALL") {
            " walls"
        } else if head.contains("CEILING") {
            " ceilings"
        } else {
            ""
        };
        let scope = format!("{name}{surface}");
        if !seen.insert(scope.clone()) {
            continue;
        }
        let total = n + if primer { 1.0 } else { 0.0 };
        let value = format!("{} coats on {scope}{}", num_text(total), if primer { " (a primer and the finish coats)" } else { "" });
        out.push(Fact::new("finishes.paint_system", value, Some(total), &src(*at), title).scoped(&scope));
    }
}

fn finish_facts(lines: &[(usize, &str)], title: &str, src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    if title.contains("PAINT") || title.contains("COATING") {
        let mut coats: Vec<(f64, String)> = Vec::new();
        let mut primer = false;
        for (at, l) in lines {
            let u = l.to_ascii_uppercase();
            primer |= u.contains("PRIMER");
            for (w, n) in [("ONE", 1.0), ("TWO", 2.0), ("THREE", 3.0), ("1", 1.0), ("2", 2.0), ("3", 3.0)] {
                for pat in [format!("{w} COATS"), format!("{w} (2) COATS"), format!("{w} FINISH COATS"), format!("({w}) COATS")] {
                    if u.contains(&pat) && !(w == "TWO" && pat.contains("(2)") && n != 2.0) {
                        coats.push((n, format!("{}|{}", src(*at), l.trim())));
                    }
                }
            }
        }
        if let Some((v, q, _)) = most_common(&coats) {
            let (s, quote) = q.split_once('|').unwrap_or((&q, ""));
            let total = v + if primer { 1.0 } else { 0.0 };
            out.push(Fact::new(
                "finishes.paint_coats",
                format!("{} coats{}", num_text(total), if primer { " (a primer and the finish coats)" } else { "" }),
                Some(total),
                s,
                quote,
            ));
        }
        paint_systems(lines, primer, src, out);
    }
    if title.contains("FLOOR") || title.contains("RESILIENT") || title.contains("CARPET") {
        for (at, l) in lines {
            let u = l.to_ascii_uppercase().replace(['”', '″'], "\"").replace('×', "X");
            let kind = ["LUXURY VINYL", "LVT", "VINYL PLANK", "VINYL TILE", "CARPET TILE", "SHEET VINYL", "PORCELAIN", "CERAMIC"]
                .into_iter()
                .find(|w| u.contains(w));
            let Some(kind) = kind else { continue };
            // A piece size: `7" X 48"`, `24" X 24"`.
            if let Some(i) = u.find("\" X ").or_else(|| u.find("\"X")) {
                let a = tail_number(u.get(..i).unwrap_or_default());
                let rest = u.get(i + 1..).unwrap_or_default().trim_start_matches([' ', 'X']).trim_start();
                let q = rest.find('"');
                let b = q.and_then(|q| tail_number(rest.get(..q).unwrap_or_default()));
                if let (Some(a), Some(b)) = (a, b)
                    && (2.0..=96.0).contains(&a)
                    && (2.0..=96.0).contains(&b)
                {
                    out.push(
                        Fact::new(
                            "finishes.flooring_piece_sf",
                            format!("{kind} {}\"x{}\"", num_text(a), num_text(b)),
                            Some(a * b / 144.0),
                            &src(*at),
                            l,
                        )
                        .scoped(kind),
                    );
                    continue;
                }
            }
            out.push(Fact::new("finishes.flooring", kind.to_ascii_lowercase(), None, &src(*at), l).scoped(kind));
        }
    }
}

fn hardware_facts(lines: &[(usize, &str)], src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    let mut i = 0;
    let mut total = 0.0;
    let mut first = String::new();
    let headings = set_headings();
    while i < lines.len() {
        let (at, l) = lines.get(i).copied().unwrap_or((0, ""));
        let Some(id) = set_header(&headings, l) else {
            i += 1;
            continue;
        };
        // Its size groups (`40 Single   Size: 3-0 X 7-0 …   Wood Door X HM Frame`): the
        // count on a size's row (or just before a `Size:` line) is that size's openings, the
        // rows above it its doors by hand. A set can list several sizes.
        let mut groups: Vec<(f64, String, String)> = Vec::new();
        let mut j = i + 1;
        while j < lines.len() && j < i + 200 {
            let t = lines.get(j).map_or("", |x| x.1).trim();
            let tu = t.to_ascii_uppercase();
            if set_header(&headings, t).is_some() || tu.starts_with("TOT QTY") {
                break;
            }
            let first = tu.split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
            if let Some(si) = tu.find("SIZE:") {
                let rest = t.get(si + 5..).unwrap_or_default().trim();
                let cells: Vec<&str> = rest.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect();
                let (size, frame) = match cells.as_slice() {
                    [] => (lines.get(j + 1).map_or("", |x| x.1).trim().to_string(), lines.get(j + 2).map_or("", |x| x.1).trim().to_string()),
                    [a] => ((*a).to_string(), lines.get(j + 1).map_or("", |x| x.1).trim().to_string()),
                    [a, b, ..] => ((*a).to_string(), (*b).to_string()),
                };
                // The count before `Size:` on its row, else the row above's (`2 Single` then a
                // `Size:` line).
                let count = first.filter(|_| si > 0).or_else(|| {
                    let above = lines.get(j.wrapping_sub(1)).map_or("", |x| x.1).trim().to_ascii_uppercase();
                    above.split_whitespace().next().and_then(|n| n.parse::<f64>().ok())
                });
                if let Some(n) = count.filter(|n| (1.0..=10_000.0).contains(n)) {
                    groups.push((n, size, frame));
                }
            }
            j += 1;
        }
        // Its items, up to the next set: each its own fact, how many go on each door.
        let end = (i + 1..lines.len().min(i + 400))
            .find(|k| lines.get(*k).is_some_and(|x| set_header(&headings, x.1).is_some()))
            .unwrap_or_else(|| lines.len().min(i + 400));
        // A specification's set lists its openings by their marks instead (`Single: 7A1, 7A2`,
        // `Pair: 7B5`), before its items: each mark a door of the set, the set's openings as many.
        let (marks, list_at, list_line) = set_door_list(lines.get(i + 1..end).unwrap_or_default());
        for m in &marks {
            out.push(Fact::new("openings.door_set", format!("door {m}: set {id}"), None, &src(list_at), list_line).scoped(m));
        }
        if groups.is_empty() && !marks.is_empty() {
            total += marks.len() as f64;
            if first.is_empty() {
                first = src(at);
            }
            let n = marks.len() as f64;
            let mut f = Fact::new("openings.hardware_set", format!("set {id}: {n} openings ({})", marks.join(", ")), Some(n), &src(at), list_line);
            f.scope = format!("{id}|");
            out.push(f);
        }
        if !groups.is_empty() || !marks.is_empty() {
            for (n, (at, row, it)) in hardware_items(lines.get(i + 1..end).unwrap_or_default()).into_iter().enumerate() {
                out.push(Fact::new("openings.hardware_item", it.value(), Some(it.qty), &src(at), row).scoped(&format!("{id}|item {}", n + 1)));
            }
        }
        for (openings, size, frame) in &groups {
            total += openings;
            if first.is_empty() {
                first = src(at);
            }
            let mut f = Fact::new(
                "openings.hardware_set",
                format!("set {id}: {openings} openings {size} {frame}").trim().to_string(),
                Some(*openings),
                &src(at),
                &format!("{size} {frame}"),
            );
            f.scope = format!("{id}|{size}");
            out.push(f);
        }
        i = j.max(i + 1);
    }
    if total > 0.0 {
        out.push(Fact::new(
            "openings.doors_listed",
            format!("{total} openings in the hardware sets"),
            Some(total),
            &first,
            "the hardware schedule's sets",
        ));
    }
    // The door list: each door number and its set (`201   11`, two pairs to a row).
    let mut in_list = false;
    let mut listed = 0usize;
    for (at, l) in lines {
        let u = l.trim().to_ascii_uppercase();
        if u.starts_with("DOOR LIST") || (u.contains("DOOR#") && u.contains("HARDWARE SET#") && !u.starts_with("HARDWARE SET#:")) {
            in_list = true;
            continue;
        }
        if !in_list {
            continue;
        }
        if set_header(&headings, l).is_some() {
            in_list = false;
            continue;
        }
        if u.starts_with("---") || u.is_empty() {
            continue;
        }
        let cells: Vec<&str> = l.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect();
        // Door numbers and sets are short codes with digits.
        let code = |c: &str| c.len() <= 12 && c.chars().any(|x| x.is_ascii_digit()) && !c.contains(' ');
        let mut k = 0;
        while k + 1 < cells.len() && listed < 5_000 {
            let (Some(door), Some(set)) = (cells.get(k), cells.get(k + 1)) else { break };
            let set = set.split_whitespace().next().unwrap_or_default();
            if code(door) && code(set) {
                out.push(Fact::new("openings.door_set", format!("door {door}: set {set}"), None, &src(*at), l).scoped(door));
                listed += 1;
            }
            k += 2;
        }
    }
}

/// The headings a hardware set starts with (`Hardware Set#:`, `Set:`, `HW Set`), longest first
/// (rules data: `openings.hardware_set_headings`).
fn set_headings() -> Vec<String> {
    let mut hs = Rules::default().words("openings.hardware_set_headings");
    hs.retain(|h| !h.trim().is_empty());
    hs.sort_by_key(|h| std::cmp::Reverse(h.len()));
    hs
}

/// A hardware set's id when `line` starts one (`Hardware Set#: 7.1`, `Set: 6.0`, `HW SET NO. 4`):
/// its first cell after the heading, upper case, a word or two with a digit in it (prose that
/// starts with a heading's words is no set).
fn set_header(headings: &[String], line: &str) -> Option<String> {
    let u = line.trim().to_ascii_uppercase();
    let rest = headings.iter().find_map(|h| u.strip_prefix(h.as_str()))?;
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '#' | ':' | '.'));
    let rest = rest.strip_prefix("NO.").or_else(|| rest.strip_prefix("NO ")).unwrap_or(rest).trim_start_matches([' ', '#', ':']);
    let id = rest.split("  ").next().unwrap_or_default().trim();
    (!id.is_empty() && id.len() <= 24 && id.split_whitespace().count() <= 2 && id.chars().any(|c| c.is_ascii_digit())).then(|| id.to_string())
}

/// Most door marks one set's list gives (hostile text).
const MAX_SET_MARKS: usize = 2_000;

/// The openings a specification's hardware set lists before its items (`Single: 7A1, 7A2B,`
/// `Pair: 7B5`, `Communication: K04`, a list running on over the next lines): the marks, and
/// where the list is (its byte offset and its first line). None before the item heading or the
/// first item.
fn set_door_list<'a>(block: &[(usize, &'a str)]) -> (Vec<String>, usize, &'a str) {
    let r = Rules::default();
    // A door mark: a short code with a digit (`7A1`, `7A2B`, `X9C`, `K04`).
    let mark =
        |c: &str| c.len() <= 12 && c.chars().any(|x| x.is_ascii_digit()) && c.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '-' | '.'));
    let marks_of = |s: &str| -> Option<Vec<String>> {
        let cells: Vec<&str> = s.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
        (!cells.is_empty() && cells.iter().all(|c| mark(c))).then(|| cells.iter().map(|c| c.to_string()).collect())
    };
    let mut out: Vec<String> = Vec::new();
    let mut at = (0usize, "");
    let mut open = false;
    for (k, l) in block.iter().copied().take(40) {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        // The list running on over the next line (nothing else on it).
        if open
            && cells_of(l).len() == 1
            && let Some(ms) = marks_of(t)
        {
            open = t.ends_with(',');
            out.extend(ms);
            continue;
        }
        if hardware_heading(&r, l).is_some() || cells_of(l).first().and_then(|c| qty_cell(c.split_whitespace().next().unwrap_or_default())).is_some()
        {
            break;
        }
        // `Label: marks` (a label of one to three words, no digits).
        let labelled = t.split_once(':').and_then(|(label, rest)| {
            let words: Vec<&str> = label.split_whitespace().collect();
            (!words.is_empty() && words.len() <= 3 && words.iter().all(|w| w.chars().all(|c| c.is_ascii_alphabetic() || c == '/')))
                .then_some(rest)
                .and_then(|rest| marks_of(rest.split("  ").next().unwrap_or_default()))
        });
        if let Some(ms) = labelled {
            if out.is_empty() {
                at = (k, l);
            }
            open = t.ends_with(',');
            out.extend(ms);
        } else {
            open = false;
        }
        if out.len() >= MAX_SET_MARKS {
            out.truncate(MAX_SET_MARKS);
            break;
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|m| seen.insert(m.to_ascii_uppercase()));
    (out, at.0, at.1)
}

/// A hardware schedule item heading's columns.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HwCol {
    Total,
    Qty,
    Uom,
    Mfr,
    Type,
    Model,
    Finish,
    Other,
}

/// A schedule row's cells (the text reader keeps a wide gap between cells as 3 spaces).
fn cells_of(l: &str) -> Vec<&str> {
    l.split("  ").map(str::trim).filter(|c| !c.is_empty()).take(40).collect()
}

/// A hardware set's item heading (`Tot Qty Qty   UOM   Manf   Item Type   Item
/// Series/Description   Finish`, any order, by the rules' column words): its columns.
fn hardware_heading(r: &Rules, l: &str) -> Option<Vec<HwCol>> {
    let cells = cells_of(l);
    if cells.len() < 3 {
        return None;
    }
    let col = |name: &str| r.words(&format!("openings.hardware_columns_{name}"));
    let words_of = |c: &str| -> Vec<String> {
        c.to_ascii_uppercase().split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (total, qty) = (col("total"), col("qty"));
    let named: [(HwCol, Vec<String>); 5] = [
        (HwCol::Model, col("model")),
        (HwCol::Mfr, col("manufacturer")),
        (HwCol::Finish, col("finish")),
        (HwCol::Uom, col("uom")),
        (HwCol::Type, col("type")),
    ];
    let mut cols = Vec::new();
    for c in cells {
        let ws = words_of(c);
        // A cell can hold two headings run together (`Tot Qty Qty`).
        let qtys = ws.iter().filter(|w| qty.contains(w)).count();
        if qtys > 0 {
            if ws.iter().any(|w| total.contains(w)) {
                cols.push(HwCol::Total);
                if qtys > 1 {
                    cols.push(HwCol::Qty);
                }
            } else {
                cols.push(HwCol::Qty);
            }
            continue;
        }
        cols.push(named.iter().find(|(_, list)| ws.iter().any(|w| list.contains(w))).map_or(HwCol::Other, |(c, _)| *c));
    }
    (cols.contains(&HwCol::Qty) && (cols.contains(&HwCol::Type) || cols.contains(&HwCol::Model))).then_some(cols)
}

/// One item of a hardware set as its schedule lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HwItem {
    /// How many go on each door (in its unit).
    pub qty: f64,
    pub uom: String,
    /// What it is (`Hinge`, `Closer`), its model or description, finish and maker.
    pub ty: String,
    pub model: String,
    pub finish: String,
    pub mfr: String,
}

impl HwItem {
    /// As a fact's value: `type | model | finish | maker | unit`.
    fn value(&self) -> String {
        [&self.ty, &self.model, &self.finish, &self.mfr, &self.uom].iter().map(|s| s.replace('|', "/")).collect::<Vec<_>>().join(" | ")
    }
    /// From an `openings.hardware_item` fact.
    pub(crate) fn of(f: &Fact) -> Option<HwItem> {
        let qty = f.number.filter(|n| *n > 0.0 && n.is_finite())?;
        let mut p = f.value.split(" | ").map(|s| s.trim().to_string());
        let mut next = || p.next().unwrap_or_default();
        let (ty, model, finish, mfr, uom) = (next(), next(), next(), next(), next());
        (!(ty.is_empty() && model.is_empty())).then_some(HwItem { qty, uom, ty, model, finish, mfr })
    }
}

/// A number cell (`3`, `1.5`).
fn qty_cell(c: &str) -> Option<f64> {
    c.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && *n <= 100_000.0)
}

/// A set's item rows: under an item heading by its columns; with no heading, the rows that start
/// with a quantity and an item unit (`3   EA   Hinge   5BB1   652   Maker`) and name a kind of
/// hardware the rules know. Each with its byte offset and its words.
fn hardware_items<'a>(block: &[(usize, &'a str)]) -> Vec<(usize, &'a str, HwItem)> {
    let r = Rules::default();
    let units = r.words("openings.hardware_item_units");
    let mut cols: Option<Vec<HwCol>> = None;
    let mut out = Vec::new();
    for (at, l) in block.iter().copied() {
        if out.len() >= 200 {
            break;
        }
        // The set's rule line ends its items (what follows is another document's page).
        if !out.is_empty() && l.trim().len() >= 5 && l.trim().chars().all(|c| c == '_') {
            break;
        }
        if let Some(h) = hardware_heading(&r, l) {
            cols = Some(h);
            continue;
        }
        let cells = cells_of(l);
        let mut it = HwItem::default();
        let fill = |it: &mut HwItem, c: HwCol, w: &str| {
            let slot = match c {
                HwCol::Uom => &mut it.uom,
                HwCol::Mfr => &mut it.mfr,
                HwCol::Type => &mut it.ty,
                HwCol::Finish => &mut it.finish,
                _ => &mut it.model,
            };
            if !slot.is_empty() {
                slot.push(' ');
            }
            slot.push_str(w);
        };
        match cols.as_ref() {
            Some(cols) if cells.len() == cols.len() => {
                // A cell under each heading.
                let Some(qty) = cols.iter().position(|c| *c == HwCol::Qty).and_then(|i| cells.get(i)).and_then(|c| qty_cell(c)) else { continue };
                it.qty = qty;
                for (c, w) in cols.iter().zip(&cells) {
                    if !matches!(c, HwCol::Total | HwCol::Qty | HwCol::Other) {
                        fill(&mut it, *c, w);
                    }
                }
            }
            Some(cols) => {
                // The number cells first (total, then per door, as the heading orders them),
                // then the words: a row that leaves a cell out lines up on the cell naming a kind
                // of hardware (its item type), the cells before and after it in the heading's
                // order.
                let nums: Vec<f64> = cells.iter().map_while(|c| qty_cell(c)).collect();
                if nums.is_empty() {
                    continue;
                }
                let words: Vec<&str> = cells.get(nums.len()..).unwrap_or_default().to_vec();
                let num_cols: Vec<HwCol> = cols.iter().copied().filter(|c| matches!(c, HwCol::Total | HwCol::Qty)).collect();
                let word_cols: Vec<HwCol> = cols.iter().copied().filter(|c| !matches!(c, HwCol::Total | HwCol::Qty)).collect();
                let qty = if nums.len() >= num_cols.len() {
                    num_cols.iter().position(|c| *c == HwCol::Qty).and_then(|i| nums.get(i)).copied()
                } else {
                    // Fewer numbers than number columns: the last is the door's.
                    nums.last().copied()
                };
                let Some(qty) = qty else { continue };
                it.qty = qty;
                let ti = word_cols.iter().position(|c| *c == HwCol::Type);
                let ai = words.iter().position(|w| openings_kind(&r, w, "").is_some());
                match (ti, ai) {
                    (Some(ti), Some(ai)) if words.len() < word_cols.len() => {
                        for (k, w) in words.iter().enumerate() {
                            let c = match k.cmp(&ai) {
                                std::cmp::Ordering::Less => word_cols.get(..ti).and_then(|b| b.get(k)).copied().unwrap_or(HwCol::Model),
                                std::cmp::Ordering::Equal => HwCol::Type,
                                std::cmp::Ordering::Greater => word_cols.get(ti + 1 + (k - ai - 1)).copied().unwrap_or(HwCol::Model),
                            };
                            fill(&mut it, c, w);
                        }
                    }
                    _ => {
                        for (k, w) in words.iter().enumerate() {
                            fill(&mut it, word_cols.get(k).copied().unwrap_or(HwCol::Model), w);
                        }
                    }
                }
                if it.ty.is_empty() && it.model.is_empty() {
                    continue;
                }
            }
            None => {
                // `3   EA   Hinge   …` or `3 EA HINGE …` as one cell.
                let Some(first) = cells.first().and_then(|c| qty_cell(c.split_whitespace().next().unwrap_or_default())) else { continue };
                let one: Vec<&str>;
                let cells = if cells.len() == 1 {
                    one = l.split_whitespace().take(40).collect();
                    &one
                } else {
                    &cells
                };
                let Some(unit) = cells.get(1).map(|u| u.trim_end_matches('.').to_ascii_uppercase()) else { continue };
                if !units.contains(&unit) {
                    // A row with no unit (`1 Pivot Set   PV-1   F4   MK5`, a specification's set):
                    // its quantity then its item type, which names a kind of hardware, then its
                    // model, finish and maker; each counted.
                    let head: Vec<&str> = cells.first().map(|c| c.split_whitespace().skip(1).collect()).unwrap_or_default();
                    let (ty, after): (String, usize) =
                        if head.is_empty() { (cells.get(1).map(|c| c.to_string()).unwrap_or_default(), 2) } else { (head.join(" "), 1) };
                    if ty.is_empty() || ty.chars().next().is_some_and(|c| c.is_ascii_digit()) || openings_kind(&r, &ty, "").is_none() {
                        continue;
                    }
                    it.qty = first;
                    it.uom = "EA".into();
                    it.ty = ty;
                    let rest: Vec<&str> = cells.get(after..).unwrap_or_default().to_vec();
                    it.model = rest.first().map(|s| s.to_string()).unwrap_or_default();
                    it.finish = rest.get(1).map(|s| s.to_string()).unwrap_or_default();
                    it.mfr = rest.get(2..).map(|s| s.join(" ")).unwrap_or_default();
                    let cap = |s: &mut String| *s = s.chars().take(60).collect();
                    for s in [&mut it.ty, &mut it.model, &mut it.finish, &mut it.mfr] {
                        cap(s);
                    }
                    if it.qty > 0.0 {
                        out.push((at, l, it));
                    }
                    continue;
                }
                let rest: Vec<&str> = cells.get(2..).unwrap_or_default().to_vec();
                let joined = rest.join(" ");
                if openings_kind(&r, &joined, "").is_none() {
                    continue;
                }
                it.qty = first;
                it.uom = unit;
                if cells.len() == rest.len() + 2 && l.contains("  ") {
                    it.ty = rest.first().map(|s| s.to_string()).unwrap_or_default();
                    it.model = rest.get(1).map(|s| s.to_string()).unwrap_or_default();
                    it.finish = rest.get(2).map(|s| s.to_string()).unwrap_or_default();
                    it.mfr = rest.get(3..).map(|s| s.join(" ")).unwrap_or_default();
                } else {
                    it.ty = joined;
                }
            }
        }
        // An item has a unit an item is counted in or names a kind of hardware (a table of
        // ratings or sizes under a heading of its own is not one).
        let named = openings_kind(&r, &it.ty, &format!("{} {}", it.ty, it.model)).is_some();
        if it.qty.is_nan() || it.qty <= 0.0 || !(named || units.contains(&it.uom.trim_end_matches('.').to_ascii_uppercase())) {
            continue;
        }
        let cap = |s: &mut String| *s = s.chars().take(60).collect();
        for s in [&mut it.ty, &mut it.model, &mut it.finish, &mut it.mfr, &mut it.uom] {
            cap(s);
        }
        out.push((at, l, it));
    }
    out
}

/// The kind of hardware a schedule item is (by the rules' words, its item type first).
fn openings_kind(r: &Rules, ty: &str, row: &str) -> Option<&'static str> {
    super::openings::hardware_kind(r, ty, row).map(|k| k.kind)
}

/// What kind of accessory a submittal page is about (`grab bar`, `tissue holder`): the first of
/// the rules' kinds (`specialties.accessory_kinds`, in their order) whose words a line names,
/// looked for from the tag's line to the end of its page, then from its page's start.
fn accessory_kind_on_page(lines: &[(usize, &str)], i: usize, r: &Rules) -> Option<String> {
    let kinds: Vec<(String, Vec<String>)> = r
        .list("specialties.accessory_kinds")
        .iter()
        .filter_map(|k| {
            let name = k.get(key::KIND)?.as_str()?.to_string();
            let words: Vec<String> = k.get("words")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(32).collect();
            Some((name, words))
        })
        .take(64)
        .collect();
    let page_break = |l: &str| l.trim_start().starts_with("--- page");
    let named = |l: &str| {
        let u = format!(
            " {} ",
            l.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
        );
        kinds.iter().find(|(_, ws)| ws.iter().any(|w| u.contains(&format!(" {w} ")))).map(|(k, _)| k.clone())
    };
    let after = lines.iter().skip(i).take(400).enumerate().take_while(|(j, (_, l))| *j == 0 || !page_break(l)).find_map(|(_, (_, l))| named(l));
    after.or_else(|| lines.iter().take(i).rev().take(400).take_while(|(_, l)| !page_break(l)).find_map(|(_, l)| named(l)))
}

fn accessory_facts(lines: &[(usize, &str)], title: &str, src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    // The rooms its title names, by the rules' words.
    let r = Rules::default();
    let rooms = if r.words("specialties.unit_words").iter().any(|w| title.contains(w.as_str())) {
        "unit rooms"
    } else if r.words("specialties.public_words").iter().any(|w| title.contains(w.as_str())) {
        "public toilets"
    } else {
        "rooms not named"
    };
    let tag_ok = |t: &str| {
        let t = t.trim();
        t.len() <= 16 && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && t.contains('-') && t.chars().any(|c| c.is_ascii_digit())
    };
    // Its scope: the tag, the rooms and (when its page names it) the kind of accessory.
    let scope = |tag: &str, kind: &Option<String>| match kind {
        Some(k) => format!("{} for {rooms} ({k})", tag.trim()),
        None => format!("{} for {rooms}", tag.trim()),
    };
    for (i, (at, l)) in lines.iter().enumerate() {
        // Its words with single spaces (a PDF's text keeps the gaps of its layout: `1 EACH  -  `).
        let u = l.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        let has_each = u.contains(" EACH - ");
        if !has_each && !u.contains("QTY") {
            continue;
        }
        let kind = accessory_kind_on_page(lines, i, &r);
        // `7 EACH - TAG: MODEL / TAG: MODEL`: each tag that many.
        if let Some((n, rest)) = u.split_once(" EACH - ")
            && let Ok(n) = n.trim().parse::<f64>()
        {
            for part in rest.split('/') {
                if let Some((tag, model)) = part.split_once(':')
                    && tag_ok(tag)
                {
                    out.push(
                        Fact::new("specialties.accessory", format!("{} {}", tag.trim(), model.trim()), Some(n), &src(*at), l)
                            .scoped(&scope(tag, &kind)),
                    );
                }
            }
            continue;
        }
        // `TAG: MODEL QTY-N` (several on a line split by `/`).
        for part in u.split(" / ") {
            let Some((tag, rest)) = part.split_once(':') else { continue };
            if !tag_ok(tag) {
                continue;
            }
            let Some(qi) = rest.find("QTY") else { continue };
            let model = rest.get(..qi).unwrap_or_default().trim().to_string();
            let num: String =
                rest.get(qi + 3..).unwrap_or_default().trim_start_matches(['-', ':', ' ']).chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = num.parse::<f64>() {
                out.push(Fact::new("specialties.accessory", format!("{} {model}", tag.trim()), Some(n), &src(*at), part).scoped(&scope(tag, &kind)));
            }
        }
    }
}

/// The documents' quantities beside the model's (from its index).
pub(crate) fn compare(facts: &[Fact], ix: &super::super::mepatoms::Index, level: Option<&str>) -> Vec<Value> {
    let q = |trade: &str, kind: &str, item: Option<&str>| {
        let f = super::super::mepatoms::Filter {
            trade: Some(trade.into()),
            kind: Some(kind.into()),
            item: item.map(str::to_string),
            level: level.map(str::to_string),
            ..super::super::mepatoms::Filter::default()
        };
        ix.query(&f, None).0
    };
    let pct = |doc: f64, model: f64| if doc > 0.0 { Some(((model - doc) / doc * 1000.0).round() / 10.0) } else { None };
    let mut out = Vec::new();
    // A level asked for: its own numbers where the documents give them by level.
    let by_level = |f: &Fact| level.is_some_and(|l| scope_level(f).is_some_and(|c| same_level(c, l)));
    let own: BTreeSet<&str> = facts.iter().filter(|f| by_level(f)).map(|f| f.key.as_str()).collect();
    for f in facts.iter().take(MAX_FACTS) {
        let Some(n) = f.number else { continue };
        let mine = by_level(f);
        // Another level's, or the whole job's where the level asked has its own.
        if !mine && (scope_level(f).is_some() || own.contains(f.key.as_str())) {
            continue;
        }
        let (what, model, query) = match f.key.as_str() {
            "framing.joists_listed" => ("floor joists", q("framing", "joist", None).count as f64, json!({"trade": "framing", key::KIND: "joist"})),
            "framing.joists_material" => (
                "floor joists (the material list's pieces)",
                q("framing", "joist", None).count as f64,
                json!({"trade": "framing", key::KIND: "joist"}),
            ),
            "framing.trusses_listed" => ("roof trusses", q("framing", "truss", None).count as f64, json!({"trade": "framing", key::KIND: "truss"})),
            "openings.doors_listed" => {
                ("doors (hardware sets' openings)", q("openings", "door", None).count as f64, json!({"trade": "openings", key::KIND: "door"}))
            }
            "specialties.accessory" => {
                // By its tag and model: two submittals can use one tag.
                let t = q("specialties", "accessory", Some(&f.value));
                ("toilet accessory", t.pieces(), json!({"trade": "specialties", key::KIND: "accessory", "item": f.value}))
            }
            _ => continue,
        };
        let mut j = json!({"what": what, "documents": n, "documents_say": f.value, "source": f.source, "model": model, "model_query": query});
        if let Some(p) = pct(n, model) {
            j["difference_pct"] = json!(p);
        }
        if mine {
            j[key::LEVEL] = json!(scope_level(f));
        } else if level.is_some() {
            j["note"] = json!("the documents' number is the whole job's; the model's is the level asked");
        }
        out.push(j);
    }
    // The hardware schedule's items by kind: each set's quantity per door times its openings.
    let r = Rules::default();
    let pairs = r.words("openings.hardware_pair_units");
    let mut openings: BTreeMap<String, f64> = BTreeMap::new();
    for f in facts.iter().filter(|f| f.key == "openings.hardware_set").take(MAX_FACTS) {
        let id = f.scope.split('|').next().unwrap_or_default().to_ascii_uppercase();
        *openings.entry(id).or_default() += f.number.unwrap_or(0.0);
    }
    let mut by_kind: BTreeMap<&'static str, (f64, String)> = BTreeMap::new();
    for f in facts.iter().filter(|f| f.key == "openings.hardware_item").take(MAX_FACTS) {
        let Some(it) = HwItem::of(f) else { continue };
        let id = f.scope.split('|').next().unwrap_or_default().to_ascii_uppercase();
        let kind = openings_kind(&r, &it.ty, &format!("{} {}", it.ty, it.model)).unwrap_or("hardware_item");
        let per = if pairs.contains(&it.uom.to_ascii_uppercase()) { 2.0 } else { 1.0 };
        let e = by_kind.entry(kind).or_insert_with(|| (0.0, f.source.clone()));
        e.0 += (it.qty * per).round() * openings.get(&id).copied().unwrap_or(0.0);
    }
    for (kind, (n, source)) in by_kind {
        if n <= 0.0 {
            continue;
        }
        let model = q("openings", kind, None).pieces();
        let mut j = json!({
            "what": format!("door hardware: {kind}"),
            "documents": n,
            "documents_say": "the hardware schedule's sets: each item's quantity per door times the set's openings",
            "source": source,
            "model": model,
            "model_query": {"trade": "openings", key::KIND: kind},
        });
        if let Some(p) = pct(n, model) {
            j["difference_pct"] = json!(p);
        }
        if level.is_some() {
            j["note"] = json!("the documents' number is the whole job's; the model's is the level asked");
        }
        out.push(j);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_notes_slab_on_grade_facts() {
        let f = slab_note_facts("5\" CONCRETE SLAB ON GRADE WITH 10 MIL VAPOR RETARDER OVER 6\" CRUSHED STONE BASE.", "S-1");
        let get = |k: &str| f.iter().find(|x| x.key == k).map(|x| (x.number, x.value.clone(), x.source.clone()));
        assert_eq!(get("concrete.vapor_mil"), Some((Some(10.0), "10 mil".into(), "S-1".into())));
        assert_eq!(get("concrete.base_in").map(|x| x.0), Some(Some(6.0)));
        let f = slab_note_facts("SLABS ON GRADE SHALL BE 6\" THICK, REINFORCED WITH 6x6 W2.9xW2.9 WWR, OVER 10-MIL VAPOR BARRIER.", "S-1");
        assert!(f.iter().any(|x| x.key == "concrete.mesh" && x.value == "6x6-W2.9xW2.9"), "{f:?}");
        assert!(f.iter().any(|x| x.key == "concrete.vapor_mil" && x.number == Some(10.0)), "{f:?}");
        assert!(slab_note_facts("TYPE C2 FLOOR: W.W.F. AND 15 MIL VAPOR BARRIER, POLISHED", "A-0").iter().any(|x| x.number == Some(15.0)));
        assert!(slab_note_facts("VAPOR PROOF FIXTURE", "E-1").is_empty());
    }

    fn facts(text: &str, title: &str) -> Vec<Fact> {
        let mut out = Vec::new();
        let trades = trades_of(title);
        facts_from(text, "Sample Package / doc.txt", &format!("{title} submittal"), &trades, &mut out);
        out
    }

    fn num(f: &[Fact], key: &str) -> Option<f64> {
        f.iter().find(|x| x.key == key).and_then(|x| x.number)
    }

    #[test]
    fn a_site_mix_is_not_the_buildings() {
        let f = facts("CONCRETE MIX DESIGN\nMIX NUMBER: 3000 - 5SK 3000PSI - Paving", "Sample Site Concrete Mix");
        assert!(f.iter().any(|x| x.key == "concrete.strength_psi" && x.scope == "site "));
        // A specification section's strengths are not a mix.
        let f = facts("joint filler 3000 psi at 28 days\nmix design", "Sample Cast-In-Place Concrete");
        assert!(!f.iter().any(|x| x.key == "concrete.strength_psi"));
        assert_eq!(submittal_number("Submittal #033000-5.1 Building Mix.pdf"), Some(("033000-5".into(), 1)));
        assert_eq!(submittal_number("Submittal #033000-7 Second Mix"), Some(("033000-7".into(), 0)));
        assert_eq!(submittal_number("no number"), None);
        // A later revision of a submittal stays over an earlier one read after it.
        let a = Fact::new("concrete.mix", "new", None, "submittal B / #033000-5.1 p.2", "");
        let b = Fact::new("concrete.mix", "old", None, "submittal C / #033000-5 p.2", "");
        assert_eq!(keep_latest(vec![a, b])[0].value, "new");
    }

    #[test]
    fn rows_joined_in_the_text_still_read() {
        let f = facts("PLAN   J1 - 14 @ 24\"   J2 - 3 @ 24\"   NOTE\nR1   R1 J3- 2 @ 19.2\" R1\n", "Sample I-Joist");
        assert_eq!(num(&f, "framing.joists_listed"), Some(19.0));
        // A material list: pieces by mark (a 2-ply mark counts its plies' pieces), its depth and
        // series.
        let ml = "MARK   PRODUCT   W   D   QTY   PLY   PCS   LENGTH\nnotes here.   A1   XJ 40   2.5   16   30   12-0-0\nA2   XJ 65   3.5   16   4   2   8   18-0-0\nA3   XJ 40   2.5   16   10   14-0-0\nB1   LV 1   1.75   11.875   2   1   2   10-0-0\nB2   LV 1   1.75   11.875   2   1   2   10-0-0\nB3   LV 1   1.75   11.875   2   1   2   10-0-0\n";
        let f = facts(ml, "Sample I-Joist");
        assert_eq!(num(&f, "framing.joists_material"), Some(54.0));
        // By pieces the joists are 16" deep (more rows of beams are 11 7/8").
        assert_eq!(num(&f, "framing.joist_depth_in"), Some(16.0));
        assert_eq!(f.iter().find(|x| x.key == "framing.joist_series").map(|x| x.value.as_str()), Some("XJ 40"));
        // With layout labels, only the marks they name are joists.
        let f = facts(&format!("{ml}A1- 30 @ 24\"   A3- 10 @ 24\"\n"), "Sample I-Joist");
        assert_eq!(num(&f, "framing.joists_material"), Some(40.0));
        assert_eq!(num(&f, "framing.joists_listed"), Some(40.0));
        let f = facts("Truss: T01   Ply: 1   Qty: 3   Job: X\nSpacing: 24.0 \"\nTruss: T02   Qty: 2", "Sample Roof Trusses");
        assert_eq!(num(&f, "framing.trusses_listed"), Some(5.0));
        assert_eq!(num(&f, "framing.truss_spacing_in"), Some(24.0));
    }

    #[test]
    fn concrete_mix_and_pt_design_read() {
        let mix = "--- page 1 of 2 ---\nCONCRETE MIX DESIGN\nMIX NUMBER:\n3100 - 5SK 3500PSI - Slab on Grade\nstrength 3500 psi\n--- page 2 of 2 ---\nother 3500 psi";
        let f = facts(mix, "Sample Concrete Mix");
        assert_eq!(num(&f, "concrete.strength_psi"), Some(3500.0));
        assert!(f.iter().any(|x| x.key == "concrete.mix" && x.value.contains("Slab on Grade")));
        let pt = "POST-TENSION NOTES\nUSE 1 2\" DIA. SEVEN WIRE STRAND, 270 KSI\nTENDON SUPPORT\nCHAIRS @ 3'-6\" O.C.\nTENDONS @ 4'-0\" O.C. EACH WAY\n6\" SLAB WITH 10 MIL VAPOR RETARDER\n6x6-W1.4xW1.4 AT TOPPING";
        let f = facts(pt, "Sample Post-Tension Slab Design");
        assert_eq!(num(&f, "concrete.strand_in"), Some(0.5));
        assert_eq!(num(&f, "concrete.chair_spacing_ft"), Some(3.5));
        assert_eq!(num(&f, "concrete.tendon_spacing_ft"), Some(4.0));
        assert_eq!(num(&f, "concrete.slab_thickness_in"), Some(6.0));
        assert_eq!(num(&f, "concrete.vapor_mil"), Some(10.0));
        assert!(f.iter().any(|x| x.key == "concrete.pt"));
        assert_eq!(f.iter().find(|x| x.key == "concrete.mesh").map(|x| x.value.as_str()), Some("6x6-W1.4xW1.4"));
    }

    #[test]
    fn a_joist_layouts_level_headings_keep_its_facts_to_their_floors() {
        let j = "--- page 1 of 3 ---\nCOVER\n--- page 2 of 3 ---\nSECOND FLOOR FRAMING\nJ1   XJ 60   2.5   16   30   20-0-0\nJ1- 30 @ 16\"\n\
                 --- page 3 of 3 ---\nJ2   XJ 40   2.5   11.875   50   20-0-0\nJ2- 50 @ 19.2\"\nLevel: THIRD & FOURTH FLOOR FRAMING\n";
        let f = facts(j, "Sample I-Joist Layout");
        let scoped = |key: &str, scope: &str| f.iter().find(|x| x.key == key && x.scope == scope).and_then(|x| x.number);
        // The whole document's, as before: the depth the most pieces have.
        assert_eq!(num(&f, "framing.joist_depth_in"), Some(11.875));
        assert_eq!(num(&f, "framing.joists_listed"), Some(80.0));
        assert_eq!(scoped("framing.joist_depth_in", "level:2"), Some(16.0));
        assert_eq!(scoped("framing.joist_spacing_in", "level:2"), Some(16.0));
        assert_eq!(scoped("framing.joists_listed", "level:2"), Some(30.0));
        // The heading at the page's foot is the page's.
        for l in ["level:3", "level:4"] {
            assert_eq!(scoped("framing.joist_depth_in", l), Some(11.875), "{l}");
            assert_eq!(scoped("framing.joist_spacing_in", l), Some(19.2), "{l}");
        }
        assert!(f.iter().any(|x| x.key == "framing.joist_series" && x.scope == "level:3" && x.value == "XJ 40"));
        // The cover page names no floor: nothing kept to a level from it.
        assert!(f.iter().all(|x| x.scope.is_empty() || ["level:2", "level:3", "level:4"].contains(&x.scope.as_str())), "{f:?}");
        // Headings: short framing lines naming a floor; never a label or a sentence.
        assert_eq!(heading_levels("2ND FLOOR FRAMING"), Some(vec!["2".to_string()]));
        assert_eq!(heading_levels("LEVEL 3 JOIST LAYOUT"), Some(vec!["3".to_string()]));
        assert_eq!(heading_levels("J1- 30 @ 16\""), None);
        assert_eq!(heading_levels("FLOOR JOIST LAYOUT"), None);
        assert!(same_level("2", "Level 2") && same_level("LEVEL 2", "2") && !same_level("2", "3"));
    }

    #[test]
    fn a_painting_schedule_gives_a_paint_system_per_substrate() {
        // Q6775: the metals' paragraph comes first and names a primer; the walls' paint is the
        // gypsum board walls' system, not the section's most-quoted line.
        let p = "2.3 PREPARATORY COATS\n  A. Interior Primer: latex primer for the substrate indicated.\n\
2.4 FINISH COATS\n  A.   Steel Doors and Rails (Sample Enamel). Shall receive one coat metal primer and\n       two coats of enamel.\n\
       1. Maker One - Product 10.\n  B.   Gypsum Board Ceilings (Sample Flat). All ceilings:\n       Two (2) coats: sample flat.\n\
  C. Gypsum Board Walls (Sample Satin) in wet rooms. Every face to receive two (2) coats as follows:\n     1. Maker One - Product 20.\n\
  D. Gypsum Board Walls (Sample Satin) in feature rooms. Every face to receive three (3) coats.\n\
  E.   Concrete Masonry Units (Sample Block Filler). One coat block filler and 2 coats of latex.\nPART 3 - EXECUTION\n  A. Examine the substrates: two coats of nothing.";
        let f = facts(p, "Sample Interior Painting");
        let sys: Vec<(&str, f64, &str)> =
            f.iter().filter(|x| x.key == "finishes.paint_system").map(|x| (x.scope.as_str(), x.number.unwrap_or(0.0), x.quote.as_str())).collect();
        let get = |scope: &str| sys.iter().find(|s| s.0 == scope).copied();
        assert_eq!(sys.len(), 4, "{sys:?}");
        assert!(get("metal").is_some_and(|s| s.1 == 3.0 && s.2.starts_with("Steel Doors")), "{sys:?}");
        assert!(get("gypsum board ceilings").is_some_and(|s| s.1 == 3.0 && s.2.starts_with("Gypsum Board Ceilings")), "{sys:?}");
        // The first walls paragraph gives the walls' system.
        assert!(get("gypsum board walls").is_some_and(|s| s.1 == 3.0 && s.2.contains("in wet rooms")), "{sys:?}");
        assert!(get("masonry").is_some_and(|s| s.1 == 3.0), "{sys:?}");
        // A text with no lettered schedule gives none.
        let f = facts("Interior Primer: latex\nWalls receive two (2) coats of latex", "Sample Interior Painting");
        assert!(f.iter().all(|x| x.key != "finishes.paint_system"));
    }

    #[test]
    fn joists_trusses_paint_and_flooring_read() {
        let j = "Joist spacing\nA1 - 10 @ 19.2\"\nA1 - 12 @ 19.2\"\nB2 - 3 @ 19.2\"\n14\" I-JOIST 230\n16\" o.c.";
        let f = facts(j, "Sample I-Joist");
        assert_eq!(num(&f, "framing.joists_listed"), Some(25.0));
        assert_eq!(num(&f, "framing.joist_spacing_in"), Some(19.2));
        assert_eq!(num(&f, "framing.joist_depth_in"), Some(14.0));
        let t = "Truss: A1\nQty: 3\nSpacing: 24.0 \"\nTruss: B1\nQty: 2\nSpacing: 24.0 \"";
        let f = facts(t, "Sample Roof Trusses");
        assert_eq!(num(&f, "framing.trusses_listed"), Some(5.0));
        assert_eq!(num(&f, "framing.truss_spacing_in"), Some(24.0));
        let p = "Interior Primer: latex\nWalls receive two (2) coats of latex\nCeilings: two (2) coats";
        let f = facts(p, "Sample Interior Painting");
        assert_eq!(num(&f, "finishes.paint_coats"), Some(3.0));
        let fl = "LUXURY VINYL PLANK 9\" X 60\" 20 MIL";
        let f = facts(fl, "Sample Flooring");
        let sf = num(&f, "finishes.flooring_piece_sf").unwrap();
        assert!((sf - 3.75).abs() < 1e-9);
    }

    /// Q6508: a set's items, each its own fact with its quantity per door, from a schedule with
    /// an item heading (any column order, a wrapped cell, a cell left out) or without one.
    #[test]
    fn hardware_items_read_with_and_without_a_heading() {
        let items = |f: &[Fact]| -> Vec<(String, HwItem)> {
            f.iter().filter(|x| x.key == "openings.hardware_item").filter_map(|x| HwItem::of(x).map(|i| (x.scope.clone(), i))).collect()
        };
        let hw = "Hardware Set#: A2\nQty Units   Door#   Door Location   Hand\n4 Single   X1   Hall To Room   LH\n--------------------------\n\
4 Single   Size: 3-0 X 7-0 X 1 3/4   Wood Door X HM Frame\nTot Qty Qty   UOM   Manf   Item Type   Item Series/Description   Finish\n\
24   6   EA   MKA   Spring Hinge - (4-1/2 Std   SH-1 4-1/2\" x 4-1/2\"   F9\n   Wt)\n8   2   EA   MKB   Door Bottom   DB-1   D\n\
4   1   EA   Closer   CL-2   ALUM\n_____\nHardware Set#: B7\n2 Pair   Size: 6-0 X 7-0   HM Door X HM Frame\n\
Finish   Qty   Description   Item   Manufacturer\nF3   1   EX-9   Exit Device   MKC\n";
        let f = facts(hw, "Sample Door Hardware");
        let got = items(&f);
        assert_eq!(got.len(), 4, "{f:?}");
        assert_eq!(got[0].0, "A2|item 1");
        let hinge = &got[0].1;
        assert_eq!((hinge.qty, hinge.ty.as_str(), hinge.mfr.as_str(), hinge.finish.as_str()), (6.0, "Spring Hinge - (4-1/2 Std", "MKA", "F9"));
        assert_eq!(got[1].1.qty, 2.0, "two door bottoms per door, not the total: {:?}", got[1]);
        // A row with one number (no total) and no maker: the door's quantity, the rest shifted.
        assert_eq!((got[2].1.qty, got[2].1.ty.as_str()), (1.0, "Closer"));
        // Another column order: by the heading's words.
        let ex = &got[3];
        assert_eq!(ex.0, "B7|item 1");
        assert_eq!(
            (ex.1.qty, ex.1.ty.as_str(), ex.1.model.as_str(), ex.1.finish.as_str(), ex.1.mfr.as_str()),
            (1.0, "Exit Device", "EX-9", "F3", "MKC")
        );
        // A schedule with no heading: rows that start with a quantity and an item unit and name
        // a kind of hardware; the door and size rows are not items.
        let plain = "Hardware Set#: 12\n3 Single   Size: 3-0 X 7-0   HM Door X HM Frame\n3 EA HINGE 5BB1 4.5 X 4.5 652\n1 EA STOREROOM LOCK ND80 626\n1   EA   Closer   4040XP   689   MKD\n2 EA SILENCER SR64\n";
        let f = facts(plain, "Sample Door Hardware");
        let got = items(&f);
        let kinds: Vec<(f64, &str)> = got.iter().map(|(_, i)| (i.qty, i.ty.as_str())).collect();
        assert_eq!(
            kinds,
            vec![(3.0, "HINGE 5BB1 4.5 X 4.5 652"), (1.0, "STOREROOM LOCK ND80 626"), (1.0, "Closer"), (2.0, "SILENCER SR64")],
            "{f:?}"
        );
        assert_eq!((got[2].1.model.as_str(), got[2].1.finish.as_str(), got[2].1.mfr.as_str()), ("4040XP", "689", "MKD"));
        // The kinds by the rules' words.
        let r = Rules::default();
        let k = |t: &str| super::super::openings::hardware_kind(&r, t, "").map(|k| k.kind);
        assert_eq!(k("Spring Hinge"), Some("hinge"));
        assert_eq!(k("Mortise Card Lock"), Some("lockset"));
        assert_eq!(k("Deadlock - Cylindrical"), Some("deadbolt"));
        assert_eq!(k("Privacy Set (no thru-bolts)"), Some("lockset"));
        assert_eq!(k("Baseboard Stop"), Some("stop"));
        assert_eq!(k("Overhead Stop"), Some("holder"));
        assert_eq!(k("Door Guard"), Some("guard"));
        assert_eq!(k("Gasketing"), Some("gasketing"));
        assert_eq!(k("Door Bottom"), Some("door_bottom"));
        assert_eq!(k("Threshold"), Some("threshold"));
        assert_eq!(k("Kick Plate"), Some("kick_plate"));
        assert_eq!(k("Continuous Hinge"), Some("continuous_hinge"));
        assert_eq!(k("Hinge - Continuous"), Some("continuous_hinge"));
        assert_eq!(k("Exit Device - Rim"), Some("exit_device"));
        assert_eq!(k("Exit Device Trim Only"), Some("exit_trim"));
        assert_eq!(k("ASA Strike"), Some("strike"));
        assert_eq!(k("Lever Lockset w/ ASA Strike"), Some("lockset"));
        assert_eq!(k("Hall To Room"), None);
        // The set's rule line ends its items: a product sheet's table after the last set (its
        // own heading, ratings and sizes) is not the set's.
        let tail = "Hardware Set#: 58\n1 Single   Size: 3-0 X 7-0   HM Door X HM Frame\nTot Qty Qty   UOM   Manf   Item Type   Item Series/Description   Finish\n\
3   3   EA   MKA   Hinge   H1   F1\n_______________\n--- page 9 of 9 ---\nQty   Item Type   Rating   Size\n20   Frame   45 min   1296 in.2\n2   Label   1 1/2 h   8'0\" x 8'0\"\n";
        let f = facts(tail, "Sample Door Hardware");
        assert_eq!(items(&f).len(), 1, "{f:?}");
        // Under a heading, a row with no item unit naming no kind of hardware is not an item.
        let junk = "Hardware Set#: 3\n1 Single   Size: 3-0 X 7-0   HM Door X HM Frame\nQty   UOM   Item Type   Description\n1   EA   Closer   C1\n20   45 min   Rating   1296 in.2\n";
        let f = facts(junk, "Sample Door Hardware");
        assert_eq!(items(&f).len(), 1, "{f:?}");
    }

    /// Q6835: a specification's hardware sets list their openings by mark (`Single: …`,
    /// `Pair: …`, a list running on over a line) and their items with or without a unit column;
    /// each listed mark is the set's door, the set has as many openings, and its items are read.
    #[test]
    fn a_specifications_hardware_sets_list_their_doors() {
        let text = "--- page 1 of 2 ---\n3.9   DOOR HARDWARE SETS\nHardware Set#:   7.1\nSingle: Q11, Q12A, Q13,\nQ14\n\
Qty   UOM  Manf   Item Type   Item Series/Description   Finish\n\
3.0   EA   MK1   Hinge - Std Wt   H-45 4.5x4.5   F1\n\
1.0   EA   MK2   Privacy Set   P-20   F2\n\
1.0   EA   MK3   Wall Stop   S-9   F3\n\
Hardware Set#:   8.1\nPair: Q20\n\
Qty   UOM  Manf   Item Type   Item Series/Description   Finish\n\
6.0   EA   MK1   Hinge - Std Wt   H-45 4.5x4.5   F1\n\
--- page 2 of 2 ---\nSet: 9.0\nDoors: Q30\n\n\
1 Pivot Set                       PV-1                                  F4    MK5\n\
1 Surface Closer                  SC-2                                  F5    MK6\n\
Hardware Sets that follow are typical\n";
        let f = facts(text, "Door Hardware specification");
        let doors: Vec<(String, String)> = f.iter().filter(|x| x.key == "openings.door_set").map(|x| (x.scope.clone(), x.value.clone())).collect();
        assert_eq!(
            doors,
            vec![
                ("Q11".to_string(), "door Q11: set 7.1".to_string()),
                ("Q12A".into(), "door Q12A: set 7.1".into()),
                ("Q13".into(), "door Q13: set 7.1".into()),
                ("Q14".into(), "door Q14: set 7.1".into()),
                ("Q20".into(), "door Q20: set 8.1".into()),
                ("Q30".into(), "door Q30: set 9.0".into()),
            ]
        );
        let sets: Vec<(String, Option<f64>)> = f.iter().filter(|x| x.key == "openings.hardware_set").map(|x| (x.scope.clone(), x.number)).collect();
        assert_eq!(sets, vec![("7.1|".to_string(), Some(4.0)), ("8.1|".into(), Some(1.0)), ("9.0|".into(), Some(1.0))]);
        let items: Vec<(String, HwItem)> =
            f.iter().filter(|x| x.key == "openings.hardware_item").filter_map(|x| HwItem::of(x).map(|i| (x.scope.clone(), i))).collect();
        let of = |set: &str| items.iter().filter(|(s, _)| s.starts_with(&format!("{set}|"))).map(|(_, i)| (i.ty.clone(), i.qty)).collect::<Vec<_>>();
        assert_eq!(of("7.1"), vec![("Hinge - Std Wt".to_string(), 3.0), ("Privacy Set".into(), 1.0), ("Wall Stop".into(), 1.0)]);
        assert_eq!(of("8.1"), vec![("Hinge - Std Wt".to_string(), 6.0)]);
        assert_eq!(of("9.0"), vec![("Pivot Set".to_string(), 1.0), ("Surface Closer".into(), 1.0)]);
        let pivot = items.iter().find(|(_, i)| i.ty == "Pivot Set").map(|(_, i)| i.clone()).unwrap_or_default();
        assert_eq!((pivot.model.as_str(), pivot.finish.as_str(), pivot.mfr.as_str()), ("PV-1", "F4", "MK5"));
        // Prose that starts with a heading's words is no set; a manual is read for its sets.
        let hs = set_headings();
        assert_eq!(set_header(&hs, "Hardware Sets that follow are typical"), None);
        assert_eq!(set_header(&hs, "SET POSTS AT 10 FT ON CENTER IN CONCRETE"), None);
        assert_eq!(set_header(&hs, "HW SET NO. 4"), Some("4".into()));
        assert!(has_hardware_sets(text) && !has_hardware_sets("SECTION 033000 CONCRETE\nSet forms plumb.\n"));
        assert!(is_manual("Sample Project Manual.pdf") && !is_manual("Sample Project Manual.txt") && !is_manual("Doors.pdf"));
    }

    #[test]
    fn hardware_sets_and_accessories_read() {
        let hw = "Hardware Set#: 3\nQty Units\nDoor#\n10 Single\nD1\n5 Single\nD2\n15 Single\nSize:\n3-0 X 7-0 X 1 3/4\nWood Door X HM Frame\nTot Qty\n45\nHardware Set#: 7\n2 Pair\nSize:\n6-0 X 7-0\nHM Door X HM Frame\nTot Qty\n";
        let f = facts(hw, "Sample Doors, Frames and Hardware");
        let sets: Vec<&Fact> = f.iter().filter(|x| x.key == "openings.hardware_set").collect();
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].number, Some(15.0));
        assert_eq!(sets[0].scope.split('|').next(), Some("3"));
        assert_eq!(num(&f, "openings.doors_listed"), Some(17.0));
        // A schedule whose rows come joined, with its door list before the sets.
        let joined = "Door List   Door List\nDoor#   Hardware Set#   Door#   Hardware Set#\nA1   5   B7   6\nA2   5\n--- page 2 of 3 ---\nHardware Set#: 5\nQty Units   Door#\n2 Single   A1   East\n--------------------------\n2 Single   Size: 3-0 X 7-0 X 1 3/4   Wood Door X HM Frame\nTot Qty Qty   UOM\nHardware Set#: 6\n1 Pair   Size: 6-0 X 7-0   HM Door X HM Frame\nTot Qty\n";
        let f = facts(joined, "Sample Door Hardware");
        let sets: Vec<&Fact> = f.iter().filter(|x| x.key == "openings.hardware_set").collect();
        assert_eq!(sets.len(), 2, "{f:?}");
        assert_eq!((sets[0].scope.split('|').next(), sets[0].number), (Some("5"), Some(2.0)));
        assert!(sets[0].quote.contains("3-0 X 7-0") && sets[0].quote.contains("HM Frame"), "{:?}", sets[0]);
        assert_eq!((sets[1].scope.split('|').next(), sets[1].number), (Some("6"), Some(1.0)));
        // A set of two sizes is two groups; a row of another word than Single counts too.
        let two = "Hardware Set#: 9\n4 Single   X1   A\n4 Single   Size: 2-10 X 7-0   Wood Door X HM Frame\n1 Single   X2   B\n1 Single   Size: 3-0 X 7-0   Wood Door X HM Frame\nHardware Set#: 10\n3 Communicating   Size: 3-0 X 7-0   Wood Door X HM Frame\nTot Qty\n";
        let f2 = facts(two, "Sample Door Hardware");
        let g: Vec<(Option<&str>, Option<f64>)> =
            f2.iter().filter(|x| x.key == "openings.hardware_set").map(|x| (x.scope.split('|').next(), x.number)).collect();
        assert_eq!(g, vec![(Some("9"), Some(4.0)), (Some("9"), Some(1.0)), (Some("10"), Some(3.0))]);
        assert_eq!(num(&f2, "openings.doors_listed"), Some(8.0));
        let list: Vec<(&str, &str)> = f.iter().filter(|x| x.key == "openings.door_set").map(|x| (x.scope.as_str(), x.value.as_str())).collect();
        assert_eq!(list, vec![("A1", "door A1: set 5"), ("B7", "door B7: set 6"), ("A2", "door A2: set 5")]);
        let acc = "Robe Hook\nRH-10:  AB123   QTY-40\n4 EACH - GB-1: CD18 / GB-2: CD24\nTB-5: XY1 QTY-2 / TB-6: XY2 QTY-3";
        let f = facts(acc, "Sample Guest Bath Accessories");
        let a: Vec<&Fact> = f.iter().filter(|x| x.key == "specialties.accessory").collect();
        assert_eq!(a.len(), 5, "{a:?}");
        assert!(a.iter().any(|x| x.value == "RH-10 AB123" && x.number == Some(40.0) && x.scope.contains("unit rooms")));
        assert!(a.iter().any(|x| x.value.starts_with("GB-2") && x.number == Some(4.0)));
        assert!(a.iter().any(|x| x.value.starts_with("TB-6") && x.number == Some(3.0)));
    }

    #[test]
    fn only_the_latest_revision_and_the_plain_copy_are_read() {
        let dir = std::env::temp_dir().join(format!("cadaddy-tradedocs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (sub, files) in
            [("Pkg/Rev 1-0", vec!["a.txt"]), ("Pkg/Rev 1-2", vec!["b.txt", "b - Reviewed.txt"]), ("Pkg/Rev 1-10", vec!["c Reviewed.txt"])]
        {
            let d = dir.join(sub);
            std::fs::create_dir_all(&d).unwrap();
            for f in files {
                std::fs::write(d.join(f), "x").unwrap();
            }
        }
        let got: Vec<String> =
            files_under(&[dir.to_string_lossy().to_string()]).iter().map(|f| f.rsplit(['/', '\\']).next().unwrap_or_default().to_string()).collect();
        // Rev 1-10 is the latest; its only file is a reviewed copy, so it is read.
        assert_eq!(got, vec!["c Reviewed.txt".to_string()]);
        std::fs::remove_dir_all(dir.join("Pkg/Rev 1-10")).unwrap();
        let got: Vec<String> =
            files_under(&[dir.to_string_lossy().to_string()]).iter().map(|f| f.rsplit(['/', '\\']).next().unwrap_or_default().to_string()).collect();
        assert_eq!(got, vec!["b.txt".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(revision(std::path::Path::new("x/Rev 5-1")), Some(vec![5, 1]));
        assert_eq!(revision(std::path::Path::new("x/Reviews")), None);
    }

    #[test]
    fn later_revisions_replace_and_texts_parse() {
        let a = Fact::new("framing.trusses_listed", "10", Some(10.0), "rev 1", "");
        let b = Fact::new("framing.trusses_listed", "12", Some(12.0), "rev 2", "");
        let k = keep_latest(vec![a, b]);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].number, Some(12.0));
        assert_eq!(feet_inches("4'-0\""), Some(4.0));
        assert_eq!(feet_inches("3'-6\""), Some(3.5));
        assert_eq!(feet_inches("18\""), Some(1.5));
        assert_eq!(tail_number("x 11 7/8"), Some(11.875));
        assert_eq!(tail_number("PLANK LVT-1 6"), Some(6.0));
        assert_eq!(tail_number("x 5/8"), Some(0.625));
        assert_eq!(wire_style("WWF 6X6-W2.9XW2.9 TYP"), Some("6x6-W2.9xW2.9".into()));
        assert_eq!(wire_style("ROOM 6X6 NOTHING"), None);
        assert!(trades_of("Sample Toilet Accessories").contains(&"specialties"));
        assert!(trades_of("Electrical Gear").is_empty());
        let f = Fact::new("concrete.vapor_mil", "10 mil", Some(10.0), "submittal X p.2", "q");
        assert_eq!(Fact::from_json(&f.to_json()), Some(f));
        assert_eq!(page_at("--- page 3 of 9 ---\nabc", 22), Some(3));
    }
}
