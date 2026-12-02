//! Objects the documents define and mark that no other build step makes (Q6192): a duct smoke
//! detector a mechanical legend abbreviates and the mechanical plans tag, a door holder the fire
//! alarm legend gives a row, an occupancy sensor or an exit sign an electrical keynote calls for,
//! a pump or a charger only an electrical note names.
//!
//! Every class is rules data ([`doc_objects.json`]): the words the documents name it by, its
//! trade, how it mounts, its connection; nothing here names a job's sheet, room or tag. The
//! readers take a class's code from the set's own legends and abbreviation lists (the sheet's own
//! first, then its trade's, then the general sheets'), its marks from the plans' tags and keynote
//! markers, and, for a class no plan marks, its count from the note that names it (each one
//! proposed, its location not drawn).

use cadaddy_mepfix::key;
use std::collections::BTreeMap;

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::Deserialize;

use super::dampers::LegendEntry;

const RULES: &str = include_str!("doc_objects.json");

/// The most words of a note read for its objects.
const MAX_NOTE_WORDS: usize = 400;

/// A class of object the documents name.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Class {
    /// The element's kind (`duct_smoke_detector`).
    pub kind: String,
    pub name: String,
    /// Word groups: a text naming the class holds every word of one group.
    pub words: Vec<Vec<String>>,
    /// Words that make a text name something else (a smoke detector's DAMPER).
    pub not_words: Vec<String>,
    /// `fire alarm`, `electrical`, `low voltage`, `plumbing`, `mechanical`, `general`.
    pub trade: String,
    /// The scope split's kind for it (`duct detector`): whose work it is.
    pub scope_kind: String,
    /// Its fire alarm device kind (the scope rules' `fa_kinds`).
    pub fa_kind: String,
    /// Other trades whose plans tag it (a duct detector on the mechanical plans).
    pub tag_trades: Vec<String>,
    /// `duct`, `wall`, `ceiling`, `ceiling_below`, `floor`, `roof`, `site`.
    pub mount: String,
    /// A wall-mounted class's centre above its floor, inches.
    pub height_in: f64,
    /// Width, depth, height, inches.
    pub size_in: [f64; 3],
    /// `power`, `fire_alarm`, `data`: what the electrical side gives it when no note says.
    pub connection: String,
    /// Fire alarm modules each one takes (a duct detector's shutdown relay).
    pub fa_modules: u32,
    /// A remote test station where the fire alarm drawings show them.
    pub remote_test: bool,
    /// Built only from the notes that name it (no plan marks it by a code of its own).
    pub note_only: bool,
    /// Read from the plans' code tags (false: a class another step builds from its legend
    /// symbols, an occupancy sensor; only its keynotes and notes are read here).
    #[serde(default = "yes")]
    pub from_tags: bool,
    /// Kinds of other steps' elements that are this class there (`_damper`: any damper kind;
    /// a leading `_` matches the end of the kind).
    pub also_kinds: Vec<String>,
    pub source: String,
    /// The rooms it goes in by trade practice (`KITCHEN` for a range): where an object only a
    /// note names is set when no plan draws it, one a room, a room whose name holds every word of
    /// one entry. Empty: no room is its own, and an object no plan places is asked about, never
    /// set at a stand-in place (fix-objects-far-outside-building).
    pub place_words: Vec<String>,
    pub place_source: String,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Connection {
    pub via: String,
    pub words: Vec<String>,
}

/// A box the build adds for a connection (an equipment connection box, a module).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxRule {
    pub kind: String,
    pub name: String,
    pub box_in: [f64; 3],
    pub height_in: f64,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub source: String,
    pub classes: Vec<Class>,
    pub connections: Vec<Connection>,
    pub not_new_words: Vec<String>,
    /// The model's kinds of runs (`conduit`, `pipe`, `duct`): never an object of a class.
    pub run_kinds: Vec<String>,
    /// `ALL`, `EACH`: a note naming a class after one speaks of every one there is (a rule), not
    /// of new ones.
    pub all_words: Vec<String>,
    /// Words of a note that call for objects (`PROVIDE`, `INSTALL`): a note naming a class with
    /// none of them, no count and no `AT EACH …` tells how to wire or build the ones there are
    /// (`CIRCUIT EXIT SIGNS TO …`, `EXIT SIGNS SHALL BE LED`), it calls for none (Q6361).
    pub call_words: Vec<String>,
    /// Words after a class's words that call for one at every place of a kind (`EXIT SIGN AT EACH
    /// STAIR DOOR`); `ANY` is none (`… AHEAD OF ANY SWITCH`).
    pub each_words: Vec<String>,
    /// Words that end a note's room type (`EACH GUEST ROOM SHALL …`: the type is `GUEST`).
    pub room_stop_words: Vec<String>,
    /// Words of a room type that name no type of their own (`ROOM`, `TYPE`): left out when the
    /// type's words are matched with the rooms' names.
    pub room_generic_words: Vec<String>,
    /// The most words of a room type read after `ALL` / `EACH`.
    pub room_type_words: usize,
    /// The words that put a class's object at another object, its host (`OVER`, `ABOVE`, `NEXT
    /// TO`), each with where it goes there ([`HostRelation::place`]).
    pub host_relations: Vec<HostRelation>,
    /// Words that say where a class's object is put (`MOUNTED`, `LOCATED`): with a host and a
    /// room type (`… MOUNTED OVER THE OUTLET IN GUEST ROOMS`) a note calls for one at each host.
    pub host_place_words: Vec<String>,
    /// Words before the rooms a host is looked for in (`IN EACH GUEST ROOM`).
    pub host_room_words: Vec<String>,
    /// Words after a host before what tells it from the others of its kind (`… OUTLET BEHIND
    /// THE TV`, `… DOOR WITH A CARD READER`).
    pub host_qualifier_words: Vec<String>,
    /// Words of a host's phrase that name nothing of it (`THE`, `SINGLE GANG`, `LOCATION`).
    pub host_filler_words: Vec<String>,
    /// Words that end a host's phrase.
    pub host_stop_words: Vec<String>,
    /// Words starting another clause (`AND`): a relation word after one is not the class's.
    pub host_clause_words: Vec<String>,
    /// The most words between a class's words and its host relation word.
    pub host_relation_words: usize,
    /// A host's words standing for any of several (`LOW VOLTAGE`: a data, TV or telephone outlet).
    pub host_families: Vec<HostFamily>,
    /// Element kinds that are never a host (the building's parts: a wall, a room).
    pub host_not_kinds: Vec<String>,
    /// How far above, below or beside its host an object goes when the note gives no distance.
    pub host_offset_in: f64,
    pub host_offset_source: String,
    /// How far from a host (feet) the object that tells it apart stands (the card reader at a door).
    pub host_reach_ft: f64,
    /// How far outside its room's outline (feet) a host is still the room's (a wall device
    /// stands in its wall).
    pub host_room_margin_ft: f64,
    /// The most model elements read as hosts.
    pub max_hosts: usize,
    pub host_source: String,
    pub count_words: BTreeMap<String, u32>,
    /// Words a number after which is a circuit's, a panel's or a sheet's, no count.
    pub number_words: Vec<String>,
    pub max_note_count: u32,
    pub remote_test_words: Vec<Vec<String>>,
    pub power_box: BoxRule,
    pub data_outlet: BoxRule,
    pub fa_module: BoxRule,
    pub remote_test: BoxRule,
    pub tag_reach_ft: f64,
    /// How far from its marker a keynote's object may stand (a marker sits off it, on a leader).
    pub keynote_reach_ft: f64,
    /// The most characters of a device legend's code.
    pub legend_code_chars: usize,
    pub duct_reach_ft: f64,
    pub dedupe_ft: f64,
    pub existing_reach_ft: f64,
    pub max_sheets: usize,
    pub max_elements: usize,
    /// The receptacle built for an object whose note calls for one (`PROVIDE 30A 120V RECEPTACLE
    /// FOR RANGE`) where no drawn receptacle stands at its marker.
    pub receptacle_box: BoxRule,
    /// How far from a typical room's keynote marker (feet) a drawn receptacle is the one its note
    /// speaks of.
    pub receptacle_reach_ft: f64,
    /// Words of a note's sentence that say where its receptacle is mounted.
    pub mount_words: Vec<String>,
    /// The words after a load's `<n>VA/` (or `<n> VA PER`) that make a load calculation's line one
    /// unit's (`RANGE CONNECTION (2,400VA/SUITE)`).
    pub per_unit_words: Vec<String>,
    pub load_calc_source: String,
}

/// A word (or words in a row) putting a class's object at its host, and where there: `on` (over
/// it, at its place and height), `at`, `above`, `below`, `beside`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct HostRelation {
    pub words: Vec<String>,
    pub place: String,
}

/// Host words standing for any of several (`LOW VOLTAGE`: `DATA`, `TV`, `TELEPHONE` …).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct HostFamily {
    pub words: String,
    pub any: Vec<String>,
}

/// The objects a note puts its class's object at (`WIRELESS ACCESS POINT MOUNTED OVER THE LOW
/// VOLTAGE OUTLET BEHIND THE TV IN EACH GUEST ROOM`): one at each of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Host {
    /// Where at its host (the relation's `place`): `on`, `at`, `above`, `below`, `beside`.
    pub place: String,
    /// The relation's words, as the note says them (`OVER`).
    pub relation: String,
    /// The host's words, filler left out (`LOW VOLTAGE OUTLET`).
    pub words: Vec<String>,
    /// What tells the host from the others of its kind, each a phrase (`TV`, `CARD READER`).
    pub qualifiers: Vec<Vec<String>>,
    /// The room type it is in (`IN EACH GUEST ROOM`: `GUEST ROOM`), empty when the note names none.
    pub rooms: Vec<String>,
    /// The distance off the host the note gives (`12" ABOVE`), inches.
    pub offset_in: Option<f64>,
    /// The note says where the object is put (`MOUNTED`, `LOCATED`).
    pub placed: bool,
    /// The note speaks of every such host (`OVER EACH OUTLET`, `OVER THE OUTLETS`), not of one
    /// (`MOUNTED OVER OUTLET`: a keynote's, the outlet at its marker).
    pub each: bool,
}

