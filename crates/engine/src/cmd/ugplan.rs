//! The underground plan's work (Q6148): what the documents call for below the slab or in the
//! ground, by trade, where it goes, and what CADaddy proposes there.
//!
//! - [`callouts`]: a sheet's notes, keynotes and legend line types calling for buried work (the
//!   words of `ugplan.json`: below grade, under the slab, and work out to the site, which is in
//!   the ground by nature), each with its trade, what it is and what its words give (count, size,
//!   material, least cover, steel elbows, the room it goes to).
//! - [`place`]: the called work CADaddy can locate from the model: a service from its utility pad
//!   to the service gear, telecom service conduits to their room, an EV charger's feed out of its
//!   panel; each end inside the building on its gear or room, the site end by rule outside the
//!   slab edge nearest it (the site plan isn't registered to the building).
//! - [`stack_bases`]: the drainage stacks of the slab level carried below the floor to the
//!   building drain.
//! - [`slab_drains`]: the slab level's horizontal drainage, read off its plans with no height of
//!   its own, under its floor at the building drain's invert (not in its ceiling).
//! - [`weigh`]: each feed whose two ends are on the slab level, under the slab against overhead,
//!   with its reasons from the documents and the rules, and its alternative.
//!
//! Every value comes from the documents or from `ugplan.json` (rules data, each with its source).

use cadaddy_mepfix::key;
use std::collections::BTreeMap;

use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, MepEquipment, MepRun};
use serde::Deserialize;
use serde_json::{Value, json};

/// The system of electrical work below the slab or in the ground.
pub(crate) const E_UG: &str = "E-UG";
/// The systems of plumbing below the slab: `P-UG-<its service>` (`P-UG-SAN`).
pub(crate) const P_UG: &str = "P-UG";

const RULES: &str = include_str!("ugplan.json");

/// Callouts one sheet gives, at most (hostile input).
const MAX_CALLOUTS: usize = 200;
/// Runs, feeders and circuits looked at, at most.
const MAX_ITEMS: usize = 5_000;
/// A spec's runs scanned, at most: the cap on what is worked on ([`MAX_ITEMS`]) counts the
/// runs that qualify (a large job's drains and stacks come after thousands of other runs).
const MAX_SCAN: usize = 200_000;
/// Characters of a callout kept.
const MAX_TEXT: usize = 600;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Kind {
    pub what: String,
    pub trade: String,
    pub words: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Legend {
    pub below_words: Vec<String>,
    pub max_chars: usize,
    pub abbr_reach_h: f64,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Depths {
    pub conduit_under_slab_ft: f64,
    pub conduit_source: String,
    pub service_cover_in: f64,
    pub service_source: String,
    pub drain_invert_ft: f64,
    pub drain_source: String,
    /// Why the slab level's untagged horizontal drains run under its floor ([`slab_drains`]).
    pub slab_drain_source: String,
    pub water_ft: f64,
    pub water_source: String,
    pub sump_discharge_in: f64,
    pub sump_source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Site {
    pub stub_ft: f64,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Stubup {
    pub conduit_top_ft: f64,
    pub telecom_top_ft: f64,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ProposalRules {
    pub parallel_min: u32,
    pub big_conduit_in: f64,
    pub under_cheaper: f64,
    pub branch_min_amps: f64,
    /// A row's load whose name has one of these is an elevator's: its hoistway.
    pub hoistway_words: Vec<String>,
    pub code: Vec<String>,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Sleeve {
    pub oversize_in: f64,
    pub item: String,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BearingPlane {
    pub angle_deg: f64,
    pub source: String,
}

/// How the slab level's buried drains are sloped between the plans' inverts ([`slope_drains`]).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SlopeRules {
    /// `[largest size (in), least fall (in per ft)]`, smallest size first.
    pub min_fall: Vec<[f64; 2]>,
    pub fall_source: String,
    /// Longest piece a sloped run is cut into (feet): its segments step down at this spacing.
    pub piece_ft: f64,
    /// How far from a drain an invert note may sit (feet).
    pub reach_ft: f64,
    /// How near two runs' ends (or an end and a run) are to join (feet).
    pub join_ft: f64,
    pub join_source: String,
    pub min_depth_ft: f64,
    pub min_depth_source: String,
    pub source: String,
}

impl SlopeRules {
    /// The code's least fall for a pipe of `size_in`, feet per foot.
    pub(crate) fn least_fall(&self, size_in: f64) -> f64 {
        let size = if size_in.is_finite() && size_in > 0.0 { size_in } else { 4.0 };
        self.min_fall.iter().find(|r| size <= r[0] + 1e-9).or(self.min_fall.last()).map_or(0.0, |r| r[1].max(0.0) / 12.0)
    }
}

/// `ugplan.json`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub site_words: Vec<String>,
    /// A note asks for work when it has one of these (a schedule row or a legend's name doesn't).
    pub action_words: Vec<String>,
    /// Rooms telecom service conduits go to when the note names none.
    pub telecom_rooms: Vec<String>,
    pub site_source: String,
    pub trade_words: BTreeMap<String, Vec<String>>,
    pub kinds: Vec<Kind>,
    pub legend: Legend,
    pub depths: Depths,
    pub site: Site,
    pub stubup: Stubup,
    pub proposal: ProposalRules,
    pub sleeve: Sleeve,
    pub bearing_plane: BearingPlane,
    pub slope: SlopeRules,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

fn has_any(up: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.is_empty() && up.contains(w.as_str()))
}

// ---------------- detect ----------------

/// Buried work one note, keynote or legend line type calls for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Callout {
    /// `E` or `P`.
    pub trade: String,
    pub sheet: String,
    /// `note`, `keynote` or `legend`.
    pub from: &'static str,
    /// Its number in its list (a keynote's), or a legend line type's abbreviation.
    pub mark: Option<String>,
    pub text: String,
    /// What it is ([`Kind::what`]), `other` when no kind's words are in it.
    pub what: String,
    /// In the ground by its own words (`BELOW GRADE`), not only for going to the site.
    pub said_buried: bool,
    pub count: u32,
    pub size_in: Option<f64>,
    pub material: String,
    /// The least cover the note asks for, inches.
    pub cover_in: Option<f64>,
    /// Steel elbows and risers.
    pub steel_ells: bool,
    /// The room it goes to (`… TO DATA ROOM`).
    pub room: Option<String>,
}

impl Callout {
    pub(crate) fn json(&self) -> Value {
        json!({
            "trade": self.trade, "sheet": self.sheet, "from": self.from, "mark": self.mark, "text": self.text, "what": self.what,
            "said_buried": self.said_buried, "count": self.count, "size_in": self.size_in, "material": self.material,
            "cover_in": self.cover_in, "steel_ells": self.steel_ells, key::ROOM: self.room,
        })
    }
    /// How it is cited: `E-101 keynote 4`, `P-001 legend CWUS`, `E-501 note`.
    pub(crate) fn cite(&self) -> String {
        match (&self.mark, self.from) {
            (Some(m), "legend") => format!("{} legend {m}", self.sheet),
            (Some(m), _) => format!("{} keynote {m}", self.sheet),
            (None, f) => format!("{} {f}", self.sheet),
        }
    }
}

/// A count in words or digits: `TWO`, `(2)`, `2`.
fn count_word(w: &str) -> Option<u32> {
    let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let n = match w {
        "ONE" => 1,
        "TWO" => 2,
        "THREE" => 3,
        "FOUR" => 4,
        "FIVE" => 5,
        "SIX" => 6,
        "SEVEN" => 7,
        "EIGHT" => 8,
        "NINE" => 9,
        "TEN" => 10,
        _ => w.parse::<u32>().ok()?,
    };
    (1..=50).contains(&n).then_some(n)
}

/// A size word in inches: `5"`, `1-1/2"`, `24"`.
fn inches(w: &str) -> Option<f64> {
    let t = w.trim_start_matches('(').trim_end_matches([',', '.', ';', ')']);
    let t = t.strip_suffix('"')?;
    // `1-1/2`, `3/4`, `48`, `4.5`.
    let frac = |v: &str| -> Option<f64> {
        match v.split_once('/') {
            Some((a, b)) => {
                let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                (b > 0.0).then(|| a / b)
            }
            None => v.parse::<f64>().ok(),
        }
    };
    let v = match t.split_once('-') {
        Some((whole, f)) if f.contains('/') => whole.parse::<f64>().ok()? + frac(f)?,
        _ => frac(t)?,
    };
    (v.is_finite() && v > 0.0 && v <= 120.0).then_some(v)
}

/// What a callout's words give.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Parsed {
    pub count: Option<u32>,
    pub size_in: Option<f64>,
    pub material: String,
    pub cover_in: Option<f64>,
    pub steel_ells: bool,
    pub room: Option<String>,
}

/// Read a callout's words: `TWO (2) 5" SCH. 40 PVC CONDUIT WITH STEEL ELLS AND RISERS, MIN. 48"
/// BELOW GRADE` → 2, 5", PVC Sch 40, 48" cover, steel elbows.
pub(crate) fn parse(text: &str) -> Parsed {
    let up = text.to_ascii_uppercase().replace(['\u{201d}', '\u{2033}'], "\"");
    // `(2)4"` printed tight is `(2) 4"`: the count, then the size.
    let mut spaced = String::with_capacity(up.len() + 8);
    let mut prev = ' ';
    for c in up.chars() {
        if prev == ')' && c.is_ascii_digit() {
            spaced.push(' ');
        }
        spaced.push(c);
        prev = c;
    }
    let up = spaced;
    let words: Vec<&str> = up.split_whitespace().take(400).collect();
    // `(2)` first (the digits a count in words repeats), else a count word before the size.
    let mut p = Parsed {
        count: words.iter().find(|w| w.starts_with('(') && w.trim_end_matches([',', '.']).ends_with(')')).and_then(|w| count_word(w)),
        ..Parsed::default()
    };
    for (i, w) in words.iter().enumerate() {
        let Some(v) = inches(w) else { continue };
        let next: Vec<&str> = words.iter().skip(i + 1).take(4).copied().collect();
        let first = next.first().copied().unwrap_or_default();
        if first.starts_with("BELOW") || first.starts_with("COVER") || first.starts_with("DEEP") {
            // `48" BELOW GRADE`: a depth; the least one asked for is kept.
            p.cover_in = Some(p.cover_in.map_or(v, |c: f64| c.max(v)));
            continue;
        }
        if p.size_in.is_none()
            && next
                .iter()
                .any(|n| cadaddy_mepfix::wordrules::words("conduit.size_follow_words").iter().any(|k| n.trim_start_matches('(').starts_with(k)))
        {
            p.size_in = Some(v);
            if p.count.is_none() {
                p.count = i.checked_sub(1).and_then(|j| words.get(j)).and_then(|w| count_word(w));
            }
        }
    }
    // `MINIMUM OF 24" BELOW`: the depth's number comes before BELOW, read above.
    let sch = |n: &str| up.contains(&format!("SCH. {n}")) || up.contains(&format!("SCH {n}")) || up.contains(&format!("SCHEDULE {n}"));
    // PVC first: `PVC CONDUIT WITH RGS ELBOWS` is PVC with steel elbows.
    p.material = if sch("80") {
        "PVC Sch 80".into()
    } else if sch("40") || up.contains("PVC") {
        "PVC Sch 40".into()
    } else if up.contains("RGS") || up.contains("RIGID GALV") || up.contains("RMC") {
        "RGS".into()
    } else if up.contains("TYPE 'K'") || up.contains("TYPE K") {
        "Copper Type K".into()
    } else {
        String::new()
    };
    p.steel_ells = cadaddy_mepfix::wordrules::words("conduit.steel_elbow_words").iter().any(|k| up.contains(k));
    // `… TO DATA ROOM …`: the word(s) between TO and ROOM.
    if let Some(i) = words.iter().position(|w| w.trim_end_matches([',', '.']) == "ROOM").filter(|i| *i > 0) {
        let to = words.iter().take(i).rposition(|w| *w == "TO");
        if let Some(j) = to.filter(|j| i - j <= 3) {
            let name = words
                .get(j + 1..i)
                .map(|v| v.iter().filter(|w| !matches!(**w, "THE" | "A" | "AN")).copied().collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            if !name.is_empty() {
                p.room = Some(name);
            }
        }
    }
    p
}

/// The kind a callout's words say, and its trade.
fn kind_of(up: &str, r: &Rules) -> Option<(&'static str, String)> {
    r.kinds.iter().find(|k| has_any(up, &k.words)).map(|k| (leak_what(&k.what), k.trade.clone()))
}

/// The kinds' names as `'static` (the table is static data).
fn leak_what(what: &str) -> &'static str {
    match what {
        "service_primary" => "service_primary",
        "service_secondary" => "service_secondary",
        "telecom" => "telecom",
        "floor_box" => "floor_box",
        "ev_charger" => "ev_charger",
        "site_power" => "site_power",
        "branch_below" => "branch_below",
        "water" => "water",
        "sanitary" => "sanitary",
        "vent" => "vent",
        "storm" => "storm",
        _ => "other",
    }
}

/// A sheet number's trade: its discipline letters (`E-101` electrical, `P-201` plumbing).
pub(crate) fn sheet_trade(sheet: &str) -> Option<&'static str> {
    let t = sheet.trim();
    let disc: String = t.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    // Letters then a number (`E-101`, `P2.01`, `E101`).
    if !t.get(disc.len()..).unwrap_or_default().trim_start_matches(['-', '.', ' ']).starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    cadaddy_mepfix::wordrules::pair_value("sheets.underground_trade_prefix", disc.to_ascii_uppercase().as_str())
}

/// The trade of a callout: its kind's, else its words', else its sheet's.
fn trade_of(up: &str, sheet: &str, kind: Option<&str>, r: &Rules) -> Option<String> {
    if let Some(k) = kind {
        return Some(k.to_string());
    }
    let by_words: Vec<&String> = r.trade_words.iter().filter(|(_, w)| has_any(up, w)).map(|(t, _)| t).collect();
    match by_words.as_slice() {
        [one] => Some((*one).clone()),
        _ => sheet_trade(sheet).map(str::to_string).or_else(|| by_words.first().map(|t| (*t).clone())),
    }
}

/// An abbreviation as a legend draws it with its line: 2 to 6 capitals (and digits), not a
/// number or a sheet's grid label.
fn abbreviation(v: &str) -> bool {
    let t = v.trim();
    (2..=6).contains(&t.len()) && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && t.chars().any(|c| c.is_ascii_uppercase())
}

/// The callouts one sheet gives: notes and keynotes calling for buried work (by their words, or
/// for going out to the site), and its legend's line types for work below the slab.
pub(crate) fn callouts(sheet: &str, texts: &[TextItem]) -> Vec<Callout> {
    let r = rules();
    let mut out: Vec<Callout> = Vec::new();
    // The legend first: a short description saying below the slab, its abbreviation drawn beside
    // it (`CWUS  COLD WATER PIPING (UNDER SLAB)`).
    let lg = &r.legend;
    for t in texts.iter().take(200_000) {
        if out.len() >= MAX_CALLOUTS {
            break;
        }
        let up = t.value.trim().to_ascii_uppercase();
        if up.len() > lg.max_chars || t.rotation.abs() > 0.01 || !t.height.is_finite() || t.height <= 0.0 || !has_any(&up, &lg.below_words) {
            continue;
        }
        // A note's sentence isn't a legend's line type.
        if up.split_whitespace().count() > 8 || has_any(&up, &r.action_words) || up.contains("SHALL") {
            continue;
        }
        let reach = lg.abbr_reach_h * t.height;
        let near: Vec<(f64, f64, String)> = texts
            .iter()
            .filter(|o| abbreviation(&o.value) && o.rotation.abs() <= 0.01)
            .map(|o| ((o.at - t.at).len(), (o.at.y - t.at.y).abs(), o.value.trim().to_string()))
            .filter(|(d, _, _)| d.is_finite() && *d <= reach)
            .collect();
        // An abbreviation starts as its description does (`CWUS`, `COLD WATER …`); the one on
        // its row first (a legend's rows are its line types); then the nearest.
        let initial = up.trim_start_matches(|c: char| !c.is_ascii_alphanumeric()).chars().next();
        let abbr = near
            .iter()
            .min_by(|a, b| {
                let key = |x: &(f64, f64, String)| (x.2.chars().next() != initial, x.1 > 0.8 * t.height);
                key(a).cmp(&key(b)).then(a.0.total_cmp(&b.0))
            })
            .map(|(_, _, v)| v.clone());
        // A line type is drawn with its abbreviation.
        if abbr.is_none() {
            continue;
        }
        let kind = kind_of(&up, r);
        let Some(trade) = trade_of(&up, sheet, kind.as_ref().map(|k| k.1.as_str()), r) else { continue };
        let c = Callout {
            trade,
            sheet: sheet.to_string(),
            from: "legend",
            mark: abbr,
            text: t.value.trim().to_string(),
            what: kind.map_or("other", |k| k.0).to_string(),
            said_buried: true,
            count: 1,
            ..Callout::default()
        };
        if !out.iter().any(|o| o.text == c.text) {
            out.push(c);
        }
    }
    let legend_texts: Vec<String> = out.iter().map(|c| c.text.to_ascii_uppercase()).collect();
    let site = |t: &str| has_any(&t.to_ascii_uppercase(), &r.site_words);
    for (mark, text) in super::keynotes::notes_matching(texts, |t| super::keynotes::buried(t) || site(t)) {
        if out.len() >= MAX_CALLOUTS {
            break;
        }
        let text: String = text.chars().take(MAX_TEXT).collect();
        let up = text.to_ascii_uppercase();
        if legend_texts.iter().any(|l| up.trim() == l.as_str()) {
            continue;
        }
        let said_buried = super::keynotes::buried(&up);
        let kind = kind_of(&up, r);
        let p = parse(&text);
        // Work out to the site is in the ground only when it names something buried work is, and
        // asks for it (a schedule row or a legend's name, `CAR CHARGER`, asks nothing).
        if !said_buried && (kind.is_none() || !(has_any(&up, &r.action_words) || p.size_in.is_some())) {
            continue;
        }
        // A legend's name or a schedule's heading (a few words, no request, no size) isn't a note.
        if up.split_whitespace().count() < 4 && !has_any(&up, &r.action_words) && p.size_in.is_none() {
            continue;
        }
        let Some(trade) = trade_of(&up, sheet, kind.as_ref().map(|k| k.1.as_str()), r) else { continue };
        let c = Callout {
            trade,
            sheet: sheet.to_string(),
            from: if mark.is_some() { key::KEYNOTE } else { "note" },
            mark,
            what: kind.map_or("other", |k| k.0).to_string(),
            said_buried,
            count: p.count.unwrap_or(1),
            size_in: p.size_in,
            material: p.material,
            cover_in: p.cover_in,
            steel_ells: p.steel_ells,
            room: p.room,
            text,
        };
        if !out.iter().any(|o| o.text == c.text) {
            out.push(c);
        }
    }
    out
}

/// Whether a sheet's view title is a plan of buried work for `trade` (its sheet's trade, or a
/// title naming the trade).
pub(crate) fn plan_title_trade(sheet: &str, title: &str) -> Option<&'static str> {
    let up = title.to_ascii_uppercase();
    sheet_trade(sheet).or(if up.contains("ELECTRICAL") || up.contains("POWER") {
        Some("E")
    } else if up.contains("PLUMBING") || up.contains("SANITARY") || up.contains("WATER") {
        Some("P")
    } else {
        None
    })
}

// ---------------- the model's places ----------------

fn upf(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// The slab level: the lowest storey (the first, when none has an elevation).
pub(crate) fn slab_level(sp: &BuildingSpec) -> Option<String> {
    sp.levels
        .iter()
        .filter(|l| l.elevation_ft.is_finite())
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        .or_else(|| sp.levels.first())
        .map(|l| l.name.clone())
}

/// A run below the slab: on the slab level and below its floor (a run under an upper floor is in
/// the ceiling of the floor below, not in the ground).
pub(crate) fn below_slab(sp: &BuildingSpec, r: &MepRun) -> bool {
    let Some(slab) = slab_level(sp) else { return false };
    let lowest = r.bottoms_ft.iter().copied().filter(|b| b.is_finite()).fold(f64::INFINITY, f64::min);
    let here = sp.level(&r.level).map_or(f64::NAN, |l| l.elevation_ft);
    let base = sp.level(&slab).map_or(0.0, |l| l.elevation_ft);
    lowest.is_finite() && lowest < -1e-6 && (r.level.eq_ignore_ascii_case(&slab) || (here.is_finite() && here + lowest < base - 1e-6))
}

/// Its system is underground work's (`E-UG`, `P-UG-…`).
pub(crate) fn ug_system(name: &str) -> bool {
    name.eq_ignore_ascii_case(E_UG) || name.to_ascii_uppercase().starts_with(&format!("{P_UG}-")) || name.eq_ignore_ascii_case(P_UG)
}

/// A run a feeder's route made (its source names the feeder, `feeder 7 SB1→P2`), above or
/// below the slab.
pub(crate) fn is_feeder_run(r: &MepRun) -> bool {
    r.system == super::gearbuild::FEEDER_SYSTEM || (r.system == E_UG && r.source_sheet.starts_with("feeder "))
}

/// The slab's outline `[x0, y0, x1, y1]` (its exterior walls' extent), else the level's region.
pub(crate) fn slab_box(sp: &BuildingSpec, level: &str) -> Option<[f64; 4]> {
    let walls: Vec<&[f64; 4]> = sp
        .shells
        .iter()
        .find(|(l, _)| l.eq_ignore_ascii_case(level))
        .map(|(_, b)| b.iter().filter(|b| b.iter().all(|v| v.is_finite())).collect())
        .unwrap_or_default();
    if !walls.is_empty() {
        return Some(walls.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, b| {
            [a[0].min(b[0]).min(b[2]), a[1].min(b[1]).min(b[3]), a[2].max(b[0]).max(b[2]), a[3].max(b[1]).max(b[3])]
        }));
    }
    sp.level(level)
        .and_then(|l| l.region)
        .filter(|r| r.iter().all(|v| v.is_finite()))
        .map(|r| [r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])])
}

