//! What a general finish note calls for on the walls of a room type (Q6914): a finish plan's
//!
//! ```text
//! 4. BUMPER ON WALLS IN CORRIDOR, RE: MANUF.
//! ```
//!
//! builds a bumper rail on every wall face of the corridors, the way the field runs it; nothing
//! is left as a note on the sheet.
//!
//! - **The notes** ([`read_notes`]): a sheet's numbered notes (their lines joined, as the corner
//!   notes are read) and its one-text notes naming one of the rules' wall rails (`specialties.
//!   wall_rail_kinds`: a bumper, a crash rail, a chair rail) and the rooms it is in (`… IN
//!   CORRIDOR`). A rail named as part of something else (a door's or a corner's bumper, a parking
//!   bumper) is no wall rail. The height the note gives over the floor (`@ 10" AFF`: its centre)
//!   and the rail's own (`4" HIGH`) are read off it.
//! - **Which floors**: a plan's note covers its levels, a general sheet's every level; a finish
//!   plan's general notes also cover every floor no finish plan is drawn for (a typical floor
//!   drawn once).
//!
//! The rails are laid by the rooms' layout (`rooms::rails`); every scan is capped, nothing here
//! panics.

use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most notes kept, texts of one sheet looked at.
const MAX_NOTES: usize = 200;
const MAX_TEXTS: usize = 40_000;
/// A note's text kept, characters at most; words of the rooms it names read at most.
const MAX_NOTE_CHARS: usize = 400;
const MAX_AREA_WORDS: usize = 24;

/// One note calling for a rail on the walls of some rooms.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct WallNote {
    /// The sheet it is on (`A123`; several, a note printed on each).
    pub sheet: String,
    /// The levels it covers; empty: every level.
    #[serde(default)]
    pub levels: Vec<String>,
    /// Why it covers floors its sheet does not draw (a finish plan's general notes), if it does.
    #[serde(default)]
    pub levels_by: String,
    /// The note as printed (its lines joined).
    pub note: String,
    /// The rail as it names it (`BUMPER`) and the rules' kind it is (`bumper rail`).
    pub item: String,
    pub kind: String,
    /// The rooms it names, each a room type's words (`CORRIDOR`, `ELEVATOR LOBBY`).
    pub rooms: Vec<String>,
    /// Its centre's height over the floor and its own height, inches, if the note gives them.
    #[serde(default)]
    pub mount_in: Option<f64>,
    #[serde(default)]
    pub height_in: Option<f64>,
    /// Whether it sends the product to the maker (`RE: MANUF.`): no product is named.
    #[serde(default)]
    pub by_maker: bool,
    /// Read on a finish plan (its general notes).
    #[serde(default)]
    pub finish_plan: bool,
}

/// The wall notes a spec keeps (`trades.wall_notes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Docs {
    #[serde(default)]
    pub notes: Vec<WallNote>,
}

impl Docs {
    pub(crate) fn of(sp: &BuildingSpec) -> Docs {
        sp.trades.get("wall_notes").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub(crate) fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.notes.is_empty() {
            o.remove("wall_notes");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("wall_notes".into(), v);
        }
    }