impl Host {
    /// The host as the note says it (`LOW VOLTAGE OUTLET BEHIND TV`).
    pub(crate) fn said(&self) -> String {
        let mut out = self.words.join(" ");
        for q in &self.qualifiers {
            out.push_str(" / ");
            out.push_str(&q.join(" "));
        }
        out
    }
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// A text's words, upper case, split at spaces and punctuation (`FIRE/SMOKE` is two).
pub(crate) fn words(t: &str) -> Vec<String> {
    t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(MAX_NOTE_WORDS).map(str::to_string).collect()
}

/// Whether `have` holds `phrase` (one word or several in a row).
fn holds(have: &[String], phrase: &str) -> bool {
    let p = words(phrase);
    // A word's plural holds it too (`CIRCUITS`).
    !p.is_empty() && have.windows(p.len()).any(|w| w.iter().zip(&p).all(|(a, b)| a == b || a.strip_suffix('S') == Some(b.as_str())))
}

/// The class a text names: every word of one of its groups (in the rules' order), none of its
/// `not_words`. `DUCT MOUNTED SMOKE DETECTOR` is a duct smoke detector; `SMOKE DAMPER` none.
pub(crate) fn class_of(text: &str) -> Option<&'static Class> {
    let w = words(text);
    class_of_words(&w)
}

fn class_of_words(w: &[String]) -> Option<&'static Class> {
    rules().classes.iter().find(|c| {
        c.words.iter().any(|g| !g.is_empty() && g.iter().all(|x| w.iter().any(|y| y.eq_ignore_ascii_case(x))))
            && !c.not_words.iter().any(|x| holds(w, x))
    })
}

/// Whether another step's element of `kind` (its words `words`) is one of the class's.
pub(crate) fn is_class(class: &Class, kind: &str, words: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase();
    class.kind.eq_ignore_ascii_case(&k)
        || class.also_kinds.iter().any(|a| match a.strip_prefix('_') {
            Some(end) => k.ends_with(&format!("_{end}")),
            None => k == a.to_ascii_lowercase(),
        })
        || class_of(&format!("{} {words}", k.replace('_', " "))).is_some_and(|c| c.kind == class.kind)
}

/// Whether `meaning` (another tag's legend words) names the same kind of thing as `class`: the
/// last word of one of its word groups (`DAMPER` of `RATED DAMPER` in `FIRE/SMOKE DAMPER`).
pub(crate) fn same_noun(class: &Class, meaning: &str) -> bool {
    let w = words(meaning);
    class
        .words
        .iter()
        .filter_map(|g| g.last())
        .any(|n| w.iter().any(|x| x.eq_ignore_ascii_case(n) || x.strip_suffix('S').is_some_and(|y| y.eq_ignore_ascii_case(n))))
}

/// Whether an element kind is a run's (a conduit, a pipe, a duct: the rules' `run_kinds`): a run
/// whose words name a class (a note's stub-up to the chargers) is none of its objects.
pub(crate) fn is_run_kind(kind: &str) -> bool {
    rules().run_kinds.iter().any(|k| k.eq_ignore_ascii_case(kind.trim()))
}

/// A class by its element kind.
pub(crate) fn class_by_kind(kind: &str) -> Option<&'static Class> {
    rules().classes.iter().find(|c| c.kind.eq_ignore_ascii_case(kind.trim()))
}

/// What a connection note gives the object: `fire_alarm`, `data` or `power` (the rules' order: the
/// specific words before the generic `CONNECT`).
pub(crate) fn connection_via(text: &str) -> Option<&'static str> {
    let w = words(text);
    rules().connections.iter().find(|c| c.words.iter().any(|x| holds(&w, x))).map(|c| c.via.as_str())
}

/// Whether a text speaks of work that is not new (existing, to be removed).
pub(crate) fn not_new(text: &str) -> bool {
    let w = words(text);
    rules().not_new_words.iter().any(|x| holds(&w, x))
}

/// The trade a sheet's discipline letter stands for, by the trade names the classes use.
pub(crate) fn trade_of_discipline(discipline: &str) -> &'static str {
    match discipline.trim().to_ascii_uppercase().as_str() {
        "E" => "electrical",
        "FA" | "FP" | "F" => "fire alarm",
        "T" | "LV" | "TC" | "TN" | "TY" => "low voltage",
        "P" | "PL" => "plumbing",
        "M" | "H" | "HVAC" => "mechanical",
        _ => "general",
    }
}

/// Whether two sheets' trades share their legends: the same trade, or electrical with fire alarm
/// or low voltage (an electrical plan tags the fire alarm legend's devices).
fn related(a: &str, b: &str) -> bool {
    let (ta, tb) = (trade_of_discipline(a), trade_of_discipline(b));
    let wired = |t: &str| matches!(t, "electrical" | "fire alarm" | "low voltage");
    ta == tb || (wired(ta) && wired(tb))
}

/// What `code` means on `sheet` (of `discipline`): its own legend row first, then one of its
/// trade's sheets (or a related trade's: [`related`]), then the general sheets'
/// (`rows` in order of preference); with the row it came from. Another trade's legend gives no
/// meaning: `SD` on a mechanical plan reads the mechanical abbreviations, `SP` on a life safety
/// plan isn't the plumbing legend's sump pump.
pub(crate) fn meaning<'a>(code: &str, sheet: &str, discipline: &str, rows: &'a [(String, LegendEntry)]) -> Option<&'a LegendEntry> {
    let c = code.trim();
    let hit = |e: &&(String, LegendEntry)| e.1.code.eq_ignore_ascii_case(c);
    let d = discipline.trim();
    rows.iter()
        .filter(hit)
        .find(|(_, e)| e.sheet == sheet)
        .or_else(|| rows.iter().filter(hit).find(|(di, _)| di.eq_ignore_ascii_case(d)))
        .or_else(|| rows.iter().filter(hit).find(|(di, _)| related(di, d)))
        .or_else(|| rows.iter().filter(hit).find(|(di, _)| trade_of_discipline(di) == "general"))
        .map(|(_, e)| e)
}

/// Whether a class's tags count on a sheet of `discipline`: its own trade's sheets and the ones
/// its rules list (`tag_trades`), a fire alarm or low-voltage class on the electrical ones too; a
/// general sheet (a life safety plan) only for the fire alarm and general classes; a general
/// class anywhere.
pub(crate) fn tagged_on(class: &Class, discipline: &str) -> bool {
    let t = trade_of_discipline(discipline);
    if class.tag_trades.iter().any(|x| x.eq_ignore_ascii_case(t)) {
        return true;
    }
    match class.trade.as_str() {
        "general" => true,
        "fire alarm" => matches!(t, "fire alarm" | "electrical" | "general"),
        "low voltage" => matches!(t, "low voltage" | "electrical"),
        own => t == own,
    }
}

/// A text that can be a legend's or a tag's code (`DH`, `KB`, `F/SD`): 2 to 6 characters,
/// upper-case letters (2 at least) and `/`.
pub(crate) fn code_like(v: &str) -> bool {
    let n = v.chars().count();
    let letters = v.chars().filter(char::is_ascii_uppercase).count();
    (2..=6).contains(&n) && letters >= 2 && v.chars().all(|c| c.is_ascii_uppercase() || c == '/')
}

/// The legend rows of a sheet whose words name one of the classes, though the code needn't
/// abbreviate them (a device legend's `DH` beside `ELECTROMAGNETIC DOOR HOLDER, FLUSH`): a code
/// with its row's texts to its right (on its line), in a column of codes (another code just above
/// or below it); or one text ending in its code in brackets (`MAGNETIC DOOR HOLDER (DH)`).
pub(crate) fn legend_rows(texts: &[TextItem], sheet: &str) -> Vec<LegendEntry> {
    const MAX_TEXTS: usize = 200_000;
    const MAX_ROWS: usize = 2_000;
    let flat: Vec<&TextItem> = texts
        .iter()
        .take(MAX_TEXTS)
        .filter(|t| t.rotation.abs() < 0.05 && t.height > 0.0 && t.at.is_finite() && !t.value.trim().is_empty())
        .collect();
    let mut out: Vec<LegendEntry> = Vec::new();
    for t in &flat {
        if out.len() >= MAX_ROWS {
            break;
        }
        let v = t.value.trim();
        // `… (DH)` in one text.
        if let Some(open) = v.rfind('(').filter(|_| v.ends_with(')')) {
            let code = v.get(open + 1..v.len() - 1).unwrap_or("").trim();
            let what = v.get(..open).unwrap_or("").trim();
            if code_like(code) && class_of(what).is_some() {
                out.push(LegendEntry { code: code.to_string(), meaning: what.to_string(), sheet: sheet.to_string(), at: t.at });
            }
            continue;
        }
        let short = |c: &str| code_like(c) && c.chars().count() <= rules().legend_code_chars.clamp(2, 6);
        if !short(v) {
            continue;
        }
        let h = t.height;
        let column = flat
            .iter()
            .any(|o| !std::ptr::eq(*o, *t) && code_like(o.value.trim()) && (o.at.x - t.at.x).abs() < 1.0 * h && (o.at.y - t.at.y).abs() < 6.0 * h);
        if !column {
            continue;
        }
        let end = t.at.x + 0.6 * h * v.chars().count() as f64;
        let mut row: Vec<&&TextItem> =
            flat.iter().filter(|o| o.at.x > end && o.at.x < t.at.x + 40.0 * h && (o.at.y - t.at.y).abs() <= 0.6 * h).collect();
        row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        // The row's own cells: up to the next code (another row of a legend in columns) or a gap
        // wider than a column's.
        let mut cells: Vec<&str> = Vec::new();
        let mut reach = end;
        for o in row {
            let ov = o.value.trim();
            if code_like(ov) || o.at.x > reach + 4.0 * h {
                break;
            }
            cells.push(ov);
            reach = o.at.x + 0.6 * o.height * ov.chars().count() as f64;
        }
        let what: String = cells.join(" ");
        if what.chars().count() <= 80 && class_of(&what).is_some() {
            out.push(LegendEntry { code: v.to_string(), meaning: what, sheet: sheet.to_string(), at: t.at });
        }
    }
    out
}