/// The point on the slab's edge nearest `p`, and the way out (a unit vector).
pub(crate) fn nearest_edge(b: [f64; 4], p: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let px = p[0].clamp(b[0], b[2]);
    let py = p[1].clamp(b[1], b[3]);
    let sides = [
        ((px - b[0]).abs(), [b[0], py], [-1.0, 0.0]),
        ((b[2] - px).abs(), [b[2], py], [1.0, 0.0]),
        ((py - b[1]).abs(), [px, b[1]], [0.0, -1.0]),
        ((b[3] - py).abs(), [px, b[3]], [0.0, 1.0]),
    ];
    sides.into_iter().min_by(|a, c| a.0.total_cmp(&c.0)).map_or((p, [0.0, -1.0]), |(_, e, n)| (e, n))
}

fn centre(e: &MepEquipment) -> [f64; 2] {
    [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]
}

/// A room of the slab level: its name (capitals) and outline (plan, sheet units).
#[derive(Clone, Debug, Default)]
pub(crate) struct Room {
    pub level: String,
    pub name: String,
    pub outline: Vec<[f64; 2]>,
    /// The names other trades' sheets give it and its function's (`MDF`), capitals (Q6180): a
    /// note's room is found by them too.
    pub aka: String,
    /// What it is for, from the rules' room names (`mdf`, `idf`, `telecom`), when known.
    pub function: Option<String>,
}

fn room_centre(r: &Room) -> Option<[f64; 2]> {
    let n = r.outline.len();
    (n >= 3).then(|| {
        let (sx, sy) = r.outline.iter().fold((0.0, 0.0), |a, p| (a.0 + p[0], a.1 + p[1]));
        [sx / n as f64, sy / n as f64]
    })
}

/// Whether a name has `word` as a whole word.
fn has_word(name: &str, word: &str) -> bool {
    !word.is_empty() && name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case(word))
}

/// The service gear on the slab level: a switchboard or switchgear, else the gear feeders leave
/// and none arrives at.
pub(crate) fn service_gear<'a>(sp: &'a BuildingSpec, slab: &str) -> Option<&'a MepEquipment> {
    // Site gear (the utility's transformer) feeds the service gear; it isn't it.
    let on = |e: &&MepEquipment| e.level.eq_ignore_ascii_case(slab) && !super::utilityxfmr::is_site(e);
    sp.mep
        .equipment
        .iter()
        .filter(on)
        .find(|e| {
            let k = e.kind.to_ascii_lowercase();
            k.contains("switchboard") || k.contains("switchgear") || k.contains("service")
        })
        .or_else(|| {
            let from_site =
                |f: &&cadaddy_walk3d::Feeder| sp.mep.equipment.iter().any(|x| super::utilityxfmr::is_site(x) && x.tag.eq_ignore_ascii_case(&f.from));
            sp.mep.equipment.iter().filter(on).find(|e| {
                sp.mep.feeders.iter().any(|f| f.from.eq_ignore_ascii_case(&e.tag))
                    && !sp.mep.feeders.iter().filter(|f| !from_site(f)).any(|f| f.to.eq_ignore_ascii_case(&e.tag))
            })
        })
}

/// A buried conduit run (`E-UG`): `pts` at `depth_ft` below the floor to its top.
fn ug_run(level: &str, src: &str, pts: Vec<[f64; 2]>, size: f64, bottom: f64, why: &str, size_from: &str) -> MepRun {
    let mut r = super::printcond::run(E_UG, level, src, pts, size, bottom);
    r.height_source = why.to_string();
    r.size_source = size_from.to_string();
    r
}

/// A stub-up: from `bottom` below the floor up to `top`.
fn ug_riser(level: &str, src: &str, at: [f64; 2], size: f64, bottom: f64, top: f64, why: &str, size_from: &str) -> MepRun {
    let mut r = ug_run(level, src, vec![at], size, bottom, why, size_from);
    r.top_ft = Some(top);
    r
}

/// How a called run's height source starts (`called: E-101 note (service_primary)`): the runs
/// [`place`] makes, so a rerun replaces them.
pub(crate) const CALLED_PREFIX: &str = "called: ";
/// What a called run's height source says when its callout asks for steel elbows and risers.
pub(crate) const STEEL_ELLS: &str = "steel elbows and risers";
/// How a proposal's runs' source starts (`ug feeder 7 SB1→P2`).
pub(crate) const PROPOSAL_PREFIX: &str = "ug ";

/// Runs this module made (called, proposed, stack bases): a rerun of the job replaces them.
pub(crate) fn made_here(r: &MepRun) -> bool {
    // Site work's runs a note calls are the site work step's (they carry the same mark).
    (r.height_source.starts_with(CALLED_PREFIX) && !r.source_sheet.starts_with(super::sitework::SOURCE_PREFIX))
        || r.source_sheet.starts_with(PROPOSAL_PREFIX)
        // The site services a civil plan brings in are the site work step's (Q6597).
        || (r.system.to_ascii_uppercase().starts_with(&format!("{P_UG}-")) && !r.source_sheet.starts_with(super::sitework::SOURCE_PREFIX))
}

/// The feeder out of the site transformer `from` that reaches the service gear `to`, straight or
/// through the gear between them (`CT cabinet → disconnect → meter`), and the gear it passes.
fn service_chain<'a>(sp: &'a BuildingSpec, from: &str, to: &str) -> Option<(&'a cadaddy_walk3d::Feeder, Vec<String>)> {
    const MAX_HOPS: usize = 6;
    for first in sp.mep.feeders.iter().take(MAX_ITEMS).filter(|f| f.from.eq_ignore_ascii_case(from)) {
        let mut via: Vec<String> = Vec::new();
        let mut at = first;
        for _ in 0..MAX_HOPS {
            if at.to.eq_ignore_ascii_case(to) {
                return Some((first, via));
            }
            if via.iter().any(|v| v.eq_ignore_ascii_case(&at.to)) || at.to.eq_ignore_ascii_case(from) {
                break;
            }
            via.push(at.to.clone());
            match sp.mep.feeders.iter().take(MAX_ITEMS).find(|f| f.from.eq_ignore_ascii_case(&at.to)) {
                Some(next) => at = next,
                None => break,
            }
        }
    }
    None
}

/// What [`place`] did with one callout.
#[derive(Clone, Debug)]
pub(crate) struct Fate {
    pub callout: usize,
    /// `placed`, `placed_elsewhere` (an earlier step built it: the keynotes' floor box) or
    /// `not_placed`.
    pub status: &'static str,
    pub runs: usize,
    pub how: String,
    /// Called work the model has nowhere to put (the room or gear its note names isn't in the
    /// model): the question for the engineer. CADaddy never guesses the place.
    pub ask: Option<String>,
}