    /// Add a sheet's notes: a note read on several sheets is one note covering all their levels
    /// (a general sheet's covers every level).
    pub(crate) fn extend(&mut self, notes: Vec<WallNote>) {
        for n in notes {
            let full = self.notes.len() >= MAX_NOTES;
            match self.notes.iter_mut().find(|o| o.note == n.note) {
                Some(o) => {
                    if o.levels.is_empty() || n.levels.is_empty() {
                        o.levels.clear();
                    } else {
                        for l in n.levels {
                            if !o.levels.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                                o.levels.push(l);
                            }
                        }
                    }
                    o.finish_plan |= n.finish_plan;
                    if !o.sheet.split(", ").any(|s| s == n.sheet) && o.sheet.len() < 200 {
                        o.sheet = format!("{}, {}", o.sheet, n.sheet);
                    }
                }
                None if !full => self.notes.push(n),
                None => {}
            }
        }
    }

    /// A finish plan's notes cover the floors no finish plan is drawn for (`all`: the building's
    /// levels; `drawn`: the levels the set's finish plans are of): those levels added, said why.
    pub(crate) fn cover_undrawn_floors(&mut self, all: &[String], drawn: &[String], why: &str) {
        let undrawn: Vec<&String> = all.iter().filter(|l| !drawn.iter().any(|d| d.eq_ignore_ascii_case(l))).collect();
        if undrawn.is_empty() || drawn.is_empty() {
            return;
        }
        for n in self.notes.iter_mut().filter(|n| n.finish_plan && !n.levels.is_empty()) {
            let mut added = Vec::new();
            for l in &undrawn {
                if !n.levels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                    n.levels.push((*l).clone());
                    added.push((*l).clone());
                }
            }
            if !added.is_empty() {
                n.levels_by = format!("{} too: no finish plan is drawn for them ({why})", added.join(", "));
            }
        }
    }

    /// For the job's log: each note's rail, its rooms and its sheets and levels.
    pub(crate) fn summary(&self) -> String {
        if self.notes.is_empty() {
            return "no note calls for a rail on a room's walls".into();
        }
        self.notes
            .iter()
            .take(6)
            .map(|n| {
                let lv = if n.levels.is_empty() { "every level".to_string() } else { n.levels.join("/") };
                format!("{} in {} ({} on {lv})", n.kind, n.rooms.join("/"), n.sheet)
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// A kind of wall rail (rules data `specialties.wall_rail_kinds`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RailKind {
    pub kind: String,
    pub words: Vec<String>,
    pub bottom_in: f64,
    pub height_in: f64,
    pub projection_in: f64,
    pub source: String,
}

pub(crate) fn rail_kinds(r: &Rules) -> Vec<RailKind> {
    r.list("specialties.wall_rail_kinds").into_iter().take(16).filter_map(|v| serde_json::from_value(v).ok()).collect()
}

/// The notes of one sheet's texts that call for a rail on the walls of some rooms (`sheet` its
/// number, `levels` the levels its plans are of, none: every level; `finish_plan`: the sheet is
/// a finish plan).
pub(crate) fn read_notes(sheet: &str, levels: &[String], finish_plan: bool, texts: &[TextItem], r: &Rules) -> Vec<WallNote> {
    let kinds = rail_kinds(r);
    if kinds.is_empty() {
        return Vec::new();
    }
    let texts: Vec<TextItem> = texts.iter().take(MAX_TEXTS).cloned().collect();
    // Its numbered notes (one text a line), then any text that is a whole note (an MTEXT).
    let mut paras = super::corners::paragraphs(&texts);
    paras.extend(texts.iter().map(|t| t.value.replace("\\P", " ")).filter(|v| v.len() >= 12));
    let mut out: Vec<WallNote> = Vec::new();
    for p in paras.into_iter().take(MAX_TEXTS) {
        let u = super::corners::squash(&p);
        let Some(n) = note_of(&u, &kinds, r) else { continue };
        // (a numbered note's own line read again on its own is the same note)
        if out.iter().any(|o| o.note.contains(&n.note) || n.note.contains(&o.note)) {
            continue;
        }
        out.push(WallNote { sheet: sheet.to_string(), levels: levels.to_vec(), finish_plan, ..n });
        if out.len() >= MAX_NOTES {
            break;
        }
    }
    out
}

/// Whole words of a squashed note (letters, digits, dots kept), in order.
fn words_of(u: &str) -> Vec<String> {
    u.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '/'))
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches('.').to_string())
        .collect()
}

/// One note's rail, the rooms it names and its heights (`u` squashed).
fn note_of(u: &str, kinds: &[RailKind], r: &Rules) -> Option<WallNote> {
    let words = words_of(u);
    // The first rail named (the longest of those starting there), as whole words.
    let mut found: Option<(usize, usize, &RailKind, String)> = None;
    for k in kinds {
        for w in &k.words {
            let ww = words_of(&w.to_ascii_uppercase());
            if ww.is_empty() {
                continue;
            }
            for i in 0..words.len() {
                let hit =
                    ww.iter().enumerate().all(|(j, x)| words.get(i + j).is_some_and(|y| y == x || (j + 1 == ww.len() && *y == format!("{x}S"))));
                if hit {
                    if found.as_ref().is_none_or(|f| i < f.0 || (i == f.0 && ww.len() > f.1)) {
                        found = Some((i, ww.len(), k, w.to_ascii_uppercase()));
                    }
                    break;
                }
            }
        }
    }
    let (at, n, kind, item) = found?;
    // Something else's bumper (a door's, a corner's, a parking stall's) is no wall rail.
    let before: Vec<&String> = words.iter().take(at).rev().take(2).collect();
    if r.words("specialties.wall_rail_not_before").iter().any(|w| before.iter().any(|b| *b == w || **b == format!("{w}S"))) {
        return None;
    }
    if words.get(at + n).is_some_and(|a| r.words("specialties.wall_rail_not_after").contains(a)) {
        return None;
    }
    // The rooms it names: the words after the first area word past the rail, to the clause's end.
    let lead = r.words("specialties.wall_rail_area_words");
    let skip = r.words("specialties.wall_rail_area_skip");
    let tail = u.get(char_at(u, &words, at + n)..).unwrap_or("");
    // (each a phrase: `ELEVATOR LOBBIES` is one room type, `CORRIDORS AND LOBBIES` two)
    let mut rooms: Vec<String> = Vec::new();
    let tw: Vec<&str> = tail.split(' ').collect();
    if let Some(i) = tw.iter().position(|w| lead.iter().any(|l| l == w.trim_matches(|c: char| !c.is_ascii_alphanumeric()))) {
        let mut phrase: Vec<String> = Vec::new();
        let end_phrase = |phrase: &mut Vec<String>, rooms: &mut Vec<String>| {
            let p = phrase.join(" ");
            if !p.is_empty() && !rooms.contains(&p) {
                rooms.push(p);
            }
            phrase.clear();
        };
        for w in tw.iter().skip(i + 1).take(MAX_AREA_WORDS) {
            let clause_end = w.ends_with(['.', ';', ':']) || w.contains('(');
            let list_end = w.ends_with([',', '/', '&']);
            let bare = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if bare == "AND" || bare == "OR" || bare.is_empty() {
                end_phrase(&mut phrase, &mut rooms);
            } else {
                let one = bare
                    .strip_suffix("IES")
                    .map(|s| format!("{s}Y"))
                    .or_else(|| bare.strip_suffix('S').map(str::to_string))
                    .unwrap_or_else(|| bare.to_string());
                if one.len() >= 3 && one.chars().all(|c| c.is_ascii_alphabetic()) && !skip.contains(&one) {
                    phrase.push(one);
                }
            }
            if list_end || clause_end {
                end_phrase(&mut phrase, &mut rooms);
            }
            if clause_end {
                break;
            }
        }
        end_phrase(&mut phrase, &mut rooms);
    }
    if rooms.is_empty() {
        return None;
    }
    let mount_in = super::corners::length_before(u, &r.words("specialties.wall_rail_mount_words")).filter(|v| (2.0..=96.0).contains(v));
    let height_in = super::corners::length_before(u, &r.words("specialties.wall_rail_size_words")).filter(|v| (0.5..=24.0).contains(v));
    let by_maker = r.words("specialties.wall_rail_maker_words").iter().any(|m| words.iter().any(|w| w == m));
    Some(WallNote {
        note: u.chars().take(MAX_NOTE_CHARS).collect(),
        item,
        kind: kind.kind.clone(),
        rooms,
        mount_in,
        height_in,
        by_maker,
        ..WallNote::default()
    })
}