/// The most marks read from the schedules of one sheet.
const MAX_SCHEDULE_MARKS: usize = 4_000;

/// A mark's key: its code and number (`SD-5`, `SD5` and `SD 5` are one).
pub(crate) fn mark_key(v: &str) -> Option<String> {
    super::dampers::split_tag(v).filter(|(_, n)| !n.is_empty()).map(|(c, n)| format!("{c}-{n}"))
}

/// The marks a sheet's schedules list, each with its schedule's title (`SD-5` under `MARK` in
/// the `GRILLE, REGISTER, AND DIFFUSER SCHEDULE`): the coded marks (letters and a number) in a
/// mark heading's column, one under the next, or in its row, one after the next (a schedule
/// drawn turned); the title the nearest text naming a schedule above the heading (empty when
/// none is there). Keyed by [`mark_key`].
pub(crate) fn schedule_marks(texts: &[TextItem]) -> BTreeMap<String, String> {
    const MAX_TEXTS: usize = 200_000;
    let flat: Vec<&TextItem> = texts
        .iter()
        .take(MAX_TEXTS)
        .filter(|t| t.rotation.abs() < 0.05 && t.height > 0.0 && t.at.is_finite() && !t.value.trim().is_empty())
        .collect();
    let mut out = BTreeMap::new();
    let middle = |t: &TextItem| t.at.x + 0.3 * t.height * t.value.trim().chars().count() as f64;
    // (a column's headings: rules data, `schedules.mark_headings`)
    let headings = cadaddy_mepfix::wordrules::words("schedules.mark_headings");
    for head in flat.iter().filter(|t| headings.iter().any(|m| t.value.trim().eq_ignore_ascii_case(m))) {
        let h = head.height;
        let title = flat
            .iter()
            .filter(|o| {
                o.value.to_ascii_uppercase().contains("SCHEDULE")
                    && o.at.y > head.at.y
                    && o.at.y - head.at.y <= 15.0 * h
                    && (o.at.x - head.at.x).abs() <= 40.0 * h
            })
            .min_by(|a, b| (a.at.y - head.at.y).total_cmp(&(b.at.y - head.at.y)))
            .map_or_else(String::new, |o| o.value.trim().to_string());
        // Down its column, then along its row: the marks one after another, each within a few
        // rows (or a column's width) of the last.
        let mut column: Vec<&&TextItem> = flat
            .iter()
            .filter(|o| o.at.y < head.at.y - 0.3 * h && ((o.at.x - head.at.x).abs() < h || (middle(o) - middle(head)).abs() < 1.5 * h))
            .collect();
        column.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        let mut row: Vec<&&TextItem> = flat.iter().filter(|o| o.at.x > head.at.x + 0.3 * h && (o.at.y - head.at.y).abs() < 0.5 * h).collect();
        row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        // (texts in order, the most from one to the next, in heading heights)
        let column_next = |a: &TextItem, b: &TextItem| a.at.y - b.at.y;
        let row_next = |a: &TextItem, b: &TextItem| b.at.x - a.at.x;
        for (line, next, most) in [(column, &column_next as &dyn Fn(&TextItem, &TextItem) -> f64, 4.0), (row, &row_next, 20.0)] {
            let mut last: &TextItem = head;
            for o in line {
                if next(last, o) > most * h {
                    break;
                }
                let Some(key) = mark_key(&o.value) else { break };
                if out.len() < MAX_SCHEDULE_MARKS {
                    out.entry(key).or_insert_with(|| title.clone());
                }
                last = o;
            }
        }
    }
    out
}

/// The schedule a plan's tag (`code`, `number`) is an item of when that is another class's
/// than `class` (an `SD-5` the air device schedule lists, though the legend's `SD` is a duct
/// detector): its title, `a schedule` when it has none. A tag without its number is no mark.
pub(crate) fn of_another_schedule(code: &str, number: &str, class: &Class, scheduled: &BTreeMap<String, String>) -> Option<String> {
    of_another_schedule_by(&format!("{code}-{number}"), scheduled, &|title| class_of(title).is_some_and(|c| c.kind == class.kind))
}

/// The one rule for a numbered tag (`SD-5`) and a code's kind (readers and Validate's coverage):
/// the schedule that lists the tag as one of its rows, when that schedule is not of the kind
/// (`its_kind` says by the schedule's title; an untitled schedule is another's): its title, `a
/// schedule` when it has none. `None`: no schedule lists it, or the kind's own does; then the
/// tag is the code's kind's.
pub(crate) fn of_another_schedule_by(tag: &str, scheduled: &BTreeMap<String, String>, its_kind: &dyn Fn(&str) -> bool) -> Option<String> {
    let title = mark_key(tag).and_then(|k| scheduled.get(&k))?;
    (title.is_empty() || !its_kind(title)).then(|| if title.is_empty() { "a schedule".to_string() } else { title.clone() })
}

/// How many objects a note gives (`(2) EV CHARGING STATIONS`, `TWO SITE CAMERAS`,
/// `… STATIONS (QTY 2)`), 1 when it doesn't say; capped by the rules.
#[cfg(test)]
pub(crate) fn note_count(text: &str, class: &Class) -> u32 {
    note_count_given(text, class).unwrap_or(1)
}

/// The count a note gives for its class, `None` when it gives none (`PROVIDE POWER FOR EV
/// CHARGERS`): a note naming a class without a number says nothing of how many there are.
pub(crate) fn note_count_given(text: &str, class: &Class) -> Option<u32> {
    let r = rules();
    let cap = r.max_note_count.max(1);
    let w = words(text);
    // The class's words' first place in the note: a count is just before it.
    let at = class.words.iter().filter_map(|g| g.first()).filter_map(|first| w.iter().position(|x| x.eq_ignore_ascii_case(first))).min().unwrap_or(0);
    let lo = at.saturating_sub(5);
    let count_of =
        |x: &String| x.parse::<u32>().ok().filter(|n| (1..=cap).contains(n)).or_else(|| r.count_words.get(x.as_str()).map(|n| (*n).clamp(1, cap)));
    // A circuit's or a panel's number (`CIRCUIT 12`) is no count.
    let numbered = |i: usize| i.checked_sub(1).and_then(|p| w.get(p)).is_some_and(|p| r.number_words.iter().any(|x| x.eq_ignore_ascii_case(p)));
    let before = (lo..at).rev().filter(|i| !numbered(*i)).find_map(|i| w.get(i).and_then(count_of));
    if let Some(n) = before {
        // `ONE EXIT SIGN AT THE HEAD AND ONE AT THE FLOOR`: each `AND <count>` after it is more of it.
        let more: u32 = w.windows(2).skip(at).filter(|p| p.first().is_some_and(|x| x == "AND")).filter_map(|p| p.get(1).and_then(count_of)).sum();
        return Some(n.saturating_add(more).min(cap));
    }
    // `(QTY 2)` / `QTY: 2` anywhere.
    w.iter()
        .position(|x| x == "QTY" || x == "QUANTITY")
        .and_then(|i| w.get(i + 1))
        .and_then(|x| x.parse::<u32>().ok())
        .filter(|n| (1..=cap).contains(n))
}

/// An object a note names.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub class: &'static Class,
    pub count: u32,
    /// The count the note gives in so many words, `None` when it gives none (`count` is then 1).
    pub given: Option<u32>,
    /// What connects it (`power`), empty when the note says nothing of it.
    pub via: &'static str,
    /// The note speaks of every one there is (`ALL ROOFTOP UNITS SHALL SHUT DOWN`): a rule, not a call
    /// for new ones.
    pub all: bool,
    /// The room type it is called for in every room of (`… IN EACH GUEST SUITE`: `GUEST SUITE`),
    /// upper case; empty when the note names none.
    pub rooms: Vec<String>,
    /// The note calls for objects of the class ([`calls_for`]); false: it only says how to wire
    /// or build the ones there are, and proposes none.
    pub calls: bool,
    /// The objects the note puts it at, one at each ([`host_after`]); `None` when it names none.
    pub host: Option<Host>,
}

/// Whether a note's sentence `w` calls for objects of the class whose words start at `class_at`
/// (Q6361): a call word of the rules (`PROVIDE ONE EXIT SIGN`), a count it gives (`(2) EV
/// CHARGERS`) or an `EACH` / `EVERY` word after the class (`EXIT SIGN AT EACH STAIR DOOR`). A note
/// that only says how to circuit or build the ones there are (`CIRCUIT EXIT SIGNS TO THE NEAREST
/// LIGHTING CIRCUIT`, `EXIT SIGNS SHALL BE LED`) calls for none.
fn calls_for(w: &[String], class_at: usize, given: Option<u32>) -> bool {
    let r = rules();
    let is = |list: &[String], x: &str| list.iter().any(|a| a.eq_ignore_ascii_case(x));
    given.is_some() || w.iter().any(|x| is(&r.call_words, x)) || w.iter().skip(class_at + 1).any(|x| is(&r.each_words, x))
}