/// The called electrical work CADaddy can locate: each a solid `E-UG` run (and its stub-ups), its
/// source the callout. `already` says whether an earlier step built a callout's work (the
/// keynotes' floor-box conduit).
pub(crate) fn place(sp: &BuildingSpec, rooms: &[Room], called: &[Callout], already: &dyn Fn(&Callout) -> bool) -> (Vec<MepRun>, Vec<Fate>) {
    let r = rules();
    let u = upf(sp);
    let mut runs = Vec::new();
    let mut fates = Vec::new();
    let Some(slab) = slab_level(sp) else { return (runs, fates) };
    let slab_b = slab_box(sp, &slab);
    let gear = service_gear(sp, &slab);
    // The utility's transformer the gear step placed (Q6307), and its service feeder to the gear.
    let site_xfmr = gear.and_then(|g| {
        sp.mep.equipment.iter().find(|e| {
            super::utilityxfmr::is_site(e)
                && e.kind.eq_ignore_ascii_case("transformer")
                && e.properties.get("FEEDS").is_some_and(|t| t.eq_ignore_ascii_case(&g.tag))
        })
    });
    // The service feeder: from the transformer to the gear, straight or through the gear between
    // them (a CT cabinet, a disconnect, a meter: Q6348, the chain the one-line draws).
    let service_feeder = site_xfmr.zip(gear).and_then(|(x, g)| service_chain(sp, &x.tag, &g.tag));
    let stub = r.site.stub_ft.max(1.0) * u;
    let site_point = |p: [f64; 2]| {
        slab_b.map(|b| {
            let (e, n) = nearest_edge(b, p);
            (e, [e[0] + n[0] * stub, e[1] + n[1] * stub])
        })
    };
    for (i, c) in called.iter().enumerate() {
        let fate = |status, n, how: String| Fate { callout: i, status, runs: n, how, ask: None };
        let unplaced = |how: String, ask: String| Fate { callout: i, status: "not_placed", runs: 0, how, ask: Some(ask) };
        if c.trade != "E" {
            // A sump's discharge routed under the slab to the outside: the sump where the panel
            // schedule's circuit for it says (an elevator's: in its hoistway).
            let up = c.text.to_ascii_uppercase();
            if c.what == "storm" && up.contains("SUMP") && c.from != "legend" {
                let pr = &r.proposal;
                let pit = sp
                    .mep
                    .panel_schedules
                    .iter()
                    .flat_map(|p| &p.circuits)
                    .map(|ci| ci.description.to_ascii_uppercase())
                    .find(|d| d.contains("SUMP") && has_any(d, &pr.hoistway_words))
                    .and_then(|_| {
                        sp.circulation
                            .iter()
                            .find(|x| x.level.eq_ignore_ascii_case(&slab) && matches!(x.kind, cadaddy_walk3d::CirculationKind::Hoistway))
                            .map(|x| x.at)
                    });
                match (pit.filter(|p| p.iter().all(|v| v.is_finite())), slab_b) {
                    (Some(at), Some(b)) => {
                        let (edge, n) = nearest_edge(b, at);
                        let out = [edge[0] + n[0] * u, edge[1] + n[1] * u];
                        let mut pts = vec![at, [edge[0], at[1]], edge, out];
                        if (edge[0] - at[0]).abs() < 1e-6 || (edge[1] - at[1]).abs() > (edge[0] - at[0]).abs() {
                            pts = vec![at, [at[0], edge[1]], edge, out];
                        }
                        pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
                        let size = c.size_in.unwrap_or(r.depths.sump_discharge_in);
                        let size_from = if c.size_in.is_some() { "note".to_string() } else { format!("rule: {}", r.depths.sump_source) };
                        let why = format!("{CALLED_PREFIX}{} ({})", c.cite(), c.what);
                        let sys = format!("{P_UG}-ST");
                        let mut run = super::printcond::run(&sys, &slab, &c.sheet, pts, size, -r.depths.drain_invert_ft);
                        run.height_source = why.clone();
                        run.size_source = size_from.clone();
                        let mut day = super::printcond::run(&sys, &slab, &c.sheet, vec![out], size, -r.depths.drain_invert_ft);
                        day.top_ft = Some(0.5);
                        day.height_source = why;
                        day.size_source = size_from;
                        runs.push(run);
                        runs.push(day);
                        fates.push(fate("placed", 2, "from the sump in the elevator's hoistway (its circuit on the panel schedule) under the slab to the nearest exterior wall, up to daylight".into()));
                    }
                    _ => fates.push(fate(
                        "not_placed",
                        0,
                        "no sump the panel schedules place (an elevator's, in its hoistway) on the slab level".into(),
                    )),
                }
                continue;
            }
            // Plumbing below the slab is what the plans draw: the pipes read below it and the
            // stacks' bases. A legend line type or a note alone locates nothing.
            let how = match (c.from, c.what.as_str()) {
                ("legend", _) => {
                    "a line type: placed where the plans' pipes are read below the slab (the PDF import keeps no line pattern, so lines drawn only by it aren't told apart)"
                }
                (_, "other") => "a requirement, not work to place (kept as its note)",
                _ => "no rule places it from a note alone (its tag on the plan isn't read)",
            };
            fates.push(fate("not_placed", 0, how.into()));
            continue;
        }
        if already(c) {
            fates.push(fate("placed_elsewhere", 0, "built by the keynotes step from its tag".into()));
            continue;
        }
        let why = format!("{CALLED_PREFIX}{} ({}{})", c.cite(), c.what, if c.steel_ells { format!(", {STEEL_ELLS}") } else { String::new() });
        let (size, size_from) = match c.size_in {
            Some(v) => (v, "note".to_string()),
            None => (super::keynotes::BURIED_MIN_IN, "rule: smallest trade size (the note gives none)".to_string()),
        };
        let cover_ft = c.cover_in.unwrap_or(r.depths.service_cover_in) / 12.0;
        let n_before = runs.len();
        let conduits = c.count.clamp(1, 20);
        let mut add = |pts: Vec<[f64; 2]>, bottom: f64, risers: &[([f64; 2], f64)]| {
            for _ in 0..conduits {
                if pts.len() >= 2 {
                    runs.push(ug_run(&slab, &c.sheet, pts.clone(), size, bottom, &why, &size_from));
                }
                for (at, top) in risers {
                    runs.push(ug_riser(&slab, &c.sheet, *at, size, bottom, *top, &why, &size_from));
                }
            }
        };
        match c.what.as_str() {
            "service_primary" | "service_secondary" => {
                let Some(g) = gear else {
                    fates.push(unplaced(
                        "no service gear on the slab level in the model".into(),
                        format!(
                            "{} calls for {}; the model has no service gear on {slab} to run it to. Where does it enter the building?",
                            c.cite(),
                            c.text.trim()
                        ),
                    ));
                    continue;
                };
                if c.what == "service_secondary"
                    && let (Some((f, via)), Some(x)) = (&service_feeder, site_xfmr)
                {
                    fates.push(fate(
                        "placed_elsewhere",
                        0,
                        format!(
                            "built as the service feeder {} {}→{}{} ({} x {}\" conduits, its conductors; {}) by the feeder routes",
                            f.tag,
                            x.tag,
                            via.iter().map(|v| format!("{v}→")).collect::<String>(),
                            g.tag,
                            f.conduits,
                            f.conduit_in,
                            f.source
                        ),
                    ));
                    continue;
                }
                let Some((edge, pad)) =
                    site_xfmr.and_then(|x| slab_b.map(|b| (nearest_edge(b, centre(x)).0, centre(x)))).or_else(|| site_point(centre(g)))
                else {
                    fates.push(fate("not_placed", 0, "the slab level has no outline".into()));
                    continue;
                };
                let bottom = -(cover_ft + size / 12.0);
                if c.what == "service_primary" {
                    // From the utility's side out past the pad to the pad, coming up in it.
                    let out = [pad[0] + (pad[0] - edge[0]), pad[1] + (pad[1] - edge[1])];
                    add(vec![out, pad], bottom, &[(pad, r.stubup.conduit_top_ft)]);
                    let how = match site_xfmr {
                        Some(x) => format!(
                            "utility to the pad transformer {} (proposed outside the slab edge nearest {}; locate from the site plan)",
                            x.tag, g.tag
                        ),
                        None => format!(
                            "utility to the pad transformer; pad by rule {} ft outside the slab edge nearest {} (locate from the site plan)",
                            r.site.stub_ft, g.tag
                        ),
                    };
                    fates.push(fate("placed", runs.len() - n_before, how));
                } else {
                    let gc = centre(g);
                    let pts = vec![pad, edge, [gc[0], edge[1]], gc];
                    let mut pts = pts;
                    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
                    add(pts, bottom, &[(pad, r.stubup.conduit_top_ft), (gc, r.stubup.conduit_top_ft.max(g.bottom_ft))]);
                    fates.push(fate(
                        "placed",
                        runs.len() - n_before,
                        format!("pad to {} (bottom entry), pad by rule outside the nearest slab edge", g.tag),
                    ));
                }
            }
            "telecom" => {
                let room_word = c.room.clone().unwrap_or_default();
                // The slab level's rooms first, then the levels up (a room upstairs: its riser).
                let elevation = |l: &str| sp.level(l).map_or(f64::INFINITY, |v| v.elevation_ft);
                let mut ordered: Vec<&Room> = rooms.iter().collect();
                ordered.sort_by(|a, b| elevation(&a.level).total_cmp(&elevation(&b.level)));
                let called = |rm: &Room, w: &str| has_word(&rm.name, w) || has_word(&rm.aka, w);
                let named = |w: &str| ordered.iter().copied().find(|rm| called(rm, w));
                // The room the note names (by any of its names), else a telecom room: by its
                // function (the service enters at the MDF), else by the rules' names.
                let by_function = || {
                    ["mdf", "telecom", "idf"]
                        .iter()
                        .find_map(|f| ordered.iter().copied().find(|rm| rm.function.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(f))))
                };
                let target = ordered
                    .iter()
                    .copied()
                    .find(|rm| !room_word.is_empty() && room_word.split_whitespace().all(|w| called(rm, w)))
                    .or_else(|| if room_word.is_empty() { by_function().or_else(|| r.telecom_rooms.iter().find_map(|w| named(w))) } else { None })
                    .and_then(|rm| room_centre(rm).map(|p| (rm.name.clone(), rm.level.clone(), p)));
                let room_word = if room_word.is_empty() { r.telecom_rooms.join("/") } else { room_word };
                let Some((name, room_level, at)) = target else {
                    fates.push(unplaced(
                        format!("no {room_word} (telecom) room in the model"),
                        format!(
                            "{} calls for {}; the model has no room named {room_word} on any level. Which room and level do the service conduits end in?",
                            c.cite(),
                            c.text.trim()
                        ),
                    ));
                    continue;
                };
                // Onto the slab level's plan (each level's plan has its own place in the drawing).
                let corner = |l: &str| sp.level(l).and_then(|v| v.region).map_or([0.0, 0.0], |g| [g[0], g[1]]);
                let (h, m) = (corner(&room_level), corner(&slab));
                let at = [at[0] - h[0] + m[0], at[1] - h[1] + m[1]];
                let rise = elevation(&room_level) - elevation(&slab);
                let rise = if rise.is_finite() { rise.max(0.0) } else { 0.0 };
                let Some((edge, out)) = site_point(at) else {
                    fates.push(fate("not_placed", 0, "the slab level has no outline".into()));
                    continue;
                };
                let bottom = -(cover_ft + size / 12.0);
                let mut pts = vec![out, edge, [at[0], edge[1]], at];
                pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
                add(pts, bottom, &[(at, rise + r.stubup.telecom_top_ft)]);
                let up = if rise > 0.0 { format!(", rising to it on {room_level}") } else { String::new() };
                fates.push(fate(
                    "placed",
                    runs.len() - n_before,
                    format!("from the street side under the slab to room {name}{up}; site end by rule outside the nearest slab edge"),
                ));
            }
            "ev_charger" | "site_power" => {
                // The panel whose schedule feeds it (a circuit described as it is).
                let words: Vec<&String> = r.kinds.iter().filter(|k| k.what == c.what).flat_map(|k| &k.words).collect();
                let row = sp.mep.panel_schedules.iter().find_map(|p| {
                    p.circuits.iter().find(|ci| words.iter().any(|w| ci.description.to_ascii_uppercase().contains(w.as_str()))).map(|ci| (p, ci))
                });
                let label = row.map(|(p, ci)| format!("{}-{}", p.panel.trim(), ci.number.trim()));
                // Its circuit built already from the site plan (its luminaires', its equipment's
                // home run): the same circuit is never buried twice.
                if let Some(l) = label.as_deref().filter(|l| super::ugcircuit::site_carries(sp, l)) {
                    fates.push(fate("placed_elsewhere", 0, format!("its circuit {l} is built by the site work from the site plan")));
                    continue;
                }
                let panel = row
                    .map(|(p, _)| p)
                    .and_then(|p| sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&p.panel) && e.level.eq_ignore_ascii_case(&slab)));
                let Some(pn) = panel else {
                    fates.push(unplaced(
                        format!("no panel on {slab} has a circuit for it"),
                        format!("{} calls for {}; no panel schedule on {slab} has its circuit. Which panel feeds it?", c.cite(), c.text.trim()),
                    ));
                    continue;
                };
                let pc = centre(pn);
                let Some((edge, out)) = site_point(pc) else {
                    fates.push(fate("not_placed", 0, "the slab level has no outline".into()));
                    continue;
                };
                let bottom = -(r.depths.conduit_under_slab_ft + size / 12.0);
                let mut pts = vec![pc, [pc[0], edge[1]], edge, out];
                if (edge[1] - pc[1]).abs() < 1e-6 || (edge[0] - pc[0]).abs() > (edge[1] - pc[1]).abs() {
                    pts = vec![pc, [edge[0], pc[1]], edge, out];
                }
                pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
                add(pts, bottom, &[(pc, r.stubup.conduit_top_ft.max(pn.bottom_ft))]);
                // Its runs carry its circuit (Q6348): its conductors pulled, its raceway sized by them.
                if let Some(l) = &label {
                    for (k, run) in runs.iter_mut().enumerate().skip(n_before) {
                        run.id = super::ugcircuit::run_id(&slab, l, format!("{}.{k}", c.sheet));
                    }
                }
                fates.push(fate(
                    "placed",
                    runs.len() - n_before,
                    format!("out of panel {} to the site; the site end by rule outside the nearest slab edge (locate from the site plan)", pn.tag),
                ));
            }
            // The slab level's branch homeruns the documents route below the slab (Q6348): the
            // routing carries each under the floor, stubbed up into its panel (every routing).
            "branch_below" if c.said_buried => fates.push(fate(
                "placed_elsewhere",
                0,
                format!("the routing carries the {slab} branch homeruns below the slab, as the note says (every routing)"),
            )),
            "floor_box" => fates.push(unplaced(
                "no keynote tag locates the floor box".into(),
                format!("{} calls for {}; no plan tag locates the box. Where is it?", c.cite(), c.text.trim()),
            )),
            _ => fates.push(fate("not_placed", 0, "no rule places this kind of work".into())),
        }
    }
    (runs, fates)
}

/// The RFIs for the called work [`place`] had nowhere to put (each fate with an `ask`), one per
/// callout, `at` the slab level's service gear when the model has it. Kind: a service entrance
/// for a utility's conduits, else work to settle before the pour. Ids hash the callout, so a
/// rerun updates its own.
pub(crate) fn unplaced_rfis(sp: &BuildingSpec, called: &[Callout], fates: &[Fate], max: usize) -> Vec<cadaddy_walk3d::Rfi> {
    use cadaddy_walk3d::RfiKind;
    let Some(slab) = slab_level(sp) else { return Vec::new() };
    let at = service_gear(sp, &slab).map_or([0.0, 0.0], centre);
    let mut out: Vec<cadaddy_walk3d::Rfi> = Vec::new();
    for f in fates.iter().filter(|f| f.status == "not_placed") {
        let (Some(ask), Some(c)) = (&f.ask, called.get(f.callout)) else { continue };
        if out.len() >= max {
            break;
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in c.cite().bytes().chain(c.text.bytes()) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-UGN{:08x}", h as u32);
        if out.iter().any(|r| r.id == id) {
            continue;
        }
        let kind =
            if matches!(c.what.as_str(), "service_primary" | "service_secondary" | "telecom") { RfiKind::ServiceEntrance } else { RfiKind::PourHold };
        out.push(cadaddy_walk3d::Rfi {
            id,
            kind: Some(kind),
            severity: kind.severity(),
            level: slab.clone(),
            at,
            sheets: vec![c.sheet.clone()],
            about: format!("underground work not placed: {}", c.cite()),
            issue: ask.clone(),
            assumed: format!("{}; nothing drawn for it on the underground sheet until answered.", f.how),
            topic: format!("underground: {}", c.what),
            ..cadaddy_walk3d::Rfi::default()
        });
    }
    out
}

/// Whether a run's system is a drainage service (sanitary, waste, storm).
pub(crate) fn is_drainage(system: &str) -> bool {
    cadaddy_mepfix::wordrules::words("pipes.drain_systems").iter().any(|d| d.eq_ignore_ascii_case(system.trim()))
}

/// How a slab drain's height source starts: a run [`slab_drains`] put under the floor.
pub(crate) const SLAB_DRAIN_PREFIX: &str = "below the slab: ";

/// The slab level's horizontal drainage (sanitary, waste, storm) that its plans give no height:
/// on the slab level it runs under the floor to the building drain, not in the ceiling (where a
/// default height or the plenum seating put it). Each such run goes to the drain's invert
/// (`depths.drain_invert_ft`), its height source saying so; a run with a height of its own (a
/// tag, a callout) and the risers keep theirs, and upper levels' drains stay in the ceiling below
/// them. Returns the runs moved and their length (drawing units). A rerun finds them moved.
pub(crate) fn slab_drains(sp: &mut BuildingSpec) -> (usize, f64) {
    let r = rules();
    let Some(slab) = slab_level(sp) else { return (0, 0.0) };
    let invert = -r.depths.drain_invert_ft.abs();
    if !invert.is_finite() {
        return (0, 0.0);
    }
    let mut moved = 0usize;
    let mut length = 0.0;
    for run in sp.mep.runs.iter_mut().take(MAX_SCAN) {
        if moved >= MAX_ITEMS {
            break;
        }
        let sys = run.system.to_ascii_uppercase();
        let untagged = matches!(run.height_source.trim().replace(' ', "-").as_str(), "" | "default" | "estimated-route");
        if !cadaddy_mepfix::wordrules::words("pipes.drain_systems").contains(&sys.as_str())
            || !run.level.eq_ignore_ascii_case(&slab)
            || !untagged
            || run.top_ft.is_some()
            || run.points.len() < 2
            || ug_system(&run.system)
        {
            continue;
        }
        run.bottoms_ft.fill(invert);
        if run.bottoms_ft.is_empty() {
            run.bottoms_ft.push(invert);
        }
        run.height_source = format!("{SLAB_DRAIN_PREFIX}{} ({} ft)", r.depths.slab_drain_source, r.depths.drain_invert_ft);
        run.reviewed = false;
        length += run.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).filter(|v| v.is_finite()).sum::<f64>();
        moved += 1;
    }
    (moved, length)
}

/// How a sloped slab drain's height source goes on after [`SLAB_DRAIN_PREFIX`].
pub(crate) const SLOPED_MARK: &str = "sloped between the plans' inverts";

/// Most invert notes, nodes of the drain network and pieces of one run [`slope_drains`] takes.
const MAX_INVERTS: usize = 500;
const MAX_NODES: usize = 100_000;
const MAX_PIECES: usize = 2_000;