/// Where the `i`-th of a note's words starts in it (its length when past the end).
fn char_at(u: &str, words: &[String], i: usize) -> usize {
    let mut from = 0usize;
    for w in words.iter().take(i) {
        match u.get(from..).and_then(|rest| rest.find(w.as_str())) {
            Some(p) => from += p + w.len(),
            None => return u.len(),
        }
    }
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(note: &str) -> Option<WallNote> {
        note_of(&super::super::corners::squash(note), &rail_kinds(&Rules::default()), &Rules::default())
    }

    #[test]
    fn a_rail_note_names_its_rail_rooms_and_heights() {
        let n = read("BUMPER ON WALLS IN CORRIDOR, RE: MANUF.").expect("a bumper note");
        assert_eq!((n.item.as_str(), n.kind.as_str(), n.rooms.clone()), ("BUMPER", "bumper rail", vec!["CORRIDOR".to_string()]));
        assert!(n.by_maker && n.mount_in.is_none() && n.height_in.is_none(), "{n:?}");
        let n = read("4. PROVIDE 6\" HIGH CRASH RAIL @ 10\" AFF ON ALL WALLS OF CORRIDORS AND ELEVATOR LOBBIES.").expect("a crash rail");
        assert_eq!((n.kind.as_str(), n.mount_in, n.height_in), ("bumper rail", Some(10.0), Some(6.0)), "{n:?}");
        assert_eq!(n.rooms, vec!["CORRIDOR".to_string(), "ELEVATOR LOBBY".to_string()], "{n:?}");
        let n = read("CHAIR RAIL IN DINING ROOM").expect("a chair rail");
        assert_eq!((n.kind.as_str(), n.rooms.clone()), ("chair rail", vec!["DINING".to_string()]));
    }

    #[test]
    fn another_things_bumper_or_a_note_naming_no_room_is_no_rail() {
        for note in [
            "PROVIDE WALL BUMPERS AT ALL DOORS.",
            "DOOR BUMPER AT EACH GUEST ROOM DOOR",
            "CORNER BUMPER AT ALL EXPOSED CORNERS IN CORRIDORS",
            "CONCRETE BUMPER BLOCKS IN PARKING STALLS",
            "BUMPER POSTS AT LOADING DOCK",
            "BUMPER ON ALL WALLS.",
            "ALL WALL FINISH FLAT.",
        ] {
            assert_eq!(read(note), None, "{note}");
        }
    }

    #[test]
    fn a_finish_plans_note_covers_the_floors_drawn_by_no_finish_plan() {
        let mut d = Docs::default();
        d.extend(vec![
            WallNote { sheet: "A1".into(), levels: vec!["Level 1".into()], note: "N".into(), finish_plan: true, ..WallNote::default() },
            WallNote { sheet: "A2".into(), levels: vec!["Level 1".into()], note: "M".into(), ..WallNote::default() },
        ]);
        let all: Vec<String> = ["Level 1", "Level 2", "Level 3"].iter().map(|s| s.to_string()).collect();
        d.cover_undrawn_floors(&all, &["Level 1".to_string(), "Level 3".to_string()], "the rule");
        assert_eq!(d.notes[0].levels, vec!["Level 1".to_string(), "Level 2".to_string()]);
        assert!(d.notes[0].levels_by.contains("Level 2") && d.notes[0].levels_by.contains("the rule"), "{:?}", d.notes[0]);
        // (another plan's note keeps its own floors)
        assert_eq!(d.notes[1].levels, vec!["Level 1".to_string()]);
    }
}