/// The objects a note names (each sentence's first) with their count and what it connects them
/// by. A note about existing or removed work names none.
pub(crate) fn note_objects(text: &str) -> Vec<Named> {
    if not_new(text) {
        return Vec::new();
    }
    let r = rules();
    let via = connection_via(text).unwrap_or("");
    let mut out: Vec<Named> = Vec::new();
    for part in text.split(['.', ';']).filter(|p| !p.trim().is_empty()).take(20) {
        let w = words(part);
        let Some(c) = class_of_words(&w) else { continue };
        if out.iter().any(|o| o.class.kind == c.kind) {
            continue;
        }
        // `ALL` right before the class's words (or its trade word: `ALL HVAC ROOFTOP UNITS`).
        let first = c.words.iter().filter_map(|g| g.first()).filter_map(|f| w.iter().position(|x| x.eq_ignore_ascii_case(f))).min().unwrap_or(0);
        let all = w.get(first.saturating_sub(2)..first).unwrap_or(&[]).iter().any(|x| r.all_words.iter().any(|a| a.eq_ignore_ascii_case(x)));
        let rooms = if all { Vec::new() } else { room_type_after(&w, first) };
        let given = note_count_given(part, c);
        let mut host = if all { None } else { host_after(&w, class_end(c, &w, first)) };
        // `IN EACH GUEST ROOM, PROVIDE A WAP OVER THE TV OUTLET`: the rooms named before it.
        if let Some(h) = host.as_mut().filter(|h| h.rooms.is_empty() && rooms.first().is_some_and(|x| !h.words.contains(x))) {
            h.rooms = rooms.clone();
        }
        // A note saying where it is put at a host in rooms of a type (`… MOUNTED OVER THE OUTLET
        // IN GUEST ROOMS`) calls for one at each host there.
        let calls = calls_for(&w, first, given) || host.as_ref().is_some_and(|h| h.placed && !h.rooms.is_empty());
        out.push(Named { class: c, count: given.unwrap_or(1), given, via: connection_via(part).unwrap_or(via), all, rooms, calls, host });
    }
    out
}

/// The room type a note's words call an object for in each of (`PROVIDE ONE RANGE IN EACH GUEST
/// SUITE`, `IN EACH GUEST SUITE PROVIDE ONE RANGE`: `GUEST SUITE`): the words after an `ALL` /
/// `EACH` word up to a stop word or the class's words, at most the rules' `room_type_words`. An
/// `ALL` right before the class's words is the class's own (`ALL ROOFTOP UNITS`), no room type.
fn room_type_after(w: &[String], class_at: usize) -> Vec<String> {
    let r = rules();
    let is = |list: &[String], x: &str| list.iter().any(|a| a.eq_ignore_ascii_case(x));
    let after = w.iter().enumerate().skip(class_at + 1).find(|(_, x)| is(&r.all_words, x)).map(|(i, _)| i);
    let before = || w.iter().enumerate().take(class_at.saturating_sub(2)).find(|(_, x)| is(&r.all_words, x)).map(|(i, _)| i);
    let Some(k) = after.or_else(before) else {
        return Vec::new();
    };
    let end = if k < class_at { class_at } else { w.len() };
    w.iter()
        .take(end)
        .skip(k + 1)
        .take_while(|x| !is(&r.room_stop_words, x) && !is(&r.all_words, x))
        .take(r.room_type_words.max(1))
        .cloned()
        .collect()
}

/// Where the class's words end in a note's words `w` (they start at `first`): past the last word
/// of the first of its word groups the note holds.
fn class_end(class: &Class, w: &[String], first: usize) -> usize {
    class
        .words
        .iter()
        .find(|g| !g.is_empty() && g.iter().all(|x| w.iter().any(|y| y.eq_ignore_ascii_case(x))))
        .and_then(|g| g.iter().filter_map(|x| w.iter().skip(first).position(|y| y.eq_ignore_ascii_case(x)).map(|p| p + first)).max())
        .map_or(first + 1, |p| p + 1)
}

/// The host a note's words put its object at, read after the class's words (they end at `from`):
/// the first host relation word (`OVER`, `ABOVE`, `NEXT TO`), the distance just before it (`12"
/// ABOVE`, `6 IN. BELOW`), then the host's words up to a stop word; after them, what tells the
/// host apart (`BEHIND THE TV`, `WITH A CARD READER`) and the rooms it is in (`IN EACH GUEST
/// ROOM`), in either order. `None` without a relation word or a host word (`MOUNTED AT 48 IN`).
pub(crate) fn host_after(w: &[String], from: usize) -> Option<Host> {
    let r = rules();
    let is = |list: &[String], x: &str| list.iter().any(|a| a.eq_ignore_ascii_case(x));
    let starts = |at: usize, phrase: &[String]| {
        !phrase.is_empty() && phrase.iter().enumerate().all(|(k, p)| w.get(at + k).is_some_and(|x| x.eq_ignore_ascii_case(p)))
    };
    let relation_at = |at: usize| r.host_relations.iter().find(|rel| starts(at, &rel.words));
    // The relation within a few words of the class's (`… POINT WILL BE MOUNTED OVER …`), in its
    // clause (`… DATA OUTLET AND A WAP ABOVE THE CEILING` is another's).
    let reach = r.host_relation_words.max(1);
    let (at, rel) = (from..w.len().min(from + reach + 1)).find_map(|i| relation_at(i).map(|rel| (i, rel)))?;
    if w.get(from..at).is_some_and(|between| between.iter().any(|x| is(&r.host_clause_words, x))) {
        return None;
    }
    let placed = w.get(..at).is_some_and(|before| before.iter().any(|x| is(&r.host_place_words, x)));
    // `12" ABOVE` (`"` is no word: `12 ABOVE`), `6 IN ABOVE`, `2 FT ABOVE`.
    let offset_in = {
        let unit = at.checked_sub(1).and_then(|i| w.get(i)).map(String::as_str);
        let (num_at, scale) = match unit {
            Some("IN" | "INCH" | "INCHES") => (at.checked_sub(2), 1.0),
            Some("FT" | "FOOT" | "FEET") => (at.checked_sub(2), 12.0),
            _ => (at.checked_sub(1), 1.0),
        };
        num_at.and_then(|i| w.get(i)).and_then(|x| x.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0 && *v <= 120.0).map(|v| v * scale)
    };
    let ends = |x: &str| is(&r.host_stop_words, x) || is(&r.host_room_words, x) || is(&r.host_qualifier_words, x);
    let filler = |x: &str| is(&r.host_filler_words, x) || x.chars().all(|c| c.is_ascii_digit());
    // The words of one phrase from `i`: up to a stop, room or qualifier word or another relation.
    let phrase = |i: usize| -> (Vec<String>, usize) {
        let mut out = Vec::new();
        let mut k = i;
        while let Some(x) = w.get(k) {
            if ends(x) || (k > i && relation_at(k).is_some()) {
                break;
            }
            if !filler(x) {
                out.push(x.clone());
            }
            k += 1;
            if out.len() >= 6 {
                break;
            }
        }
        (out, k)
    };
    let (words, mut k) = phrase(at + rel.words.len());
    if words.is_empty() || !words.iter().any(|x| x.chars().filter(char::is_ascii_alphabetic).count() >= 2) {
        return None;
    }
    // `EACH` / `ALL` before the host's words, or its last word a plural.
    let each = w.get(at + rel.words.len()..k).is_some_and(|ws| ws.iter().any(|x| is(&r.all_words, x)))
        || words.last().is_some_and(|x| x.len() > 3 && x.ends_with('S') && !x.ends_with("SS"));
    let mut host = Host { place: rel.place.clone(), relation: rel.words.join(" "), words, offset_in, placed, each, ..Host::default() };
    // What follows: the host's qualifiers and its rooms, until a stop word.
    while let Some(x) = w.get(k) {
        if is(&r.host_qualifier_words, x) || relation_at(k).is_some() {
            let skip = relation_at(k).map_or(1, |rel| rel.words.len());
            let (q, next) = phrase(k + skip);
            if !q.is_empty() && host.qualifiers.len() < 4 {
                host.qualifiers.push(q);
            }
            k = next.max(k + 1);
        } else if is(&r.host_room_words, x) {
            let room: Vec<String> = w
                .iter()
                .skip(k + 1)
                .skip_while(|x| is(&r.all_words, x) || filler(x))
                .take_while(|x| !is(&r.room_stop_words, x) && !is(&r.all_words, x) && !ends(x))
                .take(r.room_type_words.max(1))
                .cloned()
                .collect();
            if host.rooms.is_empty() {
                host.rooms = room;
            }
            k += 1;
            while w.get(k).is_some_and(|x| !ends(x) && relation_at(k).is_none()) {
                k += 1;
            }
        } else {
            break;
        }
    }
    Some(host)
}

/// Whether an element's words (`have`: its kind's and its type's, upper case) name every word of
/// a host phrase: each word in them (a plural the same), a family's words (`LOW VOLTAGE`) by any
/// of the family's.
pub(crate) fn names_host(phrase: &[String], have: &[String]) -> bool {
    if phrase.is_empty() {
        return false;
    }
    let r = rules();
    let mut rest: Vec<String> = phrase.to_vec();
    let mut families: Vec<(Vec<String>, &HostFamily)> = r.host_families.iter().map(|f| (words(&f.words), f)).filter(|(k, _)| !k.is_empty()).collect();
    families.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    for (key, fam) in &families {
        while let Some(i) = (0..rest.len()).find(|&i| rest.get(i..i + key.len()).is_some_and(|win| win == key.as_slice())) {
            if !fam.any.iter().any(|a| holds(have, a)) {
                return false;
            }
            rest.drain(i..i + key.len());
        }
    }
    rest.iter().all(|x| have.iter().any(|y| y == x || y.strip_suffix('S') == Some(x.as_str()) || x.strip_suffix('S') == Some(y.as_str())))
}

/// The rooms `class` goes in by trade practice ([`Class::place_words`]), of `rooms` (level, name,
/// outline): on `level` when one is given (any level otherwise), in their order. None when the
/// class names no room of its own.
pub(crate) fn place_rooms<T>(class: &Class, rooms: &[(String, String, T)], level: Option<&str>) -> Vec<usize> {
    let places: Vec<Vec<String>> = class.place_words.iter().map(|p| words(p)).filter(|w| !w.is_empty()).collect();
    if places.is_empty() {
        return Vec::new();
    }
    rooms
        .iter()
        .enumerate()
        .filter(|(_, (l, _, _))| level.is_none_or(|v| l.trim().eq_ignore_ascii_case(v.trim())))
        .filter(|(_, (_, n, _))| {
            let have = words(n);
            places.iter().any(|p| p.iter().all(|w| have.contains(w)))
        })
        .map(|(i, _)| i)
        .collect()
}