/// What [`slope_drains`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sloped {
    /// Invert notes on the slab level.
    pub inverts: usize,
    /// Notes pinned to a drain under the floor.
    pub attached: usize,
    /// Notes with no such drain within reach (their text).
    pub unattached: Vec<String>,
    /// Connected drain networks with an invert (each sloped from its deepest).
    pub networks: usize,
    pub runs: usize,
    /// Spans between two inverts falling less than the code's least fall for their size (or
    /// against the flow): the plans' values are kept, each is for review.
    pub flatter_than_code: usize,
    /// Depths reached, feet below the floor (shallowest, deepest).
    pub range_ft: Option<(f64, f64)>,
}

impl Sloped {
    pub(crate) fn json(&self) -> Value {
        json!({
            "inverts": self.inverts,
            "attached": self.attached,
            "unattached": self.unattached,
            "networks": self.networks,
            "runs": self.runs,
            "flatter_than_code": self.flatter_than_code,
            "depth_ft": self.range_ft.map(|(a, b)| json!([a, b])),
            "source": rules().slope.source,
            "fall_source": rules().slope.fall_source,
        })
    }
}

/// Cut a run's segments into pieces no longer than `piece` (drawing units), each piece keeping
/// its segment's bottom: a sloped run steps down piece by piece.
fn cut_pieces(run: &mut MepRun, piece: f64) {
    if !(piece.is_finite() && piece > 0.0) || run.points.len() < 2 || run.bottoms_ft.len() + 1 != run.points.len() {
        return;
    }
    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(run.points.len());
    let mut bottoms: Vec<f64> = Vec::with_capacity(run.bottoms_ft.len());
    for (w, b) in run.points.windows(2).zip(run.bottoms_ft.iter()) {
        let [a, c] = w else { continue };
        let len = (c[0] - a[0]).hypot(c[1] - a[1]);
        let left = MAX_PIECES.saturating_sub(bottoms.len()).max(1);
        let n = if len.is_finite() { ((len / piece).ceil() as usize).clamp(1, left) } else { 1 };
        if pts.is_empty() {
            pts.push(*a);
        }
        for k in 1..=n {
            let t = k as f64 / n as f64;
            pts.push([a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]);
            bottoms.push(*b);
        }
    }
    if pts.len() == bottoms.len() + 1 {
        run.points = pts;
        run.bottoms_ft = bottoms;
    }
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-18 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dy * t)
}

/// A run's end on another run's middle (a branch into a main, within `join`): the main gets a
/// point there, so the branch joins it where it meets it (the main's pieces at most `piece`
/// long).
fn split_at_branches(sp: &mut BuildingSpec, idx: &[usize], piece: f64, join: f64) {
    use std::collections::HashMap;
    let c = piece + join;
    let cell = |p: [f64; 2]| ((p[0] / c).floor() as i64, (p[1] / c).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<(usize, usize)>> = HashMap::new();
    for (k, &i) in idx.iter().enumerate() {
        let Some(run) = sp.mep.runs.get(i) else { continue };
        for (j, w) in run.points.windows(2).enumerate() {
            if let [a, b] = w {
                grid.entry(cell([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])).or_default().push((k, j));
            }
        }
    }
    // (run, segment, along, point) for each branch end.
    let mut cuts: Vec<(usize, usize, f64, [f64; 2])> = Vec::new();
    for (k, &i) in idx.iter().enumerate() {
        let Some(run) = sp.mep.runs.get(i) else { continue };
        for p in run.points.first().into_iter().chain(run.points.last()) {
            let (cx, cy) = cell(*p);
            let mut best: Option<(f64, usize, usize, f64, [f64; 2])> = None;
            for key in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy))) {
                for &(k2, j2) in grid.get(&key).into_iter().flatten() {
                    if k2 == k {
                        continue;
                    }
                    let Some(other) = idx.get(k2).and_then(|i2| sp.mep.runs.get(*i2)) else { continue };
                    let (Some(a), Some(b)) = (other.points.get(j2), other.points.get(j2 + 1)) else { continue };
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let l2 = dx * dx + dy * dy;
                    if l2 <= 1e-18 {
                        continue;
                    }
                    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
                    let q = [a[0] + dx * t, a[1] + dy * t];
                    let d = dist2(*p, q);
                    // Onto a piece's end already: the network joins it there.
                    if d <= join && dist2(q, *a) > join && dist2(q, *b) > join && best.is_none_or(|x| d < x.0) {
                        best = Some((d, k2, j2, t, q));
                    }
                }
            }
            if let Some((_, k2, j2, t, q)) = best {
                cuts.push((k2, j2, t, q));
            }
        }
    }
    // Last first, so the earlier places stand.
    cuts.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.total_cmp(&a.2)));
    for (k, j, _, q) in cuts {
        let Some(run) = idx.get(k).and_then(|i| sp.mep.runs.get_mut(*i)) else { continue };
        if run.points.len() > MAX_PIECES || run.bottoms_ft.len() + 1 != run.points.len() {
            continue;
        }
        let Some(b) = run.bottoms_ft.get(j).copied() else { continue };
        run.points.insert(j + 1, q);
        run.bottoms_ft.insert(j, b);
    }
}

/// The slab level's buried drains (the runs [`slab_drains`] put under its floor) sloped between
/// the inverts its plans print (`mep.inverts`, depths below the finished floor): the drains
/// joined end to end, or end to run, are one network; its deepest invert is its outlet; each
/// other invert's path to the outlet falls evenly from the invert to the next one downstream;
/// a branch past every invert rises from where it joins at the code's least fall for its size
/// (`slope.min_fall`), never above `slope.min_depth_ft`. A network with no invert keeps the
/// rule's depth. A rerun gives the same result.
pub(crate) fn slope_drains(sp: &mut BuildingSpec) -> Sloped {
    use std::cmp::Reverse;
    use std::collections::{BinaryHeap, HashMap};
    let r = rules();
    let sl = &r.slope;
    let mut out = Sloped::default();
    let Some(slab) = slab_level(sp) else { return out };
    let u = upf(sp);
    let notes: Vec<cadaddy_walk3d::MepInvert> = sp
        .mep
        .inverts
        .iter()
        .filter(|v| v.level.eq_ignore_ascii_case(&slab) && v.depth_ft.is_finite() && v.depth_ft > 0.0 && v.at.iter().all(|c| c.is_finite()))
        .take(MAX_INVERTS)
        .cloned()
        .collect();
    out.inverts = notes.len();
    let (piece, join, reach) = (sl.piece_ft * u, sl.join_ft * u, sl.reach_ft * u);
    if notes.is_empty() || !(piece > 0.0 && join > 0.0 && reach > 0.0) {
        return out;
    }
    let idx: Vec<usize> = sp
        .mep
        .runs
        .iter()
        .enumerate()
        .take(MAX_SCAN)
        .filter(|(_, run)| {
            is_drainage(&run.system)
                && run.level.eq_ignore_ascii_case(&slab)
                && run.height_source.starts_with(SLAB_DRAIN_PREFIX)
                && run.top_ft.is_none()
                && run.points.len() >= 2
                && run.points.iter().flatten().all(|c| c.is_finite())
        })
        .map(|(i, _)| i)
        .take(MAX_ITEMS)
        .collect();
    for &i in &idx {
        if let Some(run) = sp.mep.runs.get_mut(i) {
            cut_pieces(run, piece);
        }
    }
    split_at_branches(sp, &idx, piece, join);
    // The network: the runs' points (one node within `join`), their pieces the edges.
    let mut nodes: Vec<[f64; 2]> = Vec::new();
    let mut size: Vec<f64> = Vec::new();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = |p: [f64; 2], c: f64| ((p[0] / c).floor() as i64, (p[1] / c).floor() as i64);
    let mut node_of: Vec<Vec<usize>> = Vec::with_capacity(idx.len());
    for &i in &idx {
        let Some(run) = sp.mep.runs.get(i) else { continue };
        let mut mine = Vec::with_capacity(run.points.len());
        for p in &run.points {
            let (cx, cy) = cell(*p, join);
            let found = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy)))
                .filter_map(|k| grid.get(&k))
                .flatten()
                .copied()
                .filter(|&n| nodes.get(n).is_some_and(|q| dist2(*q, *p) <= join))
                .min_by(|a, b| nodes.get(*a).map_or(f64::MAX, |q| dist2(*q, *p)).total_cmp(&nodes.get(*b).map_or(f64::MAX, |q| dist2(*q, *p))));
            let n = match found {
                Some(n) => n,
                None if nodes.len() < MAX_NODES => {
                    nodes.push(*p);
                    size.push(0.0);
                    grid.entry((cx, cy)).or_default().push(nodes.len() - 1);
                    nodes.len() - 1
                }
                None => break,
            };
            if let Some(sz) = size.get_mut(n) {
                *sz = sz.max(run.size_in[0]);
            }
            mine.push(n);
        }
        node_of.push(mine);
    }
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nodes.len()];
    let link = |adj: &mut Vec<Vec<(usize, f64)>>, a: usize, b: usize, w: f64| {
        if a == b || !w.is_finite() || adj.get(a).is_some_and(|l| l.iter().any(|(n, _)| *n == b)) {
            return;
        }
        if let Some(l) = adj.get_mut(a) {
            l.push((b, w));
        }
        if let Some(l) = adj.get_mut(b) {
            l.push((a, w));
        }
    };
    for mine in &node_of {
        for w in mine.windows(2) {
            if let [a, b] = w
                && let (Some(p), Some(q)) = (nodes.get(*a), nodes.get(*b))
            {
                link(&mut adj, *a, *b, dist2(*p, *q));
            }
        }
    }
    // The runs' pieces as drawn (a node may sit up to `join` from a point it stands for), each
    // with its two nodes and its run.
    let mut drawn: Vec<([f64; 2], [f64; 2], usize, usize, usize)> = Vec::new();
    for (k, (i, mine)) in idx.iter().zip(&node_of).enumerate() {
        let Some(run) = sp.mep.runs.get(*i) else { continue };
        if mine.len() != run.points.len() {
            continue;
        }
        for (w, n) in run.points.windows(2).zip(mine.windows(2)) {
            if let ([a, b], [na, nb]) = (w, n) {
                drawn.push((*a, *b, *na, *nb, k));
            }
        }
    }
    let coarse_c = piece + join;
    let mut coarse: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (n, (a, b, ..)) in drawn.iter().enumerate() {
        coarse.entry(cell([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], coarse_c)).or_default().push(n);
    }
    // The drawn piece of another run nearest `p` within `within` (not one already at the node
    // `at`): its node nearer `p`.
    let nearest_piece = |p: [f64; 2], skip: Option<(usize, usize)>, within: f64| -> Option<(f64, usize, [f64; 2])> {
        let (cx, cy) = cell(p, coarse_c);
        let span = (within / coarse_c).ceil().max(1.0) as i64;
        let mut best: Option<(f64, usize, [f64; 2])> = None;
        for key in (-span..=span).flat_map(|dx| (-span..=span).map(move |dy| (cx + dx, cy + dy))) {
            for &n in coarse.get(&key).into_iter().flatten() {
                let Some((a, b, na, nb, k)) = drawn.get(n).copied() else { continue };
                if skip.is_some_and(|(run, at)| run == k || na == at || nb == at) {
                    continue;
                }
                let d = seg_dist(p, a, b);
                if d <= within && best.is_none_or(|x| d < x.0) {
                    best = Some(if dist2(p, a) <= dist2(p, b) { (d, na, a) } else { (d, nb, b) });
                }
            }
        }
        best
    };
    // A run's end by another run (within `join`), where no point of that run took it: joined to
    // the nearer end of the piece it is by (an end already joined to another's end, a junction
    // of three, too).
    for (k, (i, mine)) in idx.iter().zip(&node_of).enumerate() {
        let Some(run) = sp.mep.runs.get(*i) else { continue };
        for (e, p) in [(mine.first(), run.points.first()), (mine.last(), run.points.last())] {
            let (Some(&e), Some(&p)) = (e, p) else { continue };
            if let Some((_, n, q)) = nearest_piece(p, Some((k, e)), join) {
                link(&mut adj, e, n, dist2(p, q));
            }
        }
    }
    // Each note pinned to the nearer end of the nearest piece within reach.
    let mut pinned: BTreeMap<usize, (f64, String)> = BTreeMap::new();
    for v in &notes {
        match nearest_piece(v.at, None, reach) {
            Some((_, n, _)) => {
                out.attached += 1;
                pinned.entry(n).or_insert((v.depth_ft, v.text.clone()));
            }
            None => out.unattached.push(v.text.clone()),
        }
    }
    // Each network from its deepest invert (its outlet) out.
    let mut depth: Vec<Option<f64>> = vec![None; nodes.len()];
    let mut net_of: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut net_notes: Vec<Vec<String>> = Vec::new();
    while let Some((&o, (d_o, _))) =
        pinned.iter().filter(|(n, _)| net_of.get(**n).is_some_and(Option::is_none)).max_by(|a, b| a.1.0.total_cmp(&b.1.0).then(b.0.cmp(a.0)))
    {
        let d_o = *d_o;
        let net = net_notes.len();
        // Path lengths from the outlet; each node's next node toward it.
        let mut dist: HashMap<usize, f64> = HashMap::new();
        let mut parent: HashMap<usize, usize> = HashMap::new();
        let mut order: Vec<usize> = Vec::new();
        let mut heap = BinaryHeap::new();
        dist.insert(o, 0.0);
        heap.push(Reverse((0u64, o)));
        while let Some(Reverse((bits, n))) = heap.pop() {
            let d = f64::from_bits(bits);
            // Settled already (here or in another network), or a longer way to it.
            if net_of.get(n).is_some_and(Option::is_some) || dist.get(&n).is_some_and(|x| *x < d) {
                continue;
            }
            if let Some(slot) = net_of.get_mut(n) {
                *slot = Some(net);
            }
            order.push(n);
            for &(m, w) in adj.get(n).into_iter().flatten() {
                let nd = d + w;
                if net_of.get(m).is_some_and(Option::is_none) && dist.get(&m).is_none_or(|x| nd < *x) {
                    dist.insert(m, nd);
                    parent.insert(m, n);
                    heap.push(Reverse((nd.to_bits(), m)));
                }
            }
        }
        let at = |n: usize| dist.get(&n).copied().unwrap_or(0.0);
        // Each invert's stretch down to the next invert toward the outlet.
        let mut ups: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut texts: Vec<String> = Vec::new();
        for (&a, (_, text)) in pinned.iter().filter(|(n, _)| net_of.get(**n).copied().flatten() == Some(net)) {
            if !texts.contains(text) {
                texts.push(text.clone());
            }
            if a == o {
                continue;
            }
            let mut n = a;
            let mut steps = 0usize;
            while let Some(&p) = parent.get(&n) {
                steps += 1;
                if pinned.contains_key(&p) || steps > MAX_NODES {
                    break;
                }
                ups.entry(p).or_default().push(a);
                n = p;
            }
        }
        // Outlet first, every node after the one it drains to.
        let mut below: HashMap<usize, usize> = HashMap::new();
        for &n in &order {
            if let Some((d, _)) = pinned.get(&n) {
                let d = if n == o { d_o } else { *d };
                if let Some(slot) = depth.get_mut(n) {
                    *slot = Some(d);
                }
                below.insert(n, n);
                // The span from the invert below: falling at the code's least fall at least.
                if n != o
                    && let Some(&p) = parent.get(&n)
                    && let Some(&anc) = below.get(&p)
                {
                    let d_anc = depth.get(anc).copied().flatten().unwrap_or(d_o);
                    let len_ft = (at(n) - at(anc)) / u;
                    let fall = sl.least_fall(size.get(n).copied().unwrap_or(0.0));
                    if len_ft > 0.0 && (d_anc - d) / len_ft + 1e-9 < fall {
                        out.flatter_than_code += 1;
                    }
                }
                continue;
            }
            let Some(&p) = parent.get(&n) else { continue };
            let anc = below.get(&p).copied().unwrap_or(o);
            below.insert(n, anc);
            let d_anc = depth.get(anc).copied().flatten().unwrap_or(d_o);
            let d = match ups.get(&n) {
                // On the way to inverts upstream: evenly from the one below to each, the deepest.
                Some(list) => list
                    .iter()
                    .filter_map(|&a| {
                        let d_a = pinned.get(&a)?.0;
                        let span = at(a) - at(anc);
                        Some(if span > 0.0 { d_anc + (d_a - d_anc) * (at(n) - at(anc)) / span } else { d_a })
                    })
                    .fold(f64::NEG_INFINITY, f64::max),
                // Past every invert: rising from the node it drains to at the least fall.
                None => {
                    let d_p = depth.get(p).copied().flatten().unwrap_or(d_anc);
                    let len_ft = (at(n) - at(p)) / u;
                    d_p - sl.least_fall(size.get(n).copied().unwrap_or(0.0)) * len_ft
                }
            };
            if let Some(slot) = depth.get_mut(n) {
                *slot = d.is_finite().then_some(d.max(sl.min_depth_ft));
            }
        }
        net_notes.push(texts);
    }
    out.networks = net_notes.len();
    // Each piece at the depth of its middle.
    let round = |v: f64| (v * 9600.0).round() / 9600.0;
    for (k, &i) in idx.iter().enumerate() {
        let (Some(mine), Some(run)) = (node_of.get(k), sp.mep.runs.get_mut(i)) else { continue };
        if mine.len() != run.points.len() || run.bottoms_ft.len() + 1 != mine.len() {
            continue;
        }
        let mut net = None;
        let mut changed = false;
        for (j, w) in mine.windows(2).enumerate() {
            let [a, b] = w else { continue };
            let (Some(da), Some(db)) = (depth.get(*a).copied().flatten(), depth.get(*b).copied().flatten()) else { continue };
            if let Some(slot) = run.bottoms_ft.get_mut(j) {
                *slot = round(-(da + db) / 2.0);
                changed = true;
            }
            net = net.or(net_of.get(*a).copied().flatten());
            out.range_ft = Some(out.range_ft.map_or((da.min(db), da.max(db)), |(lo, hi)| (lo.min(da).min(db), hi.max(da).max(db))));
        }
        if changed {
            let said: Vec<String> = net.and_then(|n| net_notes.get(n)).map(|t| t.iter().take(4).cloned().collect()).unwrap_or_default();
            run.height_source = format!("{SLAB_DRAIN_PREFIX}{SLOPED_MARK} ({}); {}", said.join(", "), sl.fall_source);
            run.reviewed = false;
            out.runs += 1;
        }
    }
    out
}

/// The depth (feet below the floor) of the slab level's sloped drain at `at` (within `reach`
/// drawing units), the nearest piece's.
pub(crate) fn sloped_depth_at(sp: &BuildingSpec, slab: &str, at: [f64; 2], reach: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for run in sp.mep.runs.iter().take(MAX_SCAN) {
        if !run.level.eq_ignore_ascii_case(slab) || !run.height_source.starts_with(SLAB_DRAIN_PREFIX) || !run.height_source.contains(SLOPED_MARK) {
            continue;
        }
        for (w, b) in run.points.windows(2).zip(run.bottoms_ft.iter()) {
            let [p, q] = w else { continue };
            let d = seg_dist(at, *p, *q);
            if d <= reach && b.is_finite() && best.is_none_or(|x| d < x.0) {
                best = Some((d, -b));
            }
        }
    }
    best.map(|(_, depth)| depth)
}

/// The drainage stacks of the slab level carried below its floor into the building drain, as
/// `P-UG-<service>` risers from the drain's invert up to the floor; vents only when a legend
/// says vent piping runs below the slab.
pub(crate) fn stack_bases(sp: &BuildingSpec, vent_below: bool) -> Vec<MepRun> {
    let r = rules();
    let Some(slab) = slab_level(sp) else { return Vec::new() };
    let mut out: Vec<MepRun> = Vec::new();
    for run in sp.mep.runs.iter().take(MAX_SCAN) {
        if out.len() >= MAX_ITEMS {
            break;
        }
        let sys = run.system.to_ascii_uppercase();
        let drainage = cadaddy_mepfix::wordrules::words("pipes.drain_systems").contains(&sys.as_str()) || (vent_below && sys == "V");
        // A fixture's vertical leg (its vent up from the floor) is not a stack.
        if !drainage || !run.level.eq_ignore_ascii_case(&slab) || ug_system(&run.system) || run.height_source.starts_with(super::plumbing::LEG_SOURCE)
        {
            continue;
        }
        let (Some(at), Some(_)) = (run.points.first(), run.top_ft) else { continue };
        let bottom = run.bottoms_ft.first().copied().unwrap_or(0.0);
        if run.points.len() != 1 || !bottom.is_finite() || bottom.abs() > 0.25 {
            continue;
        }
        // One base per spot.
        if out.iter().any(|o| o.points.first().is_some_and(|p| (p[0] - at[0]).hypot(p[1] - at[1]) < 0.5 * upf(sp))) {
            continue;
        }
        // Down to the sloped building drain at its spot, else to the rule's invert.
        let sloped = sloped_depth_at(sp, &slab, *at, r.slope.reach_ft * upf(sp));
        let mut b = super::printcond::run(
            &format!("{P_UG}-{sys}"),
            &slab,
            &run.source_sheet,
            vec![*at],
            run.size_in[0],
            -sloped.unwrap_or(r.depths.drain_invert_ft),
        );
        b.top_ft = Some(0.0);
        b.size_source = if run.size_source.is_empty() { "the stack's".into() } else { format!("the stack's ({})", run.size_source) };
        b.height_source = match sloped {
            Some(d) => format!("stack base to the building drain, {d:.2} ft below the floor there ({SLOPED_MARK})"),
            None => format!("rule: stack base to the building drain ({}); the plans give no invert", r.depths.drain_invert_ft),
        };
        // No plan draws the base: it is laid by rule under its stack, so it is never drawn work.
        // Under a stack the build inferred it is inferred too; under a drawn stack it is derived.
        b.made = if run.made == cadaddy_walk3d::Made::Inferred { cadaddy_walk3d::Made::Inferred } else { cadaddy_walk3d::Made::Derived };
        b.basis =
            format!("{}, under the {sys} stack from {}", b.height_source, if run.source_sheet.is_empty() { "the build" } else { &run.source_sheet });
        out.push(b);
    }
    out
}

// ---------------- weigh ----------------

/// What the framing above the slab level is (from the joist and truss documents).
#[derive(Clone, Debug, Default)]
pub(crate) struct FramingAbove {
    /// `joist` or `truss`.
    pub kind: String,
    pub item: String,
    pub members: usize,
    pub source: String,
}

/// One feed weighed under the slab against overhead.
#[derive(Clone, Debug)]
pub(crate) struct Proposal {
    /// `feeder 7 SB1→P2`, `feed 84 SB1→LIFT (circuit 4)`.
    pub subject: String,
    pub from: String,
    pub to: String,
    /// Feeders of a typical panel weighed together.
    pub copies: usize,
    pub conduits: u32,
    pub size_in: f64,
    pub under_ft: f64,
    pub over_ft: f64,
    /// `under_slab` or `overhead`.
    pub decision: &'static str,
    pub reasons: Vec<String>,
    pub alternative: String,
    /// Its route in the model already runs under the slab (the gear's entries took it there).
    pub routed_under: bool,
    /// Its route in the model already runs overhead.
    pub routed_over: bool,
    /// Points of a route this proposal adds (none routed it yet): from, to (plan).
    pub ends: Option<([f64; 2], [f64; 2])>,
    pub stub_tops: (f64, f64),
    /// Its route under the slab (plan): from its gear to its (first) load in two legs.
    pub path: Vec<[f64; 2]>,
}

impl Proposal {
    pub(crate) fn json(&self) -> Value {
        json!({
            "subject": self.subject, "from": self.from, "to": self.to, "copies": self.copies, "conduits": self.conduits, "size_in": self.size_in,
            "under_slab_ft": (self.under_ft * 10.0).round() / 10.0, "overhead_ft": (self.over_ft * 10.0).round() / 10.0,
            "decision": self.decision, "reasons": self.reasons, "alternative": self.alternative,
            "routed_under": self.routed_under, "routed_over": self.routed_over, "adds_route": self.ends.is_some(),
        })
    }
}

/// A feed read from a panel schedule's row (`feeder 74: 1 set(s) of 4 4 cu, ground 8, in 1.25"
/// conduit`): sets, conduit size.
fn row_feed(wire: &str) -> Option<(u32, f64, String)> {
    let low = wire.to_ascii_lowercase();
    let rest = low.strip_prefix("feeder ")?;
    let tag = rest.split(':').next().unwrap_or_default().trim().to_string();
    let sets =
        low.split_whitespace().find_map(|w| w.strip_suffix("set(s)").or(Some(w)).and_then(|v| v.parse::<u32>().ok())).unwrap_or(1).clamp(1, 20);
    let size = low
        .split(" in ")
        .nth(1)
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.trim_end_matches('"').parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0 && *v <= 12.0)?;
    Some((sets, size, tag))
}

/// Weigh each feed whose two ends are on the slab level: the feeders (a typical panel's copies
/// on the slab together), and the rows of slab-level gear feeding a load that isn't gear (an
/// elevator: its hoistway on the slab).
pub(crate) fn weigh(sp: &BuildingSpec, framing: Option<&FramingAbove>, below_method: Option<&str>) -> Vec<Proposal> {
    let r = rules();
    let pr = &r.proposal;
    let u = upf(sp);
    let mut out = Vec::new();
    let Some(slab) = slab_level(sp) else { return out };
    let ceiling = sp.level(&slab).map(|l| l.ceiling_ft).filter(|c| c.is_finite() && *c > 0.0).unwrap_or(9.0);
    let under_depth = r.depths.conduit_under_slab_ft;
    let on_slab = |e: &&MepEquipment| e.level.eq_ignore_ascii_case(&slab);
    let gear = |tag: &str| sp.mep.equipment.iter().filter(on_slab).find(|e| e.tag.eq_ignore_ascii_case(tag));
    let family = |tag: &str| -> Vec<&MepEquipment> {
        let fam = format!("{}-", tag.to_ascii_uppercase());
        sp.mep.equipment.iter().filter(on_slab).filter(|e| e.tag.eq_ignore_ascii_case(tag) || e.tag.to_ascii_uppercase().starts_with(&fam)).collect()
    };
    let routes = |head: &str| -> (bool, bool) {
        let mine: Vec<&MepRun> = sp.mep.runs.iter().take(200_000).filter(|x| is_feeder_run(x) && x.source_sheet.starts_with(head)).collect();
        let under = mine.iter().any(|x| x.level.eq_ignore_ascii_case(&slab) && x.points.len() >= 2 && x.bottoms_ft.iter().any(|b| *b < 0.0));
        let over = mine.iter().any(|x| x.level.eq_ignore_ascii_case(&slab) && x.points.len() >= 2 && x.bottoms_ft.iter().all(|b| *b >= 0.0));
        (under, over)
    };
    let manhattan = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).abs() + (a[1] - b[1]).abs()) / u;
    // Each level's plan has its own place in the drawing: a point of another level's onto the
    // slab level's plan (the riser under it).
    let corner = |level: &str| sp.level(level).and_then(|l| l.region).map_or([0.0, 0.0], |r| [r[0], r[1]]);
    let onto_slab = |e: &MepEquipment| {
        let (c, h, m) = (centre(e), corner(&e.level), corner(&slab));
        [c[0] - h[0] + m[0], c[1] - h[1] + m[1]]
    };
    // Gear whose feeders leave through its bottom (their entries, from its submittal).
    let bottom_fed = |tag: &str| {
        sp.mep.feeders.iter().take(MAX_ITEMS).any(|f| {
            let side = if f.from_entry.trim().is_empty() { &f.entry } else { &f.from_entry };
            f.from.eq_ignore_ascii_case(tag) && side.trim().eq_ignore_ascii_case("bottom")
        }) || sp.mep.runs.iter().take(200_000).any(|x| {
            x.system == E_UG
                && x.source_sheet.starts_with("feeder ")
                && x.source_sheet.split_whitespace().nth(2).is_some_and(|ends| ends.split('→').next().is_some_and(|a| a.eq_ignore_ascii_case(tag)))
        })
    };
    let mut weigh_one = |subject: String,
                         from: &MepEquipment,
                         to_tag: String,
                         targets: Vec<[f64; 2]>,
                         conduits: u32,
                         size: f64,
                         head: &str,
                         stub_to: f64| {
        if targets.is_empty() {
            return;
        }
        let a = centre(from);
        let flat: f64 = targets.iter().map(|t| manhattan(a, *t)).filter(|v| v.is_finite()).sum();
        let n = targets.len() as f64;
        let under_ft = flat + n * 2.0 * (under_depth + 1.0);
        let over_ft = flat + n * 2.0 * ceiling;
        let (routed_under, routed_over) = routes(head);
        let mut reasons: Vec<String> = Vec::new();
        let mut score = 0i32;
        if routed_under {
            score += 2;
            reasons.push(format!(
                "{} leaves {} through its bottom (the gear's entries, its submittal): its route already runs under the slab",
                subject, from.tag
            ));
        } else if bottom_fed(&from.tag) {
            score += 2;
            reasons.push(format!(
                "{} is bottom-fed: its feeders leave through its bottom (their entries, its submittal), so a feed out of it leaves the same way",
                from.tag
            ));
        }
        if conduits >= pr.parallel_min.max(2) {
            score += 1;
            reasons.push(format!(
                "{conduits} parallel raceways of {}\": a bank overhead needs a rack and crosses every joist bay (rule: {} or more)",
                super::ugsheets::trade_size(size),
                pr.parallel_min
            ));
        }
        if size >= pr.big_conduit_in {
            if let Some(f) = framing {
                score += 1;
                reasons.push(format!(
                    "the floor above the slab level is framed with {} ({} members, {}): a {}\" raceway bores a hole of {}\" or passes truss webs at every bay",
                    if f.item.is_empty() { f.kind.clone() } else { f.item.clone() },
                    f.members,
                    f.source,
                    super::ugsheets::trade_size(size),
                    super::ugsheets::trade_size(size + 0.375)
                ));
            } else {
                reasons.push(format!(
                    "{}\" raceway (rule: {}\" and up weigh the framing above; the joist and truss documents give none here)",
                    super::ugsheets::trade_size(size),
                    pr.big_conduit_in
                ));
            }
        }
        if under_ft < over_ft * pr.under_cheaper {
            score += 1;
            reasons
                .push(format!("{under_ft:.0} ft under the slab against {over_ft:.0} ft overhead (down from and back up to the ceiling at each end)"));
        }
        match below_method {
            Some(m) => reasons.push(format!("the specification allows it below the slab: {m}")),
            None => {
                score -= 1;
                reasons.push("the specification's wiring-methods table lists no method below the slab: the engineer confirms PVC there".into());
            }
        }
        reasons.extend(pr.code.iter().cloned());
        let decision = if score >= 2 { "under_slab" } else { "overhead" };
        let alternative = if decision == "under_slab" {
            format!("overhead: {over_ft:.0} ft of EMT in the ceiling space of {slab}, through the framing")
        } else {
            format!("under the slab: {under_ft:.0} ft of Sch 40 PVC, stubbed up at each end")
        };
        let adds = !routed_under && !routed_over && decision == "under_slab";
        let path = targets.first().map_or_else(Vec::new, |t| {
            let mut v = vec![a, [t[0], a[1]], *t];
            v.dedup_by(|x, y| (x[0] - y[0]).abs() < 1e-6 && (x[1] - y[1]).abs() < 1e-6);
            v
        });
        out.push(Proposal {
            subject,
            from: from.tag.clone(),
            to: to_tag,
            copies: targets.len(),
            conduits,
            size_in: size,
            under_ft,
            over_ft,
            decision,
            reasons,
            alternative,
            routed_under,
            routed_over,
            ends: if adds { targets.first().map(|t| (a, *t)) } else { None },
            stub_tops: (r.stubup.conduit_top_ft.max(from.bottom_ft), stub_to),
            path,
        });
    };
    // The feeders, a typical panel's copies on the slab weighed together.
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for f in sp.mep.feeders.iter().take(MAX_ITEMS) {
        let key = (f.tag.to_ascii_uppercase(), f.from.to_ascii_uppercase(), f.to.to_ascii_uppercase());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let Some(a) = gear(&f.from) else { continue };
        // A service from site gear is in the ground already (its route is the feeder's).
        if super::utilityxfmr::is_site(a) {
            continue;
        }
        let copies =
            sp.mep.feeders.iter().filter(|g| g.tag == f.tag && g.from.eq_ignore_ascii_case(&f.from) && g.to.eq_ignore_ascii_case(&f.to)).count();
        let fam = family(&f.to);
        // Gear on another level: the slab leg to the riser under it.
        let up_there: Vec<&MepEquipment> =
            if fam.is_empty() { sp.mep.equipment.iter().filter(|e| e.tag.eq_ignore_ascii_case(&f.to)).take(1).collect() } else { Vec::new() };
        let targets: Vec<[f64; 2]> = if fam.is_empty() {
            up_there.iter().map(|e| onto_slab(e)).collect()
        } else {
            fam.iter().take(copies.max(1)).map(|e| centre(e)).collect()
        };
        let to_bottom = fam.first().map_or(0.5, |e| e.bottom_ft.max(0.5));
        let conduits = f.conduits.max(f.sets).max(1);
        let head = format!("feeder {} {}→", f.tag, f.from);
        let subject = match up_there.first() {
            Some(e) => format!("feeder {} {}→{} (to its riser; {} is on {})", f.tag, f.from, f.to, e.tag, e.level),
            None if targets.len() > 1 => format!("feeders {} {}→{} ({} on {slab})", f.tag, f.from, f.to, targets.len()),
            None => format!("feeder {} {}→{}", f.tag, f.from, f.to),
        };
        weigh_one(subject, a, f.to.clone(), targets, conduits, f.conduit_in, &head, to_bottom);
    }
    // The rows of slab-level gear feeding a load that isn't gear: its place by its name (a
    // hoistway for an elevator, a room so named).
    for p in sp.mep.panel_schedules.iter().take(MAX_ITEMS) {
        let Some(a) = gear(&p.panel) else { continue };
        for c in p.circuits.iter().take(400) {
            let Some((sets, size, tag)) = row_feed(&c.wire) else { continue };
            let amps = c.breaker.trim().trim_end_matches(['A', 'a']).parse::<f64>().unwrap_or(0.0);
            let desc = c.description.to_ascii_uppercase();
            if amps < pr.branch_min_amps || sp.mep.feeders.iter().any(|f| f.tag == tag && f.from.eq_ignore_ascii_case(&p.panel)) {
                continue;
            }
            // Gear the row names is a feeder's (weighed above, or not on the slab).
            if sp.mep.equipment.iter().any(|e| has_word(&desc, &e.tag)) {
                continue;
            }
            let hoist = sp
                .circulation
                .iter()
                .filter(|x| x.level.eq_ignore_ascii_case(&slab) && matches!(x.kind, cadaddy_walk3d::CirculationKind::Hoistway))
                .find(|_| has_any(&desc, &pr.hoistway_words))
                .map(|x| x.at);
            let Some(at) = hoist.filter(|p| p.iter().all(|v| v.is_finite())) else { continue };
            let subject = format!("feed {tag} {}→{} (circuit {})", p.panel, c.description.trim(), c.number);
            weigh_one(
                subject,
                a,
                c.description.trim().to_string(),
                vec![at],
                sets,
                size,
                &format!("feeder {tag} {}→", p.panel),
                r.stubup.conduit_top_ft,
            );
        }
    }
    out
}