/// The rooms of a note's room type: each room whose name holds every word of the type that names
/// one (`GUEST SUITE` names the rooms `GUEST SUITE 1201`, `GUEST SUITES` too; `ROOM` alone names
/// none). The longest run of the type's first words that names any room is the type (`GUEST SUITE
/// DOOR`: `GUEST SUITE`). `rooms`: (level, name, outline).
pub(crate) fn rooms_of_type<T>(type_words: &[String], rooms: &[(String, String, T)]) -> Vec<usize> {
    let r = rules();
    let generic = |x: &str| r.room_generic_words.iter().any(|g| g.eq_ignore_ascii_case(x));
    let sing = |x: &str| -> String {
        let u = x.to_ascii_uppercase();
        match u.strip_suffix('S') {
            Some(b) if b.len() >= 3 && !b.ends_with('S') => b.to_string(),
            _ => u,
        }
    };
    let names: Vec<Vec<String>> = rooms.iter().map(|(_, n, _)| words(n).iter().map(|x| sing(x)).collect()).collect();
    for n in (1..=type_words.len()).rev() {
        let want: Vec<String> = type_words.iter().take(n).filter(|x| !generic(x)).map(|x| sing(x)).collect();
        if want.is_empty() {
            continue;
        }
        let hits: Vec<usize> = names.iter().enumerate().filter(|(_, have)| want.iter().all(|x| have.contains(x))).map(|(i, _)| i).collect();
        if !hits.is_empty() {
            return hits;
        }
    }
    Vec::new()
}

/// Each object read paired with the object already in the model that is it, nearest pairs first,
/// each one used once: `pairs` (distance, read, in the model) within reach; `same[j]` the place
/// object `j` stands for (the parts the build made for one object, a luminaire and its box, share
/// one: [`places`]). So a keynote calling for two where the plan already draws one adds one.
/// Returns, per object read, its pair.
pub(crate) fn pair_nearest(mut pairs: Vec<(f64, usize, usize)>, read: usize, same: &[usize]) -> Vec<Option<usize>> {
    pairs.retain(|p| p.0.is_finite());
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out: Vec<Option<usize>> = vec![None; read];
    let mut used: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    for (_, i, j) in pairs {
        let place = same.get(j).copied().unwrap_or(j);
        if used.contains(&place) {
            continue;
        }
        if let Some(slot) = out.get_mut(i).filter(|s| s.is_none()) {
            *slot = Some(j);
            used.insert(place);
        }
    }
    out
}

/// The place each object stands for: objects on one level within `reach` of each other (chained)
/// are one place, numbered by its first object. `at`: (level, point).
pub(crate) fn places(at: &[(&str, Vec2)], reach: f64) -> Vec<usize> {
    let mut out: Vec<usize> = (0..at.len()).collect();
    for i in 0..at.len().min(200_000) {
        let Some((li, pi)) = at.get(i) else { continue };
        for j in 0..i {
            let Some((lj, pj)) = at.get(j) else { continue };
            if li.eq_ignore_ascii_case(lj) && (*pi - *pj).len() <= reach {
                let root = out.get(j).copied().unwrap_or(j);
                if let Some(o) = out.get_mut(i) {
                    *o = root;
                }
                break;
            }
            if j >= 5_000 {
                break;
            }
        }
    }
    out
}

/// Whether a sheet's texts show duct detector remote test stations (the rules' words).
pub(crate) fn shows_remote_tests(texts: &[String]) -> bool {
    let r = rules();
    texts.iter().any(|t| {
        let w = words(t);
        r.remote_test_words.iter().any(|g| !g.is_empty() && g.iter().all(|x| holds(&w, x)))
    })
}

/// How an object was read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum How {
    /// A code tag on a plan.
    #[default]
    Tag,
    /// A keynote marker on a plan.
    Keynote,
    /// A note naming it, its location not drawn.
    Note,
    /// A note calling for it in every room of a type (`IN EACH GUEST SUITE`): one in each such
    /// room, its place in the room not drawn.
    Rooms,
    /// A note putting it at each object of a kind (`MOUNTED OVER THE LOW VOLTAGE OUTLET IN EACH
    /// GUEST ROOM`): one at each such object the model has, where it stands.
    Host,
}

impl How {
    pub(crate) fn label(self) -> &'static str {
        match self {
            How::Tag => "tag",
            How::Keynote => key::KEYNOTE,
            How::Note => "note",
            How::Rooms => "note_rooms",
            How::Host => "note_host",
        }
    }
}

/// An object read off the documents, put on its level's plan.
#[derive(Clone, Debug, Default)]
pub(crate) struct Found {
    pub kind: String,
    pub how: How,
    pub sheet: String,
    /// Read on an enlarged plan (its position wins over a floor plan's).
    pub enlarged: bool,
    pub level: String,
    /// The tag's code (`SD`), else empty.
    pub code: String,
    pub number: String,
    /// The documents' words for it (`DUCT MOUNTED SMOKE DETECTOR`).
    pub meaning: String,
    /// Where its kind came from (`M-001 abbreviations: SD = …`).
    pub source: String,
    /// Where it is on the plan (plan units).
    pub at: Vec2,
    /// The keynote it was read from or the one beside its tag (number, text).
    pub keynote: Option<(String, String)>,
    /// What connects it, from its note (`power`), with the note.
    pub via: String,
    pub via_source: String,
    /// The other sheets showing the same object (one count).
    pub also: Vec<String>,
    /// Its type mark, from the object the model already has beside it that the same keynote
    /// describes (the schedule's exit sign type); empty when nothing gives one.
    pub type_mark: String,
    /// The typical room's view whose keynote marker it was read at (`E-7 ENLARGED STUDIO`): it is
    /// laid into every room of the view's type, one a room; empty otherwise.
    pub typical: String,
    /// The room it was laid into (its number, else its name), for a typical room's object.
    pub room: String,
    /// The object it is set at ([`How::Host`]): what it is (`low voltage outlet TV (1A2B)`).
    pub host: String,
    /// Its bottom above its floor (feet) where its host gives it, else its class's mounting.
    pub bottom_ft: Option<f64>,
    /// Its connection is its host's (a wireless access point over a data outlet).
    pub host_connects: bool,
}

/// How many of `class` one load calculation line counts (`RANGE CONNECTION (2,400VA/SUITE):
/// 153.60 KVA`: 64): a line whose label names the class and a load per unit (`<n>VA/<unit>`, `<n>
/// VA PER <unit>`, a unit the rules' `per_unit_words` name), its total its first number (kVA where
/// its text says so): the total over the per-unit load, when that is a whole number. None
/// otherwise.
pub(crate) fn per_unit_count(label: &str, text: &str, values: &[f64], class: &Class) -> Option<u32> {
    let r = rules();
    if class_of(label).is_none_or(|c| c.kind != class.kind) {
        return None;
    }
    // (`2,400VA` is one number)
    let w = words(&label.replace(',', ""));
    let unit = |x: Option<&String>| x.is_some_and(|u| r.per_unit_words.iter().any(|p| p.eq_ignore_ascii_case(u)));
    let is = |i: usize, v: &str| w.get(i).is_some_and(|x| x == v);
    let per = w.iter().enumerate().find_map(|(i, x)| {
        // `2400VA/SUITE`, `2400 VA PER SUITE`
        let (n, next) = match x.strip_suffix("VA") {
            Some(n) if !n.is_empty() => (n, i + 1),
            _ if is(i + 1, "VA") => (x.as_str(), i + 2),
            _ => return None,
        };
        let va = n.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)?;
        let after = if is(next, "PER") { w.get(next + 1) } else { w.get(next) };
        unit(after).then_some(va)
    })?;
    let first = values.first().copied().filter(|v| v.is_finite() && *v > 0.0)?;
    let total = if words(text).iter().any(|x| x == "KVA") { first * 1000.0 } else { first };
    let n = total / per;
    let whole = n.round();
    // (A total printed to its last digit or two: within a twentieth of a unit.)
    ((n - whole).abs() <= 0.05 && (1.0..=100_000.0).contains(&whole)).then_some(whole as u32)
}

/// One object per place: the same kind on the same level within `reach` (plan units), read on
/// another sheet, is one, the enlarged plan's position kept, the other sheets listed in `also`.
pub(crate) fn dedupe(mut found: Vec<Found>, reach: f64) -> Vec<Found> {
    // Enlarged plans first, so their positions are the ones kept.
    found.sort_by_key(|f| !f.enlarged);
    let mut out: Vec<Found> = Vec::new();
    for f in found {
        // Two marks of one sheet are two objects (a keynote's one at the head and one at the floor).
        let same =
            out.iter_mut().find(|o| o.kind == f.kind && o.level == f.level && o.how == f.how && o.sheet != f.sheet && (o.at - f.at).len() <= reach);
        match same {
            Some(o) => {
                if o.sheet != f.sheet && !o.also.contains(&f.sheet) {
                    o.also.push(f.sheet);
                }
            }
            None => out.push(f),
        }
    }
    out
}