/// The runs a proposal adds where nothing routed it yet: under the slab from its gear to its
/// load in two legs, stubbed up at both ends, dashed on the sheet (`proposed`).
pub(crate) fn proposal_runs(sp: &BuildingSpec, p: &Proposal) -> Vec<MepRun> {
    let r = rules();
    let Some(slab) = slab_level(sp) else { return Vec::new() };
    let Some((a, b)) = p.ends else { return Vec::new() };
    let src = format!("{PROPOSAL_PREFIX}{}", p.subject);
    let bottom = -(r.depths.conduit_under_slab_ft + p.size_in / 12.0);
    let mut out = Vec::new();
    for _ in 0..p.conduits.clamp(1, 20) {
        let mut pts = vec![a, [b[0], a[1]], b];
        pts.dedup_by(|x, y| (x[0] - y[0]).abs() < 1e-6 && (x[1] - y[1]).abs() < 1e-6);
        let mut run = ug_run(&slab, &src, pts, p.size_in, bottom, "proposed", "the schedule's row");
        run.height_source = "proposed".into();
        out.push(run);
        for (at, top) in [(a, p.stub_tops.0), (b, p.stub_tops.1)] {
            let mut up = ug_riser(&slab, &src, at, p.size_in, bottom, top, "proposed", "the schedule's row");
            up.height_source = "proposed".into();
            out.push(up);
        }
    }
    out
}

/// The spec's below-slab wiring method, as the job read its wiring-methods table: the first
/// application naming work below the slab or in the ground, with its methods and section.
pub(crate) fn below_method(d: &cadaddy_doc::Drawing) -> Option<String> {
    below_app(d).map(|a| {
        format!(
            "{} ({}{}): {}",
            a.application.trim(),
            a.section.trim(),
            if a.item.trim().is_empty() { String::new() } else { format!(" {}", a.item.trim()) },
            a.methods.join(", ")
        )
    })
}

/// The application of the spec's wiring-methods table that names work below the slab or in the
/// ground (its first), as the job read it.
pub(crate) fn below_app(d: &cadaddy_doc::Drawing) -> Option<super::conduitroute::MethodApp> {
    let m = super::conduitroute::Methods::stored(d);
    let words = cadaddy_mepfix::wordrules::words("conduit.below_slab_words");
    m.applications.into_iter().find(|a| words.iter().any(|w| a.application.to_ascii_uppercase().contains(w)))
}