/// The nearest point of a polyline to `p` within `reach`: (segment, point, distance).
pub(crate) fn nearest_on_run(points: &[Vec2], p: Vec2, reach: f64) -> Option<(usize, Vec2, f64)> {
    points
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| {
            let (a, b) = (*w.first()?, *w.get(1)?);
            let ab = b - a;
            let l2 = ab.dot(ab);
            let t = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let q = a + ab * t;
            let d = (p - q).len();
            (d.is_finite() && d <= reach).then_some((i, q, d))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 2.0, rotation: 0.0 }
    }

    /// The legend rows of a sheet as the build reads them: abbreviations (the code abbreviating
    /// its meaning) and device legend rows (any words, a column of codes), with the sheet's
    /// discipline.
    fn rows_of(discipline: &str, sheet: &str, texts: &[TextItem]) -> Vec<(String, LegendEntry)> {
        super::super::dampers::legend(texts, sheet).into_iter().chain(legend_rows(texts, sheet)).map(|e| (discipline.to_string(), e)).collect()
    }

    #[test]
    fn device_legend_rows_need_no_abbreviation_and_any_column_order_reads() {
        // A fire alarm device legend: code, quantity, description (the description doesn't
        // abbreviate the code), in a column; a row of another kind of thing; a bracketed code.
        let fa = vec![
            t("DH", 0.0, 100.0),
            t("7", 8.0, 100.0),
            t("ELECTROMAGNETIC DOOR HOLDER, FLUSH, 24V", 14.0, 100.0),
            t("QS", 0.0, 96.0),
            t("2", 8.0, 96.0),
            t("SPEAKER STROBE, CEILING", 14.0, 96.0),
            t("MAGNETIC DOOR HOLDER (MH)", 0.0, 80.0),
            t("KNOX BOX (QK)", 0.0, 76.0),
        ];
        let rows = legend_rows(&fa, "FA-001");
        let got: Vec<(&str, &str)> = rows.iter().map(|e| (e.code.as_str(), e.meaning.as_str())).collect();
        assert_eq!(got, [("DH", "7 ELECTROMAGNETIC DOOR HOLDER, FLUSH, 24V"), ("MH", "MAGNETIC DOOR HOLDER"), ("QK", "KNOX BOX")], "{rows:?}");
        // A lone code beside words on a plan (no column) is no legend row.
        assert!(legend_rows(&[t("DH", 0.0, 0.0), t("DOOR HOLDER", 6.0, 0.0)], "E-101").is_empty());
        // Codes right of their words: the reader reads to the right only, so none.
        assert!(legend_rows(&[t("DOOR HOLDER", 0.0, 10.0), t("DH", 30.0, 10.0), t("QS", 30.0, 6.0)], "FA-002").is_empty());
    }

    #[test]
    fn tags_on_a_plan_become_objects_of_their_legends_class_on_their_trades_sheets() {
        // The mechanical abbreviations (another sheet) define SD as a duct detector and FSD as a
        // damper (the dampers step's); the plan tags SD twice (one with a bent leader), FSD once.
        let legend = vec![
            t("FSD", 0.0, 100.0),
            t("FIRE/SMOKE DAMPER", 12.0, 100.0),
            t("SD", 0.0, 96.0),
            t("DUCT MOUNTED SMOKE DETECTOR", 12.0, 96.0),
            t("VD", 0.0, 92.0),
            t("VOLUME DAMPER", 12.0, 92.0),
        ];
        let mut rows = rows_of("M", "M-001", &legend);
        // The electrical legend calls SD a smoke detector: not on a mechanical plan.
        rows.extend(rows_of("E", "E-001", &[t("SD", 0.0, 50.0), t("SMOKE DETECTOR", 12.0, 50.0), t("HS", 0.0, 46.0), t("HORN STROBE", 12.0, 46.0)]));
        let plan = vec![t("SD", 500.0, 500.0), t("SD-2", 700.0, 520.0), t("FSD", 900.0, 500.0), t("ROOM 901", 600.0, 600.0)];
        // SD-2's leader: out of its tag, bent once, to the duct.
        let segs = vec![(Vec2::new(705.0, 519.0), Vec2::new(720.0, 500.0)), (Vec2::new(720.0, 500.0), Vec2::new(740.0, 480.0))];
        let known = |c: &str| meaning(c, "M-101", "M", &rows).and_then(|e| class_of(&e.meaning)).is_some_and(|k| tagged_on(k, "M"));
        let tags = super::super::dampers::tags(&plan, &segs, &[], &[], &known);
        let got: Vec<(String, String)> = tags.iter().map(|g| (g.code.clone(), g.number.clone())).collect();
        assert_eq!(got, [("SD".to_string(), String::new()), ("SD".to_string(), "2".to_string())], "{tags:?}");
        let to = tags.get(1).and_then(|g| g.points_to).expect("its leader's end");
        assert!((to - Vec2::new(740.0, 480.0)).len() < 1e-6, "{to:?}");
        let e = meaning("SD", "M-101", "M", &rows).expect("SD");
        assert_eq!(class_of(&e.meaning).map(|c| c.kind.as_str()), Some("duct_smoke_detector"));
        // On an electrical plan SD is the electrical legend's smoke detector: none of ours.
        assert_eq!(meaning("SD", "E-101", "E", &rows).map(|e| e.meaning.as_str()), Some("SMOKE DETECTOR"));
        assert!(meaning("SD", "E-101", "E", &rows).and_then(|e| class_of(&e.meaning)).is_none());
    }

    #[test]
    fn a_tag_a_schedule_lists_is_that_schedules_item_not_the_legend_codes_class() {
        // The abbreviations call SD a duct detector (its symbol, no number); the air device
        // schedule lists SD-5 and SD-6 under MARK (a column), an equipment schedule drawn turned
        // lists its units along the MARK row, and a detector schedule lists its own SD-7.
        let sheet = vec![
            t("AIR OUTLET AND INLET SCHEDULE", 0.0, 220.0),
            t("MARK", 2.0, 212.0),
            t("SD-5", 2.0, 207.0),
            t("SD-6", 2.0, 202.0),
            t("RG-4", 2.0, 197.0),
            t("NOTES: SEE PLANS", 2.0, 150.0),
            t("UNIT SCHEDULE", 100.0, 220.0),
            t("MARK", 100.0, 212.0),
            t("CU-8", 130.0, 212.0),
            t("CU-9", 160.0, 212.0),
            t("DUCT SMOKE DETECTOR SCHEDULE", 300.0, 220.0),
            t("TAG", 300.0, 212.0),
            t("SD-7", 300.0, 207.0),
        ];
        let marks = schedule_marks(&sheet);
        let keys: Vec<&str> = marks.keys().map(String::as_str).collect();
        assert_eq!(keys, ["CU-8", "CU-9", "RG-4", "SD-5", "SD-6", "SD-7"], "{marks:?}");
        assert_eq!(marks.get("SD-6").map(String::as_str), Some("AIR OUTLET AND INLET SCHEDULE"));
        assert_eq!(mark_key("SD 6").as_deref(), Some("SD-6"));
        let detector = class_by_kind("duct_smoke_detector").expect("rules data");
        // A plan's SD-6 is the air outlet schedule's diffuser: no detector. SD-7 is a detector
        // (its own schedule's); SD-4 (no schedule lists it) and a bare SD are the legend's.
        assert_eq!(of_another_schedule("SD", "6", detector, &marks).as_deref(), Some("AIR OUTLET AND INLET SCHEDULE"));
        assert_eq!(of_another_schedule("SD", "7", detector, &marks), None);
        assert_eq!(of_another_schedule("SD", "4", detector, &marks), None);
        assert_eq!(of_another_schedule("SD", "", detector, &marks), None);
    }

    #[test]
    fn keynote_markers_give_their_notes_objects_and_counts() {
        let h = 9.0;
        let k = |x: f64, y: f64, v: &str| TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 };
        let texts = vec![
            k(1000.0, 1000.0, "ELECTRICAL KEYNOTES:"),
            k(1000.0, 970.0, "1."),
            k(1020.0, 970.0, "PROVIDE ONE EXIT SIGN AT THE HEAD AND ONE AT THE FLOOR."),
            k(1000.0, 958.0, "2."),
            k(1020.0, 958.0, "PROVIDE CEILING OCCUPANCY SENSOR FOR THE CORRIDOR LIGHTING."),
            k(1000.0, 946.0, "3."),
            k(1020.0, 946.0, "EXISTING EXIT SIGN TO REMAIN."),
            k(1000.0, 934.0, "4."),
            k(1020.0, 934.0, "INTERLOCK ALL ROOFTOP UNITS WITH THE ALARM SYSTEM."),
            // The plan's markers, each alone in its box.
            k(200.0, 200.0, "1"),
            k(400.0, 300.0, "2"),
            k(600.0, 300.0, "3"),
        ];
        let box_round = |x: f64, y: f64| {
            let (x0, y0, x1, y1) = (x - 6.0, y - 5.0, x + 12.0, y + 14.0);
            vec![
                (Vec2::new(x0, y1), Vec2::new(x1, y1)),
                (Vec2::new(x0, y0), Vec2::new(x1, y0)),
                (Vec2::new(x0, y0), Vec2::new(x0, y1)),
                (Vec2::new(x1, y0), Vec2::new(x1, y1)),
            ]
        };
        let mut segs = box_round(200.0, 200.0);
        segs.extend(box_round(400.0, 300.0));
        segs.extend(box_round(600.0, 300.0));
        let list = super::super::keynotes::lists(&texts).remove(0);
        let markers = super::super::keynotes::tags(&texts, &segs, &[], &[], &[], &list);
        let mut objects: Vec<(String, String, u32)> = Vec::new();
        for (num, _) in &markers {
            let Some(n) = list.notes.iter().find(|n| n.number == *num) else { continue };
            if let Some(x) = note_objects(&n.text).into_iter().find(|x| !x.all && tagged_on(x.class, "E")) {
                objects.push((num.clone(), x.class.kind.clone(), x.count));
            }
        }
        objects.sort();
        assert_eq!(objects, [("1".to_string(), "exit_sign".to_string(), 2), ("2".to_string(), "occupancy_sensor".to_string(), 1)], "{markers:?}");
        // The rule over all rooftop units calls for none.
        assert!(list.notes.iter().filter(|n| n.number == "4").flat_map(|n| note_objects(&n.text)).all(|x| x.all));
    }

    #[test]
    fn classes_are_read_by_their_words() {
        assert_eq!(class_of("DUCT MOUNTED SMOKE DETECTOR").map(|c| c.kind.as_str()), Some("duct_smoke_detector"));
        assert_eq!(class_of("SMOKE DAMPER"), None);
        assert_eq!(class_of("Electromagnetic door holder, flush").map(|c| c.kind.as_str()), Some("door_holder"));
        assert_eq!(class_of("PROVIDE DUAL-TECHNOLOGY OCCUPANCY SENSOR").map(|c| c.kind.as_str()), Some("occupancy_sensor"));
        assert_eq!(class_of("BACK DRAFT DAMPER AT FAN DISCHARGE").map(|c| c.kind.as_str()), Some("backdraft_damper"));
        // A range hood or a mounting range is no range.
        assert_eq!(class_of("RANGE HOOD"), None);
        assert_eq!(class_of("MOUNTING HEIGHT RANGE 48 AFF"), None);
        assert_eq!(class_of("FIRE EXTINGUISHER CABINET"), None);
        assert!(rules().classes.iter().all(|c| !c.kind.is_empty() && !c.source.is_empty() && !c.words.is_empty()));
        // The fire alarm control panel is no annunciator (the panels step's).
        assert_eq!(class_of("FIRE ANNUNCIATOR CONTROL PANEL"), None);
        assert_eq!(class_of("REMOTE ANNUNCIATOR PANEL").map(|c| c.kind.as_str()), Some("fire_alarm_annunciator"));
        // A keynote's class and another tag's meaning: the same noun.
        let rated = class_by_kind("rated_damper").unwrap();
        assert!(same_noun(rated, "FIRE/SMOKE DAMPER") && same_noun(rated, "FIRE DAMPERS") && !same_noun(rated, "DUCT DETECTOR"));
    }

    #[test]
    fn a_note_gives_its_objects_their_count_and_connection() {
        let one = |t: &str| note_objects(t).into_iter().next().map(|n| (n.class.kind.clone(), n.count, n.via, n.all));
        let got = note_objects("PROVIDE (2) 50A CIRCUITS FOR EV CHARGING STATIONS. ROUTE TO PANEL QX.");
        assert_eq!(got.len(), 1);
        assert_eq!(
            one("PROVIDE (2) 50A CIRCUITS FOR EV CHARGING STATIONS. ROUTE TO PANEL QX."),
            Some(("ev_charging_station".into(), 2, "power", false))
        );
        assert_eq!(one("PROVIDE POWER FOR TWO SITE CAMERAS ON THE POLE"), Some(("site_camera".into(), 2, "power", false)));
        assert_eq!(one("CONNECT ROOF TOP UNIT TO FIRE ALARM FOR SHUTDOWN"), Some(("rooftop_unit".into(), 1, "fire_alarm", false)));
        // A rule over every one there is calls for none.
        assert_eq!(one("INTERLOCK ALL ROOFTOP UNITS WITH THE FIRE ALARM"), Some(("rooftop_unit".into(), 1, "fire_alarm", true)));
        assert!(note_objects("EXISTING SUMP PUMP TO REMAIN, RECONNECT").is_empty());
        assert_eq!(one("SUMP PUMP (QTY 3): 120V CONNECTION").map(|n| n.1), Some(3));
        // One here and one there: two.
        assert_eq!(one("PROVIDE ONE EXIT SIGN AT THE HEAD AND ONE AT THE FLOOR").map(|n| n.1), Some(2));
        // Q6361: a note calls for objects with a call word, a count or an `EACH` after them; one
        // saying how to circuit or build the ones there are calls for none.
        let calls = |t: &str| note_objects(t).into_iter().next().map(|n| (n.class.kind.clone(), n.calls));
        for t in ["CIRCUIT EXIT SIGNS TO THE LOCAL LIGHTING CIRCUIT AHEAD OF ANY SWITCH.", "EXIT SIGNS SHALL BE LED WITH BATTERY BACKUP."] {
            assert_eq!(calls(t), Some(("exit_sign".into(), false)), "{t}");
        }
        for t in ["PROVIDE EXIT SIGN ABOVE THE DOOR.", "EXIT SIGN AT EACH STAIR DOOR.", "TWO EXIT SIGNS IN THE CORRIDOR.", "INSTALL A NEW EXIT SIGN."]
        {
            assert_eq!(calls(t), Some(("exit_sign".into(), true)), "{t}");
        }
        assert_eq!(calls("SUMP PUMP (QTY 3): 120V CONNECTION"), Some(("sump_pump".into(), true)));
        // A bare number far from the words is no count.
        assert_eq!(note_count("CIRCUIT 12 TO PANEL; PROVIDE SUMP PUMP CONNECTION", class_by_kind("sump_pump").unwrap()), 1);
        // A count said in words or figures is given; none said is none given (counted as 1, the
        // plans' count governs) (fix-note-proposal-beside-drawn-devices).
        let given = |t: &str| note_objects(t).into_iter().next().map(|n| (n.class.kind.clone(), n.given));
        assert_eq!(given("PROVIDE POWER FOR ELECTRIC VEHICLE CHARGERS."), Some(("ev_charging_station".into(), None)));
        assert_eq!(given("PROVIDE (5) EV CHARGERS"), Some(("ev_charging_station".into(), Some(5))));
        assert_eq!(given("PROVIDE POWER FOR TWO SITE CAMERAS ON THE POLE"), Some(("site_camera".into(), Some(2))));
        assert_eq!(given("SUMP PUMP (QTY 3): 120V CONNECTION").and_then(|g| g.1), Some(3));
        // The site plan's charger is the class's; a stub-up run naming it is no object of it.
        let ev = class_by_kind("ev_charging_station").unwrap();
        assert!(is_class(ev, "ev_charger", ""));
        assert!(is_run_kind("conduit") && is_run_kind("Pipe") && !is_run_kind("equipment"));
    }

    #[test]
    fn a_code_reads_its_own_sheet_then_its_trade_then_the_general_sheets() {
        let row = |d: &str, sheet: &str, code: &str, meaning: &str| {
            (d.to_string(), LegendEntry { code: code.into(), meaning: meaning.into(), sheet: sheet.into(), at: Vec2::ZERO })
        };
        let rows = vec![
            row("E", "E-001", "SD", "SMOKE DETECTOR"),
            row("M", "M-001", "SD", "DUCT MOUNTED SMOKE DETECTOR"),
            row("G", "G-001", "KB", "KNOX BOX"),
            row("M", "M-102", "SD", "SUPPLY DIFFUSER"),
            row("P", "P-001", "SP", "SUMP PUMP"),
            row("FA", "FA-001", "DH", "MAGNETIC DOOR HOLDER"),
        ];
        assert_eq!(meaning("SD", "M-101", "M", &rows).map(|e| e.meaning.as_str()), Some("DUCT MOUNTED SMOKE DETECTOR"));
        assert_eq!(meaning("SD", "E-101", "E", &rows).map(|e| e.meaning.as_str()), Some("SMOKE DETECTOR"));
        assert_eq!(meaning("SD", "M-102", "M", &rows).map(|e| e.meaning.as_str()), Some("SUPPLY DIFFUSER"));
        assert_eq!(meaning("KB", "C-101", "C", &rows).map(|e| e.meaning.as_str()), Some("KNOX BOX"));
        assert!(meaning("QQ", "M-101", "M", &rows).is_none());
        // Another trade's legend gives no meaning; a related trade's does.
        assert!(meaning("SP", "G-101", "G", &rows).is_none());
        assert_eq!(meaning("DH", "E-101", "E", &rows).map(|e| e.meaning.as_str()), Some("MAGNETIC DOOR HOLDER"));
        let class = |k: &str| class_by_kind(k).unwrap();
        assert!(tagged_on(class("door_holder"), "E") && tagged_on(class("door_holder"), "G") && !tagged_on(class("door_holder"), "M"));
        assert!(tagged_on(class("wall_hydrant"), "P") && !tagged_on(class("wall_hydrant"), "E") && !tagged_on(class("wall_hydrant"), "G"));
        assert!(tagged_on(class("knox_box"), "G"));
    }

    #[test]
    fn the_same_object_on_two_sheets_counts_once_at_the_enlarged_plans_place() {
        let f = |sheet: &str, enlarged: bool, x: f64| Found {
            kind: "duct_smoke_detector".into(),
            sheet: sheet.into(),
            enlarged,
            level: "Level 1".into(),
            at: Vec2::new(x, 0.0),
            ..Found::default()
        };
        let got = dedupe(vec![f("M-101", false, 10.0), f("M-501", true, 12.0), f("M-101", false, 100.0), f("M-501", true, 13.0)], 36.0);
        assert_eq!(got.len(), 3, "two marks of one sheet stay two: {got:?}");
        assert_eq!(got[0].sheet, "M-501");
        assert_eq!(got[0].also, vec!["M-101".to_string()]);
    }

    #[test]
    fn a_point_snaps_to_the_nearest_run_in_reach() {
        let run = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)];
        let (seg, q, d) = nearest_on_run(&run, Vec2::new(50.0, 10.0), 48.0).unwrap();
        assert_eq!(seg, 0);
        assert!((q.x - 50.0).abs() < 1e-9 && q.y.abs() < 1e-9 && (d - 10.0).abs() < 1e-9);
        assert_eq!(nearest_on_run(&run, Vec2::new(60.0, 60.0), 48.0).map(|n| n.0), Some(1));
        assert!(nearest_on_run(&run, Vec2::new(-80.0, 80.0), 48.0).is_none());
        assert!(nearest_on_run(&[], Vec2::ZERO, 48.0).is_none());
    }

    #[test]
    fn a_note_calling_for_a_class_in_each_room_of_a_type_names_those_rooms() {
        // Made-up rooms, (level, name, outline): two suites of the type (one named in the plural
        // form), a corridor and a storage room whose name shares one word.
        let rooms: Vec<(String, String, ())> = ["GUEST SUITE 1201", "CORRIDOR 1200", "GUEST SUITES 1202", "SUITE STORAGE 1203", "OFFICE 1101"]
            .iter()
            .map(|n| ("Level 2".to_string(), n.to_string(), ()))
            .collect();
        // Either order, any count words, the type's extra words (`DOOR`) ignored.
        for text in [
            "PROVIDE ONE MAGNETIC DOOR HOLDER AT EACH GUEST SUITE DOOR.",
            "IN ALL GUEST SUITES, PROVIDE A DOOR HOLDER CONNECTED TO THE FIRE ALARM SYSTEM.",
            "Door holder in every guest suite; see riser.",
        ] {
            let named = note_objects(text);
            let n = named.iter().find(|x| x.class.kind == "door_holder").unwrap_or_else(|| panic!("{text}: {named:?}"));
            assert!(!n.all, "{text}: a room type, not every door holder there is");
            assert_eq!(rooms_of_type(&n.rooms, &rooms), vec![0, 2], "{text}: {:?}", n.rooms);
        }
        // `ALL` before the class's own words is a rule over every one there is; a type no room
        // has, or a type of generic words only, names no rooms.
        let all = note_objects("ALL MAGNETIC DOOR HOLDER UNITS SHALL RELEASE ON ALARM.");
        assert!(all.first().is_some_and(|n| n.all && n.rooms.is_empty()), "{all:?}");
        let none = note_objects("PROVIDE A DOOR HOLDER AT EACH STAIR DOOR.");
        assert!(rooms_of_type(&none[0].rooms, &rooms).is_empty(), "{none:?}");
        let generic = note_objects("PROVIDE A DOOR HOLDER IN EACH ROOM.");
        assert!(rooms_of_type(&generic[0].rooms, &rooms).is_empty(), "{generic:?}");
        // A note with no room type keeps none (a plain call: its count, proposed where no plan
        // draws it).
        assert!(note_objects("PROVIDE POWER FOR TWO EV CHARGING STATIONS.")[0].rooms.is_empty());
    }

    #[test]
    fn an_object_the_model_already_has_is_one_of_a_keynotes_count() {
        let class = |k: &str| class_by_kind(k).unwrap();
        // A keynote calling for two exit signs (`ONE … AND ONE …`) at a marker beside an exit sign
        // the plan already draws: one pair, one left to add. Each object in the model is used once,
        // the nearest pairs first.
        assert_eq!(note_count("PROVIDE ONE EXIT SIGN AT THE HEAD AND ONE AT THE FLOOR.", class("exit_sign")), 2);
        let there = pair_nearest(vec![(1.5, 0, 0), (1.6, 1, 0)], 2, &[0]);
        assert_eq!(there, vec![Some(0), None]);
        // The drawn sign and the box the build made for it are one place: still one pair.
        let at = [("Level 2", Vec2::new(100.0, 50.0)), ("Level 2", Vec2::new(101.0, 50.5)), ("Level 3", Vec2::new(100.0, 50.0))];
        let same = places(&at, 36.0);
        assert_eq!(same, vec![0, 0, 2], "another level's is another place");
        assert_eq!(pair_nearest(vec![(1.5, 0, 0), (1.6, 1, 1)], 2, &same), vec![Some(0), None]);
        // Two markers, one drawn sign between them nearer the second: the second's.
        assert_eq!(pair_nearest(vec![(4.0, 0, 0), (2.0, 1, 0), (9.0, 1, 1)], 2, &[0, 1]), vec![None, Some(0)]);
        // Hostile distances are no pair; nothing to pair is all new; a place list too short is
        // each object its own place.
        assert_eq!(pair_nearest(vec![(f64::NAN, 0, 0), (f64::INFINITY, 1, 0)], 2, &[0]), vec![None, None]);
        assert_eq!(pair_nearest(vec![(1.0, 5, 0)], 1, &[]), vec![None]);
        assert_eq!(pair_nearest(vec![(1.0, 0, 3), (1.0, 1, 4)], 2, &[]), vec![Some(3), Some(4)]);
        assert!(places(&[], 1.0).is_empty());
        // An exit sign luminaire is the class by its schedule row's words, whatever its kind.
        assert!(is_class(class("exit_sign"), "light_fixture", "X1 EDGE-LIT EXIT SIGN, UNIVERSAL MOUNT"));
        assert!(!is_class(class("exit_sign"), "light_fixture", "A 2X4 RECESSED TROFFER"));
    }

    /// Q6547: a load calculation's per-unit line counts the units that have the class's object.
    #[test]
    fn a_load_calculations_per_unit_line_counts_the_units() {
        let range = class_by_kind("range").unwrap();
        let count = |label: &str, text: &str, values: &[f64]| per_unit_count(label, text, values, range);
        assert_eq!(count("RANGE CONNECTION (2,400VA/SUITE):", "153.60 KVA", &[153.6]), Some(64));
        assert_eq!(count("RANGES (8000 VA PER UNIT)", "96,000", &[96_000.0]), Some(12));
        assert_eq!(count("COOKTOP 3500VA/APARTMENT", "17.5 kVA", &[17.5]), Some(5));
        // Not a count: another class's line, no unit after the load, no whole number, no total,
        // hostile numbers.
        assert_eq!(count("MICROWAVE RECEPTACLE (1,200VA/SUITE):", "76.80 KVA", &[76.8]), None);
        assert_eq!(count("RANGE CONNECTION 2,400VA", "153.60 KVA", &[153.6]), None);
        assert_eq!(count("RANGE CONNECTION (2,400VA/SUITE):", "100.00 KVA", &[100.0]), None);
        assert_eq!(count("RANGE CONNECTION (2,400VA/SUITE):", "", &[]), None);
        assert_eq!(count("RANGE CONNECTION (2,400VA/SUITE):", "KVA", &[f64::NAN]), None);
        assert_eq!(count("RANGE CONNECTION (0VA/SUITE):", "KVA", &[10.0]), None);
        assert_eq!(count("RANGE HOOD (300VA/SUITE):", "KVA", &[3.0]), None, "a hood is no range");
    }

    /// fix-note-device-per-instance: a note placing its class's object at each host of a kind
    /// reads the host, what tells it apart, the rooms and the distance; one only naming how its
    /// object is mounted, or a host in another clause, has none.
    #[test]
    fn a_note_putting_an_object_at_each_host_reads_the_host() {
        let first = |t: &str| note_objects(t).into_iter().next().unwrap_or_else(|| panic!("no class in {t}"));
        let w = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let n = first("WIRELESS ACCESS POINT MOUNTED OVER THE LOW VOLTAGE OUTLET BEHIND THE TV IN EACH GUEST ROOM.");
        assert_eq!(n.class.kind, "wireless_access_point");
        assert!(n.calls);
        let h = n.host.unwrap_or_else(|| panic!("no host"));
        assert_eq!((h.place.as_str(), h.relation.as_str(), h.offset_in, h.each), ("on", "OVER", None, false));
        assert_eq!(
            (h.words.clone(), h.qualifiers.clone(), h.rooms.clone()),
            (w(&["LOW", "VOLTAGE", "OUTLET"]), vec![w(&["TV"])], w(&["GUEST", "ROOM"]))
        );
        // No call word and no EACH: where it is mounted in rooms of a type calls for one at each.
        let n = first("THE WIRELESS ACCESS POINT WILL BE MOUNTED OVER THE SINGLE GANG LOW VOLTAGE OUTLET IN GUEST ROOMS BEHIND THE TV LOCATION.");
        assert!(n.calls);
        let h = n.host.unwrap_or_else(|| panic!("no host"));
        assert_eq!(
            (h.words.clone(), h.qualifiers.clone(), h.rooms.clone()),
            (w(&["LOW", "VOLTAGE", "OUTLET"]), vec![w(&["TV"])], w(&["GUEST", "ROOMS"]))
        );
        // EACH before the host is no room type; a distance before the relation is its offset.
        let n = first("PROVIDE A DOOR-AJAR JUNCTION BOX 6\" ABOVE EACH DOOR WITH A CARD READER.");
        assert_eq!(n.class.kind, "door_ajar_box");
        let h = n.host.unwrap_or_else(|| panic!("no host"));
        assert_eq!((h.place.as_str(), h.offset_in, h.each), ("above", Some(6.0), true));
        assert_eq!((h.words.clone(), h.qualifiers.clone(), h.rooms.clone()), (w(&["DOOR"]), vec![w(&["CARD", "READER"])], Vec::<String>::new()));
        assert_eq!(first("PROVIDE A DOOR AJAR BOX 2 FT BELOW EACH CARD READER.").host.and_then(|h| h.offset_in), Some(24.0));
        // The rooms named before the class.
        let h = first("IN EACH GUEST SUITE PROVIDE A WIRELESS ACCESS POINT OVER THE TV OUTLET.").host.unwrap_or_else(|| panic!("no host"));
        assert_eq!((h.words.clone(), h.rooms.clone()), (w(&["TV", "OUTLET"]), w(&["GUEST", "SUITE"])));
        // No host: a mounting, a height, a relation in another clause.
        for t in [
            "ALL WIRELESS ACCESS POINTS SHALL BE CEILING MOUNTED.",
            "WIRELESS ACCESS POINT MOUNTED AT 48 IN.",
            "PROVIDE WIRELESS ACCESS POINT AND CONNECT TO THE SWITCH LOCATED ABOVE THE CEILING.",
        ] {
            assert_eq!(first(t).host, None, "{t}");
        }
        // Mounted over the outlet, without rooms or a call: how it is mounted, no call.
        let n = first("WIRELESS ACCESS POINTS SHALL BE MOUNTED OVER THE DATA OUTLET.");
        assert!(n.host.is_some() && !n.calls);
        // One host (a keynote's, the outlet at its marker), or every one of a kind.
        let h = first("PROVIDE DUAL DATA OUTLET WITH WIRELESS ACCESS POINT MOUNTED OVER OUTLET (REQUIRES 2\" CLEARANCE AROUND OUTLET).").host;
        assert_eq!(h.map(|h| (h.words, h.each)), Some((w(&["OUTLET"]), false)));
        assert_eq!(first("PROVIDE A WAP ABOVE THE CORRIDOR DATA OUTLETS.").host.map(|h| h.each), Some(true));
    }

    #[test]
    fn a_host_phrase_names_an_element_by_its_words_and_their_families() {
        let have = |t: &str| words(t);
        let lv = words("LOW VOLTAGE OUTLET");
        assert!(names_host(&lv, &have("low voltage outlet TV")));
        assert!(names_host(&lv, &have("data outlet DATA_OUTLET")), "a data outlet is a low voltage outlet");
        assert!(names_host(&lv, &have("telephone outlets")));
        assert!(!names_host(&lv, &have("receptacle duplex receptacle")));
        assert!(!names_host(&lv, &have("low voltage junction box")), "no outlet");
        assert!(names_host(&words("TV"), &have("low voltage outlet TV")));
        assert!(names_host(&words("TELEVISION"), &have("catv outlet")));
        assert!(!names_host(&words("TV"), &have("data outlet")));
        assert!(names_host(&words("DOORS"), &have("door")));
        assert!(!names_host(&[], &have("door")));
    }
}