/// The framing over the slab level (the joists or trusses of the floor above it), when the
/// trades' layout has made it.
pub(crate) fn framing_above(d: &cadaddy_doc::Drawing, sp: &BuildingSpec) -> Option<FramingAbove> {
    let slab = slab_level(sp)?;
    let lv = sp.level(&slab)?;
    let floor = lv.elevation_ft * upf(sp);
    let members = super::tradeatoms::framing_members(d, sp);
    let over: Vec<_> = members.iter().filter(|m| m.z0 > floor && matches!(m.kind, "joist" | "truss")).collect();
    let low = over.iter().map(|m| m.z0).fold(f64::INFINITY, f64::min);
    let first: Vec<_> = over.iter().filter(|m| m.z0 <= low + 2.0 * upf(sp)).collect();
    let m = first.first()?;
    Some(FramingAbove { kind: m.kind.to_string(), item: m.item.clone(), members: first.len(), source: m.source.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    fn t(x: f64, y: f64, v: &str, h: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    #[test]
    fn a_count_printed_tight_against_its_size_is_both() {
        // `(2)4"` (no space) is two 4" conduits, as `(2) 4"` is.
        let p = parse("PRIMARY FEEDER. PROVIDE (2)4\" CONDUITS WITH PULL-STRINGS.");
        assert_eq!((p.count, p.size_in), (Some(2), Some(4.0)));
        let p = parse("PROVIDE (3)2\" PVC CONDUITS TO THE PAD");
        assert_eq!((p.count, p.size_in), (Some(3), Some(2.0)));
    }

    #[test]
    fn the_rules_load_with_their_sources() {
        let r = rules();
        assert!(!r.kinds.is_empty() && !r.site_words.is_empty() && !r.legend.below_words.is_empty());
        for s in [
            &r.site_source,
            &r.legend.source,
            &r.depths.conduit_source,
            &r.depths.service_source,
            &r.depths.drain_source,
            &r.depths.slab_drain_source,
            &r.site.source,
            &r.stubup.source,
            &r.proposal.source,
            &r.sleeve.source,
            &r.bearing_plane.source,
            &r.slope.source,
            &r.slope.fall_source,
            &r.slope.min_depth_source,
            &r.slope.join_source,
        ] {
            assert!(!s.trim().is_empty());
        }
        assert!(r.depths.service_cover_in > 0.0 && r.site.stub_ft > 0.0 && r.bearing_plane.angle_deg > 0.0);
        // IPC 704.1's least falls: 1/4 in per foot to 2-1/2 in, 1/8 to 6 in, 1/16 above.
        let sl = &r.slope;
        assert!((sl.least_fall(2.0) - 0.25 / 12.0).abs() < 1e-12 && (sl.least_fall(4.0) - 0.125 / 12.0).abs() < 1e-12);
        assert!((sl.least_fall(8.0) - 0.0625 / 12.0).abs() < 1e-12 && sl.piece_ft > 0.0 && sl.reach_ft > 0.0 && sl.join_ft > 0.0);
    }

    #[test]
    fn a_callouts_words_give_count_size_material_cover_and_elbows() {
        let p = parse("THREE (3) 4\" SCH. 80 PVC CONDUITS WITH RGS ELBOWS AND RISERS, MIN. 36\" BELOW GRADE TO THE UTILITY'S VAULT.");
        assert_eq!((p.count, p.size_in, p.material.as_str(), p.cover_in, p.steel_ells), (Some(3), Some(4.0), "PVC Sch 80", Some(36.0), true));
        // A count in words alone, the depth worded the other way, another material.
        let p = parse("Provide two 2-1/2\" RGS conduit a minimum of 30\" below finished grade");
        assert_eq!((p.count, p.size_in, p.material.as_str(), p.cover_in), (Some(2), Some(2.5), "RGS", Some(30.0)));
        // A room it goes to; nothing where nothing is said.
        let p = parse("PROVIDE (2) 3\" CONDUITS FROM THE STREET TO THE TELECOM ROOM.");
        assert_eq!((p.count, p.size_in, p.room.as_deref()), (Some(2), Some(3.0), Some("TELECOM")));
        assert_eq!(parse("ROUTE CONDUIT AS REQUIRED"), Parsed::default());
        // Hostile: long and odd text.
        let long = "1\" ".repeat(5000);
        let _ = parse(&long);
        let _ = parse("(99999999999) 0\" -5\" NaN\" BELOW");
    }

    #[test]
    fn callouts_come_from_notes_keynotes_and_legend_line_types_by_trade() {
        let texts = vec![
            // A site plan's callout, line by line (no buried word in its first line).
            t(100.0, 500.0, "FOUR (4) 3\" SCH. 40 PVC CONDUIT", 6.0),
            t(100.0, 492.0, "WITH STEEL ELLS, MIN. 42\" BELOW GRADE", 6.0),
            t(100.0, 484.0, "FOR PRIMARY CONDUCTORS.", 6.0),
            // A keynote list: one buried, one going out to the site, one neither.
            t(600.0, 600.0, "ELECTRICAL KEYNOTES:", 8.0),
            t(600.0, 590.0, "1.", 6.0),
            t(612.0, 590.0, "PROVIDE POWER FOR ELECTRIC VEHICLE CHARGERS IN THE LOT.", 6.0),
            t(600.0, 580.0, "2.", 6.0),
            t(612.0, 580.0, "PROVIDE UNDER SLAB CONDUIT FOR FLOOR BOX.", 6.0),
            t(600.0, 570.0, "3.", 6.0),
            t(612.0, 570.0, "MOUNT AT 48 INCHES.", 6.0),
            // A legend's line type: the abbreviation beside its description.
            t(900.0, 300.0, "SANITARY PIPING (BELOW FLOOR)", 5.0),
            t(880.0, 300.0, "SANBF", 4.0),
            // A legend row that isn't buried, and a long note naming a slab that isn't a line type.
            t(900.0, 280.0, "COLD WATER PIPING", 5.0),
            t(880.0, 280.0, "CW", 4.0),
            // A row whose own abbreviation is farther than another column's.
            t(900.0, 200.0, "COLD WATER PIPING (BELOW SLAB)", 5.0),
            t(885.0, 200.0, "HW", 4.0),
            t(864.0, 198.0, "CWUS", 4.0),
        ];
        let c = callouts("E-101", &texts);
        let prim = c.iter().find(|c| c.what == "service_primary").expect("primary");
        assert_eq!(
            (prim.trade.as_str(), prim.count, prim.size_in, prim.cover_in, prim.steel_ells, prim.from),
            ("E", 4, Some(3.0), Some(42.0), true, "note")
        );
        let ev = c.iter().find(|c| c.what == "ev_charger").expect("ev");
        assert_eq!((ev.from, ev.mark.as_deref(), ev.said_buried), ("keynote", Some("1"), false));
        assert!(c.iter().any(|c| c.what == "floor_box" && c.said_buried));
        assert!(!c.iter().any(|c| c.text.contains("48 INCHES")));
        let lg = c.iter().find(|c| c.from == "legend").expect("legend");
        assert_eq!((lg.trade.as_str(), lg.what.as_str(), lg.mark.as_deref()), ("P", "sanitary", Some("SANBF")));
        assert!(!c.iter().any(|c| c.text == "COLD WATER PIPING"));
        let cw = c.iter().find(|c| c.text.contains("COLD WATER PIPING (BELOW")).expect("cw");
        assert_eq!((cw.mark.as_deref(), cw.what.as_str()), (Some("CWUS"), "water"));
        assert_eq!(lg.cite(), "E-101 legend SANBF");
    }

    /// Q6348: a note routing the slab level's branch homeruns below the slab is work the routing
    /// carries (none of its own here); one keeping them overhead is no buried work.
    #[test]
    fn a_note_routing_the_homeruns_below_the_slab_is_the_routings() {
        let texts = vec![
            t(100.0, 500.0, "ALL BRANCH CIRCUIT HOMERUNS ON THE GROUND FLOOR SHALL BE ROUTED BELOW SLAB IN SCH. 40 PVC.", 6.0),
            t(100.0, 400.0, "ROUTE ALL HOMERUNS IN THE CEILING SPACE ABOVE.", 6.0),
        ];
        let c = callouts("E-101", &texts);
        let home = c.iter().find(|c| c.what == "branch_below").expect("the homeruns' note");
        assert!(home.said_buried && home.trade == "E", "{home:?}");
        assert!(!c.iter().any(|c| c.text.contains("CEILING SPACE")), "{c:?}");
        let (runs, fates) = place(&spec(), &[], &c, &|_| false);
        assert!(runs.is_empty());
        let f = fates.iter().find(|f| c.get(f.callout).is_some_and(|x| x.what == "branch_below")).expect("its fate");
        assert_eq!(f.status, "placed_elsewhere", "{f:?}");
        assert!(f.how.contains("routing"), "{f:?}");
    }

    fn spec() -> BuildingSpec {
        BuildingSpec::from_json(
            &json!({
                "units_per_foot": 12.0,
                "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9}, {"name": "Level 2", "elevation_ft": 10, "height_ft": 10}],
                "shells": {"Level 1": [[0, 0, 1200, 0], [1200, 0, 1200, 600], [1200, 600, 0, 600], [0, 600, 0, 0]]},
                "mep": {
                    "equipment": [
                        {"tag": "SB1", "kind": "switchboard", "level": "Level 1", "min": [1100, 300], "max": [1130, 340], "bottom_ft": 0, "height_ft": 7},
                        {"tag": "P2", "kind": "panel", "level": "Level 1", "min": [200, 500], "max": [220, 504], "bottom_ft": 4, "height_ft": 4},
                        {"tag": "Q", "kind": "panel", "level": "Level 1", "min": [100, 100], "max": [120, 104], "bottom_ft": 4, "height_ft": 4},
                        {"tag": "Q-3", "kind": "panel", "level": "Level 2", "min": [100, 100], "max": [120, 104], "bottom_ft": 4, "height_ft": 4}
                    ],
                    "feeders": [
                        {"tag": "F1", "from": "SB1", "to": "P2", "conduit_in": 3, "conduits": 2, "sets": 2, "size": "350", "material": "cu"},
                        {"tag": "F2", "from": "SB1", "to": "Q", "conduit_in": 1, "conduits": 1, "sets": 1, "size": "6", "material": "cu"}
                    ],
                    "panel_schedules": [
                        {"panel": "SB1", "circuits": [{"number": "4", "description": "LIFT", "breaker": "80", "poles": 3, "wire": "feeder 84: 1 set(s) of 4 3 cu, ground 8, in 1.5\" conduit"}]},
                        {"panel": "P2", "circuits": [{"number": "7", "description": "ELECTRIC VEHICLE CHARGER", "breaker": "50", "poles": 2, "wire": "2#6, 1#10 G"}, {"number": "9", "description": "LIFT PIT SUMP PUMP", "breaker": "20", "poles": 1, "wire": "2#12"}]}
                    ],
                    "runs": [
                        {"system": "SAN", "level": "Level 1", "points": [[600, 300]], "size_in": [4, 0], "bottoms_ft": [0], "top_ft": 10, "source_sheet": "P-201"},
                        {"system": "E-BRANCH", "level": "Level 2", "points": [[0, 0], [100, 0]], "size_in": [0.75, 0], "bottoms_ft": [-2]}
                    ]
                },
                "circulation": [{"kind": "hoistway", "level": "Level 1", "name": "ELEV", "at": [300, 100], "rects": [[[290, 90], [310, 110]]]}]
            })
            .to_string(),
        )
        .expect("spec")
    }

    /// The utility's transformer the gear step placed east of the slab, its service feeder to SB1.
    fn with_site_transformer() -> BuildingSpec {
        let mut sp = spec();
        let mut x = MepEquipment {
            tag: "UTILITY-XFMR".into(),
            kind: "transformer".into(),
            level: "Level 1".into(),
            min: [1320.0, 290.0],
            max: [1390.0, 350.0],
            height_ft: 5.0,
            ..MepEquipment::default()
        };
        x.properties.insert("FEEDS".into(), "SB1".into());
        x.sources.insert(super::super::utilityxfmr::SITE_SOURCE.into(), "outside the building".into());
        sp.mep.equipment.push(x);
        sp.mep.feeders.push(cadaddy_walk3d::Feeder {
            tag: "SV1".into(),
            from: "UTILITY-XFMR".into(),
            to: "SB1".into(),
            conduits: 4,
            sets: 4,
            conduit_in: 4.0,
            size: "500 kcmil".into(),
            entry: "bottom".into(),
            from_entry: "bottom".into(),
            source: "FEEDER SCHEDULE E-001".into(),
            ..cadaddy_walk3d::Feeder::default()
        });
        sp
    }

    #[test]
    fn the_service_from_the_utilitys_transformer_is_its_feeder_and_the_primary_lands_on_it() {
        let sp = with_site_transformer();
        assert_eq!(service_gear(&sp, "Level 1").map(|g| g.tag.as_str()), Some("SB1"));
        let mk = |what: &str, count: u32, size: Option<f64>| Callout {
            trade: "E".into(),
            sheet: "E-100".into(),
            from: "note",
            what: what.into(),
            text: format!("{what} conduits"),
            count,
            size_in: size,
            ..Callout::default()
        };
        let (runs, fates) = place(&sp, &[], &[mk("service_primary", 2, Some(5.0)), mk("service_secondary", 1, None)], &|_| false);
        // The secondary is the service feeder (built by the feeder routes), not one smallest conduit.
        let sec = fates.get(1).expect("fate");
        assert_eq!(sec.status, "placed_elsewhere", "{}", sec.how);
        assert!(sec.how.contains("SV1") && sec.how.contains("4 x 4"), "{}", sec.how);
        assert!(!runs.iter().any(|r| r.height_source.contains("service_secondary")));
        // The primary comes up in the transformer, from the utility's side beyond it.
        let prim: Vec<&MepRun> = runs.iter().filter(|r| r.height_source.contains("service_primary")).collect();
        assert_eq!(prim.len(), 4, "two conduits and their stub-ups");
        assert!(prim.iter().filter(|r| r.top_ft.is_some()).all(|r| r.points.first() == Some(&[1355.0, 320.0])), "{prim:?}");
        // The proposals leave the service alone (it is in the ground already).
        assert!(!weigh(&sp, None, None).iter().any(|p| p.subject.contains("SV1")));
    }

    /// Q6348: a service the one-line runs through a CT cabinet and a meter on its way to the service
    /// gear is still that service: a secondary's note (its depth) is no second, smallest conduit.
    #[test]
    fn a_secondary_through_a_ct_cabinet_and_meter_is_the_service_feeder_not_a_new_conduit() {
        let mut sp = with_site_transformer();
        sp.mep.feeders.retain(|f| f.tag != "SV1");
        for (from, to) in [("UTILITY-XFMR", "CT-1"), ("CT-1", "M-1"), ("M-1", "SB1")] {
            sp.mep.feeders.push(cadaddy_walk3d::Feeder {
                tag: "SV2".into(),
                from: from.into(),
                to: to.into(),
                conduits: 3,
                sets: 3,
                conduit_in: 4.0,
                source: "ONE-LINE E-002".into(),
                ..cadaddy_walk3d::Feeder::default()
            });
        }
        let c = Callout {
            trade: "E".into(),
            sheet: "E-100".into(),
            from: "note",
            what: "service_secondary".into(),
            text: "SECONDARY CONDUITS SHALL BE BURIED 24\" MINIMUM".into(),
            count: 1,
            ..Callout::default()
        };
        let (runs, fates) = place(&sp, &[], &[c], &|_| false);
        assert!(runs.is_empty(), "{runs:?}");
        let f = fates.first().expect("fate");
        assert_eq!(f.status, "placed_elsewhere", "{}", f.how);
        assert!(f.how.contains("UTILITY-XFMR→CT-1→M-1→SB1"), "{}", f.how);
        // A chain that never reaches the gear (or loops) is no service.
        sp.mep.feeders.retain(|f| f.to != "SB1");
        sp.mep.feeders.push(cadaddy_walk3d::Feeder { tag: "X".into(), from: "M-1".into(), to: "CT-1".into(), ..Default::default() });
        assert!(service_chain(&sp, "UTILITY-XFMR", "SB1").is_none());
    }

    #[test]
    fn called_work_is_placed_from_its_gear_room_or_panel_to_the_site() {
        let sp = spec();
        assert_eq!(slab_level(&sp).as_deref(), Some("Level 1"));
        let rooms = vec![Room {
            level: "Level 1".into(),
            name: "COMM ROOM 105".into(),
            outline: vec![[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]],
            ..Room::default()
        }];
        let mk = |what: &str, text: &str| Callout {
            trade: "E".into(),
            sheet: "E-100".into(),
            from: "note",
            what: what.into(),
            text: text.into(),
            ..Callout::default()
        };
        let mut prim = mk("service_primary", "TWO (2) 5\" PVC MIN 48\" BELOW GRADE FOR PRIMARY");
        prim.count = 2;
        prim.size_in = Some(5.0);
        prim.cover_in = Some(48.0);
        let mut tel = mk("telecom", "PROVIDE (2) 4\" CONDUITS FROM STREET TELCO TO COMM ROOM");
        tel.count = 2;
        tel.size_in = Some(4.0);
        tel.room = Some("COMM".into());
        let ev = mk("ev_charger", "PROVIDE POWER FOR ELECTRIC VEHICLE CHARGER");
        let lost = mk("telecom", "TO MISSING ROOM");
        let mut lost = lost;
        lost.room = Some("VAULT".into());
        let fb = mk("floor_box", "UNDER SLAB CONDUIT FOR FLOOR BOX");
        let mut sump = mk("storm", "ROUTE SUMP PUMP DISCHARGE UNDERSLAB TO EXTERIOR WALL AND DAYLIGHT");
        sump.trade = "P".into();
        let mut legend = mk("water", "COLD WATER PIPING (BELOW SLAB)");
        legend.trade = "P".into();
        legend.from = "legend";
        let (runs, fates) = place(&sp, &rooms, &[prim, tel, ev, lost, fb, sump, legend], &|c| c.what == "floor_box");
        // The sump's discharge: from the hoistway (its circuit names the lift) to the nearest wall
        // (south, 100 from it) and a foot out, up to daylight.
        let st: Vec<&MepRun> = runs.iter().filter(|r| r.system == "P-UG-ST").collect();
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].points.first(), Some(&[300.0, 100.0]));
        assert_eq!(st[0].points.last(), Some(&[300.0, -12.0]));
        assert_eq!((st[0].size_in[0], st[1].top_ft), (2.0, Some(0.5)));
        assert!(st[0].size_source.starts_with("rule:"));
        let runs: Vec<MepRun> = runs.into_iter().filter(|r| r.system != "P-UG-ST").collect();
        assert!(runs.iter().all(|r| r.system == E_UG && r.level == "Level 1"));
        // The primary: two conduits out past the pad, at 48" cover below the floor to the top
        // (plus the conduit), coming up at the pad outside the east wall (nearest the switchboard).
        let prim_runs: Vec<&MepRun> = runs.iter().filter(|r| r.height_source.contains("service_primary") && r.points.len() >= 2).collect();
        assert_eq!(prim_runs.len(), 2);
        let bottom = prim_runs[0].bottoms_ft[0];
        assert!((bottom + (48.0 + 5.0) / 12.0).abs() < 1e-9, "{bottom}");
        assert!(prim_runs[0].points.iter().all(|p| p[0] > 1200.0), "{:?}", prim_runs[0].points);
        // The telecom conduits: into the room so named, the stub-up a foot above the floor.
        let tel_up: Vec<&MepRun> = runs.iter().filter(|r| r.height_source.contains("telecom") && r.points.len() == 1).collect();
        assert_eq!(tel_up.len(), 2);
        assert_eq!(tel_up[0].points[0], [50.0, 50.0]);
        assert_eq!(tel_up[0].top_ft, Some(1.0));
        // The EV feed out of the panel whose schedule has it, the size assumed and said so.
        let ev_run = runs.iter().find(|r| r.height_source.contains("ev_charger") && r.points.len() >= 2).expect("ev");
        assert_eq!(ev_run.points.first(), Some(&[210.0, 502.0]));
        assert!(ev_run.size_source.contains("smallest"));
        let status: Vec<&str> = fates.iter().map(|f| f.status).collect();
        assert_eq!(status, vec!["placed", "placed", "placed", "not_placed", "placed_elsewhere", "placed", "not_placed"]);
        assert!(fates[6].how.contains("line pattern"));
        assert!(fates[3].how.contains("VAULT"));
        // The note's steel elbows and risers go with its runs.
        let mut steel = mk("service_primary", "PRIMARY");
        steel.steel_ells = true;
        let (sr, _) = place(&sp, &rooms, &[steel], &|_| false);
        assert!(sr.iter().all(|r| r.height_source.contains("steel elbows and risers")));
        // A telecom room upstairs: under the slab to the riser below it, up to it.
        let up = vec![Room {
            level: "Level 2".into(),
            name: "DATA 201".into(),
            outline: vec![[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]],
            ..Room::default()
        }];
        let mut t2 = mk("telecom", "PROVIDE (1) 4\" CONDUIT FROM STREET TELCO TO DATA ROOM");
        t2.room = Some("DATA".into());
        let (tr, tf) = place(&sp, &up, &[t2], &|_| false);
        assert_eq!(tf[0].status, "placed", "{:?}", tf[0]);
        assert!(tf[0].how.contains("rising to it on Level 2"));
        assert_eq!(tr.iter().find(|r| r.points.len() == 1).and_then(|r| r.top_ft), Some(11.0));
    }

    #[test]
    fn called_work_the_model_has_no_place_for_is_asked_by_rfi_never_guessed() {
        let sp = spec();
        // The model's only room is an office: the note's telecom room isn't in it.
        let rooms = vec![Room {
            level: "Level 1".into(),
            name: "OFFICE 101".into(),
            outline: vec![[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]],
            ..Room::default()
        }];
        let mk = |what: &str, text: &str, room: Option<&str>| Callout {
            trade: "E".into(),
            sheet: "E-100".into(),
            from: "note",
            what: what.into(),
            text: text.into(),
            room: room.map(Into::into),
            ..Callout::default()
        };
        let tel = mk("telecom", "TWO (2) 4\" CONDUITS FOR TELCO SERVICE ENTRANCE TO SERVER ROOM", Some("SERVER"));
        let mut legend = mk("water", "COLD WATER PIPING (BELOW SLAB)", None);
        legend.trade = "P".into();
        legend.from = "legend";
        let fb = mk("floor_box", "UNDER SLAB CONDUIT FOR FLOOR BOX", None);
        let called = [tel, legend, fb];
        let (runs, fates) = place(&sp, &rooms, &called, &|_| false);
        // Nothing drawn for the telecom conduits: no fallback to the gear's or any other room.
        assert!(runs.iter().all(|r| !r.height_source.contains("telecom")), "{runs:?}");
        assert_eq!(fates[0].status, "not_placed");
        assert!(fates[0].how.contains("no SERVER (telecom) room in the model"), "{}", fates[0].how);
        let ask = fates[0].ask.as_deref().unwrap_or_default();
        assert!(ask.contains("E-100 note") && ask.contains("SERVER") && ask.contains("Which room"), "{ask}");
        // A legend line type is not a question: it places where the plans draw it.
        assert!(fates[1].ask.is_none());
        assert!(fates[2].ask.is_some());
        let rfis = unplaced_rfis(&sp, &called, &fates, 10);
        assert_eq!(rfis.len(), 2);
        assert_eq!(rfis[0].kind, Some(cadaddy_walk3d::RfiKind::ServiceEntrance));
        assert_eq!(rfis[1].kind, Some(cadaddy_walk3d::RfiKind::PourHold));
        assert_eq!((rfis[0].level.as_str(), rfis[0].sheets.clone()), ("Level 1", vec!["E-100".to_string()]));
        assert!(rfis[0].assumed.contains("nothing drawn"));
        assert!(rfis[0].id.starts_with("RFI-UGN"));
        // At the slab level's service gear; the same ids on a rerun; capped.
        let gear = service_gear(&sp, "Level 1").map(centre);
        assert_eq!(Some(rfis[0].at), gear);
        let again = unplaced_rfis(&sp, &called, &fates, 10);
        assert_eq!(rfis.iter().map(|r| &r.id).collect::<Vec<_>>(), again.iter().map(|r| &r.id).collect::<Vec<_>>());
        assert_eq!(unplaced_rfis(&sp, &called, &fates, 1).len(), 1);
        // With the room in the model it is placed and nothing is asked.
        let server = vec![Room { name: "SERVER 102".into(), ..rooms[0].clone() }];
        let (_, placed) = place(&sp, &server, &called[..1], &|_| false);
        assert_eq!((placed[0].status, placed[0].ask.is_none()), ("placed", true));
        assert!(unplaced_rfis(&sp, &called[..1], &placed, 10).is_empty());
    }

    /// Q6180: a room the architectural plans call something else that another trade's sheet
    /// names the MDF (its other name and function) takes the telecom service conduits, by the
    /// note's room word and, for a note naming no room, by its function.
    #[test]
    fn telecom_conduits_find_the_room_a_trade_names_by_its_other_name_or_function() {
        let sp = spec();
        let square = vec![[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]];
        let rooms = vec![
            Room {
                level: "Level 1".into(),
                name: "OFFICE 101".into(),
                outline: square.iter().map(|p| [p[0] + 300.0, p[1]]).collect(),
                ..Room::default()
            },
            Room { level: "Level 2".into(), name: "STORAGE 201".into(), outline: square.clone(), aka: "MDF".into(), function: Some("mdf".into()) },
        ];
        let mk = |text: &str, room: Option<&str>| Callout {
            trade: "E".into(),
            sheet: "E-100".into(),
            from: "note",
            what: "telecom".into(),
            text: text.into(),
            room: room.map(Into::into),
            ..Callout::default()
        };
        for c in [mk("TWO 3\" CONDUITS FROM THE TELEPHONE UTILITY TO THE MDF", Some("MDF")), mk("PROVIDE (2) 4\" CONDUITS FOR TELCO SERVICE", None)] {
            let (runs, fates) = place(&sp, &rooms, &[c], &|_| false);
            assert_eq!(fates[0].status, "placed", "{fates:?}");
            assert!(fates[0].how.contains("room STORAGE 201") && fates[0].how.contains("rising to it on Level 2"), "{}", fates[0].how);
            assert!(runs.iter().any(|r| r.height_source.contains("telecom")), "{runs:?}");
        }
        // Without the trade's name the note's MDF is in no room.
        let plain: Vec<Room> = rooms.iter().map(|r| Room { aka: String::new(), function: None, ..r.clone() }).collect();
        let (_, fates) = place(&sp, &plain, &[mk("TWO 3\" CONDUITS FROM THE TELEPHONE UTILITY TO THE MDF", Some("MDF"))], &|_| false);
        assert_eq!(fates[0].status, "not_placed", "{fates:?}");
    }

    #[test]
    fn only_runs_under_the_slab_level_are_buried_and_stacks_go_down_to_the_drain() {
        let sp = spec();
        let up = sp.mep.runs.iter().find(|r| r.level == "Level 2").expect("upper");
        // Under Level 2's floor is Level 1's ceiling, not the ground.
        assert!(!below_slab(&sp, up));
        let mut down = up.clone();
        down.level = "Level 1".into();
        assert!(below_slab(&sp, &down));
        let bases = stack_bases(&sp, false);
        assert_eq!(bases.len(), 1);
        assert_eq!((bases[0].system.as_str(), bases[0].top_ft, bases[0].bottoms_ft[0]), ("P-UG-SAN", Some(0.0), -2.0));
        assert!(ug_system(&bases[0].system) && ug_system("E-UG") && !ug_system("E-FEEDER"));
    }

    #[test]
    fn a_stack_base_is_never_drawn_work() {
        // No plan draws the base: it is laid by rule under the stack. Under a drawn stack it is
        // derived; under a stack the build inferred (a storey's drains no drawn stack serves) it
        // is inferred too. Either way it says why, and the drawn quantities never count it.
        let sp = spec();
        let drawn = stack_bases(&sp, false);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].made, cadaddy_walk3d::Made::Derived);
        assert!(drawn[0].basis.contains("stack base") && drawn[0].basis.contains("SAN stack"), "{}", drawn[0].basis);
        let mut inferred = sp.clone();
        for r in inferred.mep.runs.iter_mut().filter(|r| r.top_ft.is_some()) {
            r.made = cadaddy_walk3d::Made::Inferred;
        }
        let bases = stack_bases(&inferred, false);
        assert_eq!(bases.len(), 1);
        assert_eq!(bases[0].made, cadaddy_walk3d::Made::Inferred);
        assert_eq!(super::super::provenance::of_run(&bases[0]).0, cadaddy_walk3d::Made::Inferred);
        assert!(!bases[0].basis.is_empty());
    }

    #[test]
    fn a_stack_the_plumbing_joins_through_the_floors_still_gets_its_base_once() {
        // Each floor's plan draws the waste stack; the plumbing makes them one riser from the
        // slab level's floor. The underground plan then carries it down to the building drain:
        // one base per stack, its length below the floor counted once (the stack's own bottom is
        // the floor, the base's top).
        let mut sp = spec();
        let riser = |level: &str, at: [f64; 2]| {
            let mut r = super::super::printcond::run("SAN", level, "P-101", vec![at], 4.0, 0.0);
            r.top_ft = Some(10.0);
            r
        };
        // Both floors' plans in one place (their bases).
        for l in &mut sp.levels {
            l.base = Some([0.0, 0.0]);
        }
        sp.mep.runs = vec![riser("Level 1", [600.0, 300.0]), riser("Level 2", [600.0, 300.0])];
        sp.mep.systems.push(
            serde_json::from_value(json!({"name": "SAN", "kind": "pipe", "layer": "P-SAN", "size_in": [4.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
        let joined = super::super::plumbing::continuous_risers(&mut sp);
        assert_eq!(joined["stacks"], 1, "{joined}");
        let stack = sp.mep.runs.iter().find(|r| r.system == "SAN").expect("the stack");
        assert_eq!(stack.bottoms_ft.first().copied(), Some(0.0), "{}", stack.height_source);
        let bases = stack_bases(&sp, false);
        assert_eq!(bases.len(), 1, "{:?}", sp.mep.runs);
        assert_eq!((bases[0].system.as_str(), bases[0].top_ft), ("P-UG-SAN", Some(0.0)));
        assert!(bases[0].bottoms_ft[0] < 0.0);
    }

    #[test]
    fn the_slab_levels_untagged_drains_go_under_its_floor_and_the_rest_keep_their_height() {
        let mut sp = spec();
        let run = |system: &str, level: &str, pts: Vec<[f64; 2]>, bottom: f64, source: &str, top: Option<f64>| -> MepRun {
            let mut r = super::super::printcond::run(system, level, "P-101", pts, 4.0, bottom);
            r.height_source = source.into();
            r.top_ft = top;
            r
        };
        let two = vec![[100.0, 100.0], [100.0, 400.0], [500.0, 400.0]];
        sp.mep.runs = vec![
            // Seated in the ceiling by default (no height on the plan): the building drain.
            run("SAN", "Level 1", two.clone(), 8.75, "default", None),
            run("ST", "Level 1", two.clone(), 0.0, "", None),
            // A height the plan gives stays.
            run("SAN", "Level 1", two.clone(), 1.0, "tag", None),
            // Upper floors' drains run in the ceiling below them.
            run("SAN", "Level 2", two.clone(), 8.0, "default", None),
            // Water and vent piping, and a stack (a riser), aren't the building drain.
            run("CW", "Level 1", two.clone(), 8.75, "default", None),
            run("V", "Level 1", two.clone(), 8.75, "default", None),
            run("SAN", "Level 1", vec![[600.0, 300.0]], 0.0, "default", Some(10.0)),
        ];
        let (moved, length) = slab_drains(&mut sp);
        assert_eq!(moved, 2);
        assert!((length - 2.0 * 700.0).abs() < 1e-6, "{length}");
        let invert = -rules().depths.drain_invert_ft;
        for r in &sp.mep.runs[..2] {
            assert!(r.bottoms_ft.iter().all(|b| (b - invert).abs() < 1e-9), "{:?}", r.bottoms_ft);
            assert!(r.height_source.starts_with(SLAB_DRAIN_PREFIX) && r.height_source.contains("invert"), "{}", r.height_source);
            assert!(below_slab(&sp, r));
            assert!(!made_here(r), "a rerun keeps the plan's drains");
        }
        let kept: Vec<f64> = sp.mep.runs[2..].iter().map(|r| r.bottoms_ft[0]).collect();
        assert_eq!(kept, vec![1.0, 8.0, 8.75, 8.75, 0.0]);
        assert!(sp.mep.runs[2..].iter().all(|r| !below_slab(&sp, r)));
        // The stack still gets its base; a rerun finds the drains moved.
        assert_eq!(stack_bases(&sp, false).len(), 1);
        assert_eq!(slab_drains(&mut sp), (0, 0.0));
        // A large job's drains and stacks after thousands of other runs: still found.
        let mut big = spec();
        let filler = run("E-BRANCH", "Level 1", vec![[0.0, 0.0], [10.0, 0.0]], 9.0, "default", None);
        let mut runs = vec![filler; MAX_ITEMS + 1_000];
        runs.push(run("SAN", "Level 1", vec![[100.0, 100.0], [300.0, 100.0]], 8.75, "default", None));
        runs.push(run("SAN", "Level 1", vec![[600.0, 300.0]], 0.0, "default", Some(10.0)));
        big.mep.runs = runs;
        assert_eq!(slab_drains(&mut big).0, 1);
        assert_eq!(stack_bases(&big, false).len(), 1);
        // No slab level, nothing moved.
        let mut none = BuildingSpec::default();
        none.levels.clear();
        none.mep.runs = vec![run("SAN", "Level 1", two, 0.0, "default", None)];
        assert_eq!(slab_drains(&mut none), (0, 0.0));
    }

    #[test]
    fn the_slab_drains_slope_between_the_plans_inverts_and_branches_rise_at_the_codes_fall() {
        let inv = |level: &str, at: [f64; 2], depth_ft: f64, text: &str| cadaddy_walk3d::MepInvert {
            level: level.into(),
            at,
            depth_ft,
            text: text.into(),
            source_sheet: "P-101".into(),
        };
        let drain = |size: f64, pts: Vec<[f64; 2]>| -> MepRun {
            let mut r = super::super::printcond::run("SAN", "Level 1", "P-101", pts, size, 8.75);
            r.height_source = "default".into();
            r
        };
        let build = |west: f64, east: f64| {
            let mut sp = spec();
            sp.mep.runs.extend([
                // The building drain, west to east (83 ft), out at the east end.
                drain(6.0, vec![[100.0, 300.0], [1100.0, 300.0]]),
                // A branch into its middle, no invert of its own.
                drain(3.0, vec![[500.0, 300.0], [500.0, 500.0]]),
                // A drain of its own, no invert by it.
                drain(4.0, vec![[100.0, 560.0], [300.0, 560.0]]),
                // A branch stopped short of the main (20 in off it) by one of its pieces' ends.
                drain(4.0, vec![[230.0, 320.0], [230.0, 450.0]]),
                // And another from the same end (a junction of three by the main).
                drain(4.0, vec![[230.0, 320.0], [330.0, 420.0]]),
            ]);
            sp.mep.inverts = vec![
                inv("Level 1", [95.0, 304.0], west, "24\" INVERT"),
                inv("Level 1", [1104.0, 296.0], east, "48\" INVERT"),
                inv("Level 1", [700.0, 100.0], 3.0, "36\" INVERT"),
                inv("Level 2", [100.0, 300.0], 1.0, "12\" INVERT"),
            ];
            assert_eq!(slab_drains(&mut sp).0, 5);
            sp
        };
        let mut sp = build(2.0, 4.0);
        let got = slope_drains(&mut sp);
        assert_eq!((got.inverts, got.attached, got.networks, got.runs, got.flatter_than_code), (3, 2, 1, 4, 0), "{got:?}");
        assert_eq!(got.unattached, vec!["36\" INVERT".to_string()]);
        let n = sp.mep.runs.len();
        let (main, branch, alone, short, third) =
            (&sp.mep.runs[n - 5], &sp.mep.runs[n - 4], &sp.mep.runs[n - 3], &sp.mep.runs[n - 2], &sp.mep.runs[n - 1]);
        // The main: cut into pieces of 10 ft at most, falling evenly from 2 ft to 4 ft.
        assert!(main.points.len() >= 10 && main.bottoms_ft.len() + 1 == main.points.len());
        assert!(main.points.windows(2).all(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) <= 120.0 + 1e-9));
        assert!(main.bottoms_ft.windows(2).all(|w| w[1] < w[0]), "{:?}", main.bottoms_ft);
        let want = |x: f64| -(2.0 + 2.0 * (x - 100.0) / 1000.0);
        for (w, b) in main.points.windows(2).zip(&main.bottoms_ft) {
            assert!((b - want((w[0][0] + w[1][0]) / 2.0)).abs() < 1e-3, "{b} at {:?}", w);
        }
        assert!(main.height_source.starts_with(SLAB_DRAIN_PREFIX) && main.height_source.contains(SLOPED_MARK));
        assert!(main.height_source.contains("24\" INVERT") && main.height_source.contains("48\" INVERT") && main.height_source.contains("IPC 704.1"));
        // The branch rises from the main at 1/8 in per foot (3 in pipe), north.
        let at_junction = -want(500.0);
        assert!(branch.bottoms_ft.windows(2).all(|w| w[1] > w[0]), "{:?}", branch.bottoms_ft);
        assert!(branch.bottoms_ft.iter().all(|b| -b < at_junction && -b >= rules().slope.min_depth_ft));
        let rise = at_junction - (-branch.bottoms_ft[branch.bottoms_ft.len() - 1]);
        assert!(rise > 0.1 && rise < 0.2, "{rise}");
        // The lone drain keeps the rule's invert.
        assert!(alone.bottoms_ft.iter().all(|b| (b + rules().depths.drain_invert_ft).abs() < 1e-9));
        assert!(!alone.height_source.contains(SLOPED_MARK));
        // The branches stopped short join the network: they rise from the main too.
        assert!(short.height_source.contains(SLOPED_MARK) && third.height_source.contains(SLOPED_MARK), "{}", third.height_source);
        assert!(short.bottoms_ft.windows(2).all(|w| w[1] > w[0]) && -short.bottoms_ft[0] < -want(230.0) + 0.05, "{:?}", short.bottoms_ft);
        // The stack on the main goes down to the drain's depth there (3 ft), not the rule's 2 ft.
        let bases = stack_bases(&sp, false);
        assert_eq!(bases.len(), 1);
        assert!((bases[0].bottoms_ft[0] + 3.0).abs() < 0.15, "{:?}", bases[0].bottoms_ft);
        assert!(bases[0].height_source.contains(SLOPED_MARK));
        // A rerun gives the same.
        let before: Vec<Vec<f64>> = sp.mep.runs.iter().map(|r| r.bottoms_ft.clone()).collect();
        assert_eq!(slope_drains(&mut sp).runs, 4);
        assert_eq!(sp.mep.runs.iter().map(|r| r.bottoms_ft.clone()).collect::<Vec<_>>(), before);
        // Inverts falling less than the code's least fall (6 in over 83 ft): kept, for review.
        let mut flat = build(2.0, 2.5);
        let got = slope_drains(&mut flat);
        assert_eq!(got.flatter_than_code, 1);
        let m = &flat.mep.runs[flat.mep.runs.len() - 5];
        assert!((m.bottoms_ft[0] + 2.0).abs() < 0.05 && (m.bottoms_ft[m.bottoms_ft.len() - 1] + 2.5).abs() < 0.05, "{:?}", m.bottoms_ft);
        // No inverts: nothing sloped.
        let mut none = build(2.0, 4.0);
        none.mep.inverts.clear();
        assert_eq!(slope_drains(&mut none), Sloped::default());
    }

    #[test]
    fn feeds_on_the_slab_level_are_weighed_with_reasons_and_an_alternative() {
        let sp = spec();
        let fr = FramingAbove { kind: "joist".into(), item: "I-joist 11-7/8\"".into(), members: 40, source: "joist layout".into() };
        let ps = weigh(&sp, Some(&fr), Some("Below slab (26 05 33): PVC"));
        // F1: two 3" raceways under I-joists: under the slab, its alternative overhead.
        let f1 = ps.iter().find(|p| p.subject.contains("F1")).expect("F1");
        assert_eq!(f1.decision, "under_slab");
        assert!(
            f1.reasons.iter().any(|r| r.contains("parallel"))
                && f1.reasons.iter().any(|r| r.contains("I-joist"))
                && f1.reasons.iter().any(|r| r.contains("26 05 33"))
        );
        assert!(f1.alternative.starts_with("overhead"));
        // Nothing routes it yet: the proposal adds its route, stubbed up at both ends.
        let runs = proposal_runs(&sp, f1);
        assert_eq!(runs.len(), 2 * 3);
        assert!(runs.iter().all(|r| r.height_source == "proposed" && r.system == E_UG));
        // F2 (one 1" raceway, short): overhead.
        let f2 = ps.iter().find(|p| p.subject.contains("F2")).expect("F2");
        assert_eq!(f2.decision, "overhead");
        assert!(proposal_runs(&sp, f2).is_empty());
        // The lift's row: to the hoistway on the slab.
        let lift = ps.iter().find(|p| p.subject.contains("LIFT")).expect("lift");
        assert_eq!((lift.to.as_str(), lift.conduits, lift.size_in), ("LIFT", 1, 1.5));
        // No spec method: said, and it counts against.
        let none = weigh(&sp, None, None);
        assert!(none.iter().all(|p| p.reasons.iter().any(|r| r.contains("lists no method"))));
    }

    #[test]
    fn a_rows_feed_and_the_slabs_edge_are_read() {
        assert_eq!(row_feed("feeder 74: 1 set(s) of 4 4 cu, ground 8, in 1.25\" conduit"), Some((1, 1.25, "74".into())));
        assert_eq!(row_feed("feeder 31: 2 set(s) of 4 350 kcmil cu, ground 1/0, in 3\" conduit"), Some((2, 3.0, "31".into())));
        assert_eq!(row_feed("3#12, 1#12 G"), None);
        let b = [0.0, 0.0, 100.0, 50.0];
        assert_eq!(nearest_edge(b, [95.0, 25.0]), ([100.0, 25.0], [1.0, 0.0]));
        assert_eq!(nearest_edge(b, [50.0, 2.0]), ([50.0, 0.0], [0.0, -1.0]));
        assert_eq!(nearest_edge(b, [-20.0, 25.0]), ([0.0, 25.0], [-1.0, 0.0]));
        assert_eq!(sheet_trade("E-101"), Some("E"));
        assert_eq!(sheet_trade("P-201"), Some("P"));
        assert_eq!(sheet_trade("A201"), None);
    }
}
