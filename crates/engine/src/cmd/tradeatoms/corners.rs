//! What a general note calls for at every exposed corner (Q6869): a plan's
//!
//! ```text
//! 9. PROVIDE 1 1/2" x 1 1/2" FULL HEIGHT MECHANICALLY FASTENED PLASTIC
//!    CORNER GUARDS AT ALL EXPOSED CORNERS.
//! ```
//!
//! builds one guard at each exposed outside corner of the rooms the note covers, the way the
//! field sets them; nothing is left as a note on the sheet.
//!
//! - **The notes** ([`read_notes`]): a sheet's numbered notes (their lines joined) and its
//!   one-text notes whose words hold one of the rules' corner phrases (`specialties.
//!   corner_note_phrases`: `AT ALL EXPOSED CORNERS`, `AT ALL OUTSIDE CORNERS`…) after an item the
//!   rules know (`corner_note_items`: a corner guard). The note's size (`1 1/2" x 1 1/2"`), its
//!   height (`FULL HEIGHT`, `48" HIGH`) and the rooms it names (`… IN CORRIDORS`) are read off it.
//!   The job reads them off the architecture's plans (a plan covers its levels) and its general
//!   sheets (every level) and keeps them in the spec (`trades.corner_notes`).
//! - **The corners** ([`lay_out`]): the outside corners of the full-height wall bodies of a level
//!   (each wall box that stands from its floor past `corner_guard_wall_min_in`), each exposed when
//!   its three open quadrants are clear of every wall for `corner_guard_clear_in` (a gap under
//!   `corner_guard_gap_in` between two walls is a joint, not a corner). A corner is skipped at a
//!   door's or window's jamb (its frame wraps the wall's end), behind casework or fixed equipment,
//!   on a face with no gypsum board (its wall type's layers), and in a room the note doesn't
//!   cover: a typical unit's rooms follow the unit's own sheets, so a floor plan's note covers
//!   them only when one of their sheets says it too.
//! - **The guard**: two wings on the corner's two faces, from the top of the room's base to the
//!   ceiling over the corner (a full-height note) or the note's height over the base. Its
//!   provenance is derived: the note and the rule are on it.
//!
//! Every scan is capped (hostile models); nothing here panics.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most notes kept, texts of one sheet looked at, walls and wall boxes looked at, corners laid.
const MAX_NOTES: usize = 200;
const MAX_TEXTS: usize = 40_000;
const MAX_WALL_BOXES: usize = 400_000;
const MAX_CORNERS: usize = 100_000;
/// Most things (doors, windows, casework, equipment) looked at beside the walls.
const MAX_THINGS: usize = 200_000;
/// A note's text kept, characters at most.
const MAX_NOTE_CHARS: usize = 400;
/// The grid cell walls are found by, feet.
const CELL_FT: f64 = 4.0;
/// Points along the opening past a wall's end looked at for a door or window.
const MAX_BAND_STEPS: usize = 28;

/// One note calling for an item at every exposed corner.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CornerNote {
    /// The sheet it is on (`A111`).
    pub sheet: String,
    /// The levels it covers (the sheet's plans'); empty: every level (a general sheet's note).
    #[serde(default)]
    pub levels: Vec<String>,
    /// The note as printed (its lines joined).
    pub note: String,
    /// What it calls for (`1 1/2" x 1 1/2" FULL HEIGHT MECHANICALLY FASTENED PLASTIC CORNER GUARDS`).
    pub item: String,
    /// Its wings' size, inches, if the note gives one.
    #[serde(default)]
    pub wing_in: Option<f64>,
    /// Its height over the base, inches, if the note gives one (none: full height).
    #[serde(default)]
    pub height_in: Option<f64>,
    /// The words of the rooms it names (`CORRIDOR`); empty: every room it covers.
    #[serde(default)]
    pub rooms: Vec<String>,
}

/// The corner notes a spec keeps (`trades.corner_notes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Docs {
    #[serde(default)]
    pub notes: Vec<CornerNote>,
}

impl Docs {
    pub(crate) fn of(sp: &BuildingSpec) -> Docs {
        sp.trades.get("corner_notes").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub(crate) fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.notes.is_empty() {
            o.remove("corner_notes");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("corner_notes".into(), v);
        }
    }

    /// Add a sheet's notes: a note read on several sheets is one note covering all their levels
    /// (a general sheet's covers every level).
    pub(crate) fn extend(&mut self, notes: Vec<CornerNote>) {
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
                    if !o.sheet.split(", ").any(|s| s == n.sheet) && o.sheet.len() < 200 {
                        o.sheet = format!("{}, {}", o.sheet, n.sheet);
                    }
                }
                None if !full => self.notes.push(n),
                None => {}
            }
        }
    }

    /// For the job's log: each note's item and its sheets and levels.
    pub(crate) fn summary(&self) -> String {
        if self.notes.is_empty() {
            return "no note calls for an item at every exposed corner".into();
        }
        self.notes
            .iter()
            .take(6)
            .map(|n| {
                let lv = if n.levels.is_empty() { "every level".to_string() } else { n.levels.join("/") };
                format!("{} ({} on {lv})", n.item.chars().take(60).collect::<String>(), n.sheet)
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Upper case, curly quotes straight, every run of white space one space.
pub(super) fn squash(s: &str) -> String {
    s.replace(['”', '″', '“'], "\"").replace(['’', '′'], "'").split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// The notes of one sheet's texts that call for an item at every exposed corner (`sheet` its
/// number, `levels` the levels its plans are of; none: every level).
pub(crate) fn read_notes(sheet: &str, levels: &[String], texts: &[TextItem], r: &Rules) -> Vec<CornerNote> {
    let phrases = r.words("specialties.corner_note_phrases");
    let items = r.words("specialties.corner_note_items");
    if phrases.is_empty() || items.is_empty() {
        return Vec::new();
    }
    let texts: Vec<TextItem> = texts.iter().take(MAX_TEXTS).cloned().collect();
    // Its numbered notes (one text a line), then any text that is a whole note (an MTEXT).
    let mut paras = paragraphs(&texts);
    paras.extend(texts.iter().map(|t| t.value.replace("\\P", " ")).filter(|v| v.len() >= 20));
    let mut out: Vec<CornerNote> = Vec::new();
    for p in paras.into_iter().take(MAX_TEXTS) {
        let u = squash(&p);
        let Some(n) = note_of(&u, &phrases, &items, r) else { continue };
        // (a numbered note's own line read again on its own is the same note)
        if out.iter().any(|o| o.note.contains(&n.note) || n.note.contains(&o.note)) {
            continue;
        }
        out.push(CornerNote { sheet: sheet.to_string(), levels: levels.to_vec(), ..n });
        if out.len() >= MAX_NOTES {
            break;
        }
    }
    out
}

/// A note's next line starts within this many text heights below the one before it and of the
/// note's first line's left; a number printed on its own sits this many heights left of its text.
const LINE_GAP: f64 = 2.5;
const LINE_INDENT: f64 = 6.0;
const NUMBER_GAP: f64 = 12.0;
/// Lines one note runs to, at most; notes of one sheet read.
const MAX_NOTE_LINES: usize = 12;
const MAX_PARAGRAPHS: usize = 600;

/// The number a note starts with (`9.`, `12)`): its text is the rest (empty: the number is a
/// text of its own).
fn note_number(s: &str) -> Option<&str> {
    let t = s.trim_start();
    let n = t.chars().take_while(char::is_ascii_digit).count();
    (n > 0 && n <= 3 && t.chars().nth(n).is_some_and(|c| c == '.' || c == ')')).then(|| t.get(n + 1..).unwrap_or("").trim())
}

/// A sheet's numbered notes, each with its lines joined: a numbered line (or a number printed on
/// its own and the text just right of it on its row), then each line just under the one before
/// it and starting near the note's first line, until the next numbered line.
pub(super) fn paragraphs(texts: &[TextItem]) -> Vec<String> {
    let flat = |t: &TextItem| t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0;
    let lines: Vec<&TextItem> = texts.iter().filter(|t| flat(t) && t.height > 0.0 && t.height.is_finite() && t.at.is_finite()).collect();
    let mut out = Vec::new();
    for num in lines.iter().filter(|t| note_number(&t.value).is_some()).take(MAX_PARAGRAPHS) {
        let h = num.height;
        let mut text: Vec<&str> = vec![num.value.trim()];
        // A number on its own: its text is the nearest one right of it on its row.
        let mut first: &TextItem = num;
        if note_number(&num.value).is_some_and(str::is_empty) {
            let right = lines
                .iter()
                .filter(|l| {
                    (l.at.y - num.at.y).abs() <= 0.5 * h
                        && l.at.x > num.at.x
                        && l.at.x - num.at.x <= NUMBER_GAP * h
                        && note_number(&l.value).is_none()
                })
                .min_by(|a, b| a.at.x.total_cmp(&b.at.x));
            if let Some(r) = right {
                text.push(r.value.trim());
                first = r;
            }
        }
        let mut cur: &TextItem = first;
        for _ in 1..MAX_NOTE_LINES {
            let below = lines
                .iter()
                .filter(|l| {
                    let dy = cur.at.y - l.at.y;
                    dy > 0.5 * h
                        && dy <= LINE_GAP * h.max(l.height)
                        && (l.at.x - first.at.x).abs() <= LINE_INDENT * h
                        && (l.height - h).abs() <= 0.25 * h
                })
                .min_by(|a, b| {
                    (cur.at.y - a.at.y).total_cmp(&(cur.at.y - b.at.y)).then((a.at.x - first.at.x).abs().total_cmp(&(b.at.x - first.at.x).abs()))
                });
            let Some(next) = below else { break };
            // The next note (or its number, printed left of the text).
            if note_number(&next.value).is_some()
                || lines.iter().any(|n| {
                    note_number(&n.value).is_some_and(str::is_empty)
                        && (n.at.y - next.at.y).abs() <= 0.5 * h
                        && n.at.x < next.at.x
                        && next.at.x - n.at.x <= NUMBER_GAP * h
                })
            {
                break;
            }
            text.push(next.value.trim());
            cur = next;
        }
        out.push(text.join(" "));
    }
    out
}

/// One note's corner item, its size, height and rooms (`u` squashed).
fn note_of(u: &str, phrases: &[String], items: &[String], r: &Rules) -> Option<CornerNote> {
    // The first phrase in it (the longest of those starting there).
    let (at, phrase) =
        phrases.iter().filter_map(|ph| u.find(ph.as_str()).map(|i| (i, ph))).min_by(|a, b| a.0.cmp(&b.0).then(b.1.len().cmp(&a.1.len())))?;
    let head = u.get(..at)?.trim();
    let tail = u.get(at + phrase.len()..).unwrap_or("").trim();
    // What it calls for: the words before the phrase, past its number and its verb.
    let mut item = head.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', ')']).trim().to_string();
    for v in r.words("specialties.corner_note_verbs") {
        if let Some(rest) = item.strip_prefix(&format!("{v} ")) {
            item = rest.trim().to_string();
            break;
        }
    }
    // (only the last sentence before the phrase: an earlier one is another note's)
    if let Some(i) = item.rfind(". ") {
        item = item.get(i + 2..).unwrap_or("").trim().to_string();
    }
    if !items.iter().any(|w| item.contains(w.as_str())) {
        return None;
    }
    let wing_in = super::walls::text_inches(&item).filter(|v| (0.25..=8.0).contains(v));
    let full = r.words("specialties.corner_guard_full_height_words").iter().any(|w| u.contains(w.as_str()));
    let height_in = if full { None } else { height_in(u, &r.words("specialties.corner_guard_height_words")) };
    // The rooms it names: `… IN CORRIDORS AND LOBBIES.`
    let mut rooms = Vec::new();
    for lead in r.words("specialties.corner_note_area_words") {
        let Some(rest) = tail.strip_prefix(&format!("{lead} ")) else { continue };
        let area = rest.split(['.', ',', ';', '(']).next().unwrap_or("");
        let skip = r.words("specialties.corner_note_area_skip");
        for w in area.split_whitespace().take(24) {
            let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            let w =
                w.strip_suffix("IES").map(|s| format!("{s}Y")).or_else(|| w.strip_suffix('S').map(str::to_string)).unwrap_or_else(|| w.to_string());
            if w.len() >= 3 && !skip.contains(&w) && !rooms.contains(&w) {
                rooms.push(w);
            }
        }
        break;
    }
    Some(CornerNote {
        sheet: String::new(),
        levels: Vec::new(),
        note: u.chars().take(MAX_NOTE_CHARS).collect(),
        item: item.trim_end_matches(['.', ',']).chars().take(160).collect(),
        wing_in,
        height_in,
        rooms,
    })
}

/// A height a note gives (`48" HIGH`, `4'-0" TALL`), inches: the length just before one of `words`.
fn height_in(u: &str, words: &[String]) -> Option<f64> {
    length_before(u, words).filter(|v| (6.0..=240.0).contains(v))
}

/// A length a note prints just before one of `words` (`10" AFF`, `4'-0" TALL`), inches.
pub(super) fn length_before(u: &str, words: &[String]) -> Option<f64> {
    for w in words {
        let Some(i) = u.find(&format!(" {w}")) else { continue };
        let before = u.get(..i)?.trim_end();
        let last = before.rsplit(' ').next().unwrap_or("");
        // `4'-0"` is one word; `4'- 0"` two.
        let word = if last.contains('\'') || !before.contains('\'') {
            last.to_string()
        } else {
            before.rsplit(' ').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("")
        };
        if let Some(ft) = super::docs::feet_inches(&word).filter(|f| *f > 0.0) {
            return Some(ft * 12.0);
        }
    }
    None
}

// ─── The corners ─────────────────────────────────────────────────────────────

/// The corner rules (`specialties.corner_guard_*`), inches.
struct CornerRules {
    wing_in: f64,
    thick_in: f64,
    clear_in: f64,
    gap_in: f64,
    jamb_in: f64,
    band_in: f64,
    merge_in: f64,
    wall_min_in: f64,
    face_min_in: f64,
    probe_in: f64,
    standing_in: f64,
    faces: Vec<String>,
    base_in: f64,
}

impl CornerRules {
    fn of(r: &Rules) -> CornerRules {
        let pos = |path: &str, fallback: f64| Some(r.num(path, fallback)).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(fallback);
        CornerRules {
            wing_in: pos("specialties.corner_guard_wing_in", 1.5).clamp(0.25, 8.0),
            thick_in: pos("specialties.corner_guard_thick_in", 0.125).clamp(0.01, 2.0),
            clear_in: pos("specialties.corner_guard_clear_in", 2.5).clamp(0.5, 24.0),
            gap_in: pos("specialties.corner_guard_gap_in", 0.5).min(6.0),
            jamb_in: pos("specialties.corner_guard_jamb_reach_in", 6.0).min(48.0),
            band_in: pos("specialties.corner_guard_jamb_band_in", 14.0).min(96.0),
            merge_in: pos("specialties.corner_guard_merge_in", 3.0).min(24.0),
            wall_min_in: pos("specialties.corner_guard_wall_min_in", 60.0),
            face_min_in: pos("specialties.corner_guard_face_min_in", 3.0),
            probe_in: pos("specialties.corner_guard_probe_in", 6.0).clamp(1.0, 48.0),
            standing_in: pos("specialties.corner_guard_standing_in", 2.0).min(24.0),
            faces: r.words("specialties.corner_guard_faces"),
            base_in: pos("finishes.base_height_in", 4.0).min(24.0),
        }
    }
}

/// One full-height box of a wall in plan: from `a` along `u` for `len`, `half` its half
/// thickness; its floor and top, and the wall it is of.
#[derive(Clone, Copy, Debug)]
struct Solid {
    a: Vec2,
    u: Vec2,
    len: f64,
    half: f64,
    z0: f64,
    z1: f64,
    wall: usize,
}

impl Solid {
    /// Whether a plan point is in it, grown by `g` all round.
    fn holds(&self, p: Vec2, g: f64) -> bool {
        let d = p - self.a;
        let s = d.dot(self.u);
        s >= -g && s <= self.len + g && d.dot(self.u.perp()).abs() <= self.half + g
    }
}

/// A built wall as its corners are judged: its level, handle, centreline origin and side 1's
/// normal, and whether each side's face is gypsum board (none: its type gives no layers).
struct WallInfo {
    handle: Handle,
    o: Vec2,
    n: Vec2,
    board: [Option<bool>; 2],
    wall_type: String,
}

/// Something a corner may stand at or behind: a door's or window's body, casework, a fixture or
/// equipment on the floor; its level, plan box, bottom, and what it is.
struct Thing {
    level: String,
    lo: Vec2,
    hi: Vec2,
    z0: f64,
    jamb: bool,
    what: String,
}

impl Thing {
    fn near(&self, p: Vec2, m: f64) -> bool {
        p.x >= self.lo.x - m && p.x <= self.hi.x + m && p.y >= self.lo.y - m && p.y <= self.hi.y + m
    }
}

/// The level's wall boxes by grid cell.
struct Grid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    fn new(solids: &[Solid], cell: f64) -> Grid {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            let n = s.u.perp() * s.half;
            let b = s.a + s.u * s.len;
            let pts = [s.a - n, s.a + n, b - n, b + n];
            let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| Vec2::new(a.x.min(p.x), a.y.min(p.y)));
            let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| Vec2::new(a.x.max(p.x), a.y.max(p.y)));
            let (x0, y0, x1, y1) = ((lo.x / cell).floor(), (lo.y / cell).floor(), (hi.x / cell).floor(), (hi.y / cell).floor());
            if ![x0, y0, x1, y1].iter().all(|v| v.is_finite() && v.abs() < 1e12) || (x1 - x0 + 1.0) * (y1 - y0 + 1.0) > 4096.0 {
                continue;
            }
            for x in x0 as i64..=x1 as i64 {
                for y in y0 as i64..=y1 as i64 {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        Grid { cell, cells }
    }
    fn at(&self, p: Vec2) -> &[usize] {
        let key = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        self.cells.get(&key).map_or(&[], Vec::as_slice)
    }
}

/// An exposed outside corner of a level's walls: where, the two directions out of it (along the
/// wall past its end, and off its face), the box and wall it is of.
#[derive(Clone, Copy, Debug)]
struct Corner {
    at: Vec2,
    along: Vec2,
    off: Vec2,
    solid: usize,
}

/// The exposed outside corners of one level's full-height wall boxes (`k` sheet units an inch).
fn exposed_corners(solids: &[Solid], cr: &CornerRules, k: f64) -> Vec<Corner> {
    let grid = Grid::new(solids, CELL_FT * 12.0 * k);
    let g = cr.gap_in * k;
    let clear = |p: Vec2| grid.at(p).iter().filter_map(|i| solids.get(*i)).all(|s| !s.holds(p, g));
    let near = (2.0 * cr.gap_in + 0.25) * k;
    let far = cr.clear_in.max(cr.gap_in * 2.0 + 0.5) * k;
    let mut out: Vec<Corner> = Vec::new();
    for (i, s) in solids.iter().enumerate() {
        if 2.0 * s.half < 2.0 * k || s.len < cr.face_min_in * k {
            continue;
        }
        let n = s.u.perp();
        for (end, along) in [(0.0, s.u * -1.0), (s.len, s.u)] {
            for side in [1.0, -1.0] {
                let off = n * side;
                let at = s.a + s.u * end + off * s.half;
                // Its three open quadrants clear, near it and out to the clearance.
                let open = [along + off, along - off, off - along];
                if open.iter().all(|d| clear(at + *d * near) && clear(at + *d * far)) {
                    out.push(Corner { at, along, off, solid: i });
                    if out.len() >= MAX_CORNERS {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// The built walls' full-height boxes by level (lower case), their walls, and every wall box
/// (any height: a sill under a window keeps its corner closed only to the window's height).
fn wall_solids(d: &Drawing, sp: &BuildingSpec, cr: &CornerRules, k: f64) -> (BTreeMap<String, Vec<Solid>>, Vec<WallInfo>) {
    let mut by_level: BTreeMap<String, Vec<Solid>> = BTreeMap::new();
    let mut walls: Vec<WallInfo> = Vec::new();
    let mut n = 0usize;
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_ELEMENTS) {
        let EntityKind::Mesh(own) = &e.kind else { continue };
        let Some(w) = super::walls::read_wall(e) else { continue };
        // Its body without the cuts of things set through it (Q6989).
        let filled = super::walls::recut::layout_mesh(e);
        let m = filled.as_ref().unwrap_or(own);
        let Some(bx) = super::walls::boxes(m).filter(|b| !b.is_empty()).or_else(|| super::walls::extents_box(m).map(|b| vec![b])) else { continue };
        let level = w.level.to_ascii_lowercase();
        // Each face's board: its type's layers on that side (none: its type names no layers).
        let layers =
            sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type)).and_then(|t| t.assembly.as_ref());
        let board = |side: cadaddy_walk3d::LayerSide| {
            layers.filter(|a| !a.layers.is_empty()).map(|a| {
                a.layers.iter().filter(|l| l.side == side).any(|l| {
                    let m = l.material.to_ascii_uppercase();
                    cr.faces.iter().any(|f| m.contains(f.as_str()))
                })
            })
        };
        let wi = walls.len();
        walls.push(WallInfo {
            handle: e.handle,
            o: w.o,
            n: w.n,
            board: [board(cadaddy_walk3d::LayerSide::Side1), board(cadaddy_walk3d::LayerSide::Side2)],
            wall_type: w.wall_type.clone(),
        });
        for b in bx {
            let len = b.a.dist(b.b);
            if !(len > 1e-9 && len.is_finite()) {
                continue;
            }
            // Full height: from its wall's floor up past the rule's height (not a header over a
            // door, not a sill under a window).
            if b.z0 > w.zf + 2.0 * k || b.z1 - b.z0 < cr.wall_min_in * k {
                continue;
            }
            let u = (b.b - b.a) * (1.0 / len);
            by_level.entry(level.clone()).or_default().push(Solid { a: b.a, u, len, half: b.t / 2.0, z0: b.z0, z1: b.z1, wall: wi });
            n += 1;
        }
        if n >= MAX_WALL_BOXES {
            break;
        }
    }
    (by_level, walls)
}

/// The doors and windows (their bodies: a frame wraps the wall's end), the casework and the
/// fixtures and equipment standing on the floor.
fn things(d: &Drawing) -> Vec<Thing> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).is_some()) {
        let Some(part) = super::super::wallgen::made_as(e) else { continue };
        let jamb = matches!(part.as_str(), "door" | "window");
        if !(jamb || matches!(part.as_str(), "casework" | "device" | "mep")) {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        if part == "device" {
            let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default().to_ascii_lowercase().replace('_', " ");
            if kind != "plumbing fixture" {
                continue;
            }
        }
        if part == "mep" && !e.common.xdata.iter().take(256).any(|t| t.code == 1000 && t.value.eq_ignore_ascii_case("kind:equipment")) {
            continue;
        }
        let Some((lo, hi)) = super::super::fieldview::mesh_box(e) else { continue };
        let what = ["type", key::TYPE_MARK, "mark", key::KIND]
            .iter()
            .find_map(|k| ps.get(k).map(Prop::text).filter(|t| !t.trim().is_empty()))
            .unwrap_or_else(|| part.clone());
        out.push(Thing {
            level: super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase(),
            lo: Vec2::new(lo[0], lo[1]),
            hi: Vec2::new(hi[0], hi[1]),
            z0: lo[2],
            jamb,
            what: format!("{part} {}", what.trim()).chars().take(60).collect(),
        });
        if out.len() >= MAX_THINGS {
            break;
        }
    }
    out
}

/// The views' sheets of each typical unit type (`unit_types[].views[].sheet`), by the type's id.
fn unit_sheets(sp: &BuildingSpec) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in sp.unit_types.as_array().into_iter().flatten().take(10_000) {
        let id = t.get("id").and_then(Value::as_str).unwrap_or_default().trim().to_ascii_uppercase();
        let sheets = t.get("views").and_then(Value::as_array).into_iter().flatten().take(200).filter_map(|v| v.get("sheet").and_then(Value::as_str));
        out.entry(id).or_default().extend(sheets.map(|s| s.trim().to_ascii_uppercase()));
    }
    out
}

/// The unit type of a room that is a typical unit's instance (by level and number).
fn unit_type_of(sp: &BuildingSpec, rm: &RoomEl) -> Option<String> {
    sp.unit_instances.as_array().into_iter().flatten().take(MAX_ELEMENTS).find_map(|u| {
        let t = |k: &str| u.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
        let lv = t(key::LEVEL);
        let ok = t("number").eq_ignore_ascii_case(rm.number.trim())
            && !rm.number.trim().is_empty()
            && (lv.is_empty() || lv.eq_ignore_ascii_case(&rm.level));
        ok.then(|| if t("unit_type").is_empty() { t("type") } else { t("unit_type") }.to_ascii_uppercase())
    })
}

/// Whether a note covers a room: its level, the rooms it names, and a typical unit's own sheets.
fn covers(n: &CornerNote, rm: &RoomEl, unit: Option<&BTreeSet<String>>) -> bool {
    if !n.levels.is_empty() && !n.levels.iter().any(|l| l.eq_ignore_ascii_case(&rm.level)) {
        return false;
    }
    if !n.rooms.is_empty() {
        let name = format!(" {} ", squash(&rm.name).replace(|c: char| !c.is_ascii_alphanumeric(), " "));
        if !n.rooms.iter().any(|w| name.contains(&format!(" {w} ")) || name.contains(&format!(" {w}S "))) {
            return false;
        }
    }
    match unit {
        // A unit's rooms: one of the unit's sheets says it.
        Some(sheets) => n.sheet.split(", ").any(|s| sheets.contains(&s.trim().to_ascii_uppercase())),
        None => true,
    }
}

/// The base height of a room, inches: its scheduled base's (`4" RB`), none where the schedule
/// gives none, else the rules'.
fn base_in(sp: &BuildingSpec, rm: &RoomEl, cr: &CornerRules) -> (f64, String) {
    let row = super::super::finishsched::spec_room(sp, &rm.level, &rm.name, &rm.number).and_then(|x| x.base.clone());
    match row {
        Some(b) if super::super::finishsched::no_finish(&b) => (0.0, format!("no base (the schedule's {b})")),
        Some(b) => match super::super::walltypes::inches_in(&b).into_iter().find(|h| (2.0..=12.0).contains(h)) {
            Some(h) => (h, format!("on the scheduled base {b}")),
            None => (cr.base_in, format!("on the base ({} rule height)", inches_text(cr.base_in))),
        },
        None => (cr.base_in, format!("on the base ({} rule height)", inches_text(cr.base_in))),
    }
}

/// The guards the notes call for at the exposed corners of the rooms they cover.
pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch) {
    let docs = Docs::of(sp);
    if docs.notes.is_empty() {
        return;
    }
    let k = ctx.upf / 12.0;
    let cr = CornerRules::of(r);
    let (by_level, walls) = wall_solids(d, sp, &cr, k);
    let mut things_at: BTreeMap<String, Vec<Thing>> = BTreeMap::new();
    for t in things(d) {
        things_at.entry(t.level.clone()).or_default().push(t);
    }
    let units = unit_sheets(sp);
    let mut tally: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut unit_left: BTreeSet<String> = BTreeSet::new();
    let mut behind_what: BTreeSet<String> = BTreeSet::new();
    let mut by_note: Vec<usize> = vec![0; docs.notes.len()];
    let why = r.source_text("specialties.corner_note_phrases");
    let geom_why = r.source_text("specialties.corner_guard_clear_in");
    for (level, solids) in &by_level {
        let corners = exposed_corners(solids, &cr, k);
        *tally.entry("exposed corners").or_default() += corners.len();
        let mut laid: Vec<Vec2> = Vec::new();
        let things = things_at.get(level).map_or(&[][..], Vec::as_slice);
        for c in corners {
            let Some(s) = solids.get(c.solid) else { continue };
            let Some(w) = walls.get(s.wall) else { continue };
            // A door's or window's jamb: the unit within reach of the corner, or standing in the
            // opening past the wall's end (its frame wraps the end); something standing at it.
            let band: Vec<Vec2> =
                (0..=MAX_BAND_STEPS).map(|i| c.at - c.off * s.half + c.along * (cr.band_in * k * i as f64 / MAX_BAND_STEPS as f64)).collect();
            let at_jamb =
                things.iter().any(|t| t.jamb && t.z0 < s.z0 + 84.0 * k && (t.near(c.at, cr.jamb_in * k) || band.iter().any(|p| t.near(*p, 1.0 * k))));
            if at_jamb {
                *tally.entry("door or window jambs").or_default() += 1;
                continue;
            }
            let probe = c.at + (c.along + c.off) * (cr.probe_in * k * std::f64::consts::FRAC_1_SQRT_2);
            let behind = things.iter().find(|t| !t.jamb && t.near(c.at, cr.standing_in * k) && t.z0 < s.z0 + 48.0 * k);
            if let Some(b) = behind {
                if behind_what.len() < 24 {
                    behind_what.insert(b.what.clone());
                }
                *tally.entry("behind casework, fixtures or equipment").or_default() += 1;
                continue;
            }
            // The face beside it: gypsum board by its wall type's layers (none named: a partition
            // of gypsum board, the usual).
            let side = if (c.at - w.o).dot(w.n) >= 0.0 { 0 } else { 1 };
            let board = w.board.get(side).copied().flatten();
            if board == Some(false) {
                *tally.entry("faces of no gypsum board").or_default() += 1;
                continue;
            }
            let Some(rm) = ctx.rooms.iter().find(|rm| rm.level.eq_ignore_ascii_case(level) && cadaddy_geom::point_in_polygon(&rm.outline, probe))
            else {
                *tally.entry("in no room").or_default() += 1;
                continue;
            };
            if !ctx.lays_room(rm.handle) {
                continue;
            }
            // A typical unit's room, or a room named as a guest room (a unit whose sheets aren't
            // known: none says it).
            let unit = unit_type_of(sp, rm).or_else(|| rm.guest.then(|| Ctx::room_label(rm)));
            let unit_sheets = unit.as_ref().map(|u| units.get(u).cloned().unwrap_or_default());
            let Some((ni, note)) = docs.notes.iter().enumerate().find(|(_, n)| covers(n, rm, unit_sheets.as_ref())) else {
                if let Some(u) = unit.filter(|_| docs.notes.iter().any(|n| covers(n, rm, None))) {
                    *tally.entry("in typical units their sheets leave out").or_default() += 1;
                    unit_left.insert(u);
                } else {
                    *tally.entry("in rooms no note covers").or_default() += 1;
                }
                continue;
            };
            // One guard a corner (two walls' boxes may share it).
            if laid.iter().any(|p| p.dist(c.at) < cr.merge_in * k) {
                *tally.entry("shared with another wall's corner").or_default() += 1;
                continue;
            }
            laid.push(c.at);
            let (base, base_why) = base_in(sp, rm, &cr);
            let z0 = rm.z.max(s.z0) + base * k;
            let (z1, top_why) = match note.height_in {
                Some(h) => ((z0 + h * k).min(s.z1), format!("{} over the base (the note)", inches_text(h))),
                None => match ctx.ceiling_el_at(&rm.level, probe).filter(|c| c.z > z0 + 12.0 * k && c.z <= s.z1 + 1.0 * k) {
                    Some(cl) => (cl.z, "full height: to the ceiling over it".to_string()),
                    None => (s.z1, "full height: to the wall's top (no ceiling over it)".to_string()),
                },
            };
            if z1 <= z0 + 1.0 * k {
                *tally.entry("no height above the base").or_default() += 1;
                continue;
            }
            let wing = note.wing_in.unwrap_or(cr.wing_in);
            let t = cr.thick_in * k;
            let label = Ctx::room_label(rm);
            let said = format!("{} general note: {}", note.sheet, note.note.chars().take(160).collect::<String>());
            let mut p = Piece::new("specialties", "corner_guard", note.item.clone(), &rm.level, Source::from_doc(SourceKind::Note, &said));
            p.host = Some(w.handle);
            p.room = label;
            p.size = format!("{} x {}", inches_text(wing), inches_text(wing));
            p.length_ft = (z1 - z0) / ctx.upf;
            p.touches.push(rm.handle);
            p.derived = Some(format!("{said} (rule: {why}; {geom_why})"));
            // The wings: one on the wall's face back from the corner, one on its end.
            let face0 = c.at + c.off * (t / 2.0) + c.along * t;
            p.blocks.push(Block::new(face0, face0 - c.along * (wing * k + t), t, z0, z1));
            let end0 = c.at + c.along * (t / 2.0) + c.off * t;
            p.blocks.push(Block::new(end0, end0 - c.off * (wing * k + t), t, z0, z1));
            p = p
                .with("corner_rule", "an exposed outside corner of full-height wall", r.source("specialties.corner_guard_clear_in"))
                .with(
                    "height_rule",
                    if note.height_in.is_some() { "the note's height over the base" } else { "full height" },
                    r.source("specialties.corner_guard_full_height_words"),
                )
                .computed("at", "exposed outside corner")
                .computed("corner", format!("{:.2}, {:.2}", c.at.x, c.at.y))
                .computed("bottom", base_why)
                .computed("top", top_why)
                .computed("wall_type", w.wall_type.clone());
            if note.wing_in.is_none() {
                p = p.with("wing_in", num_text(wing), r.source("specialties.corner_guard_wing_in"));
            }
            if board.is_none() {
                p = p.computed("face", "gypsum board taken (the wall's type names no layers)");
            }
            batch.push(p);
            if let Some(c) = by_note.get_mut(ni) {
                *c += 1;
            }
            *tally.entry("guards").or_default() += 1;
        }
    }
    let guards = tally.get("guards").copied().unwrap_or(0);
    batch.notes.push(format!(
        "{guards} corner guards at the exposed corners the notes cover ({})",
        tally.iter().filter(|(k, _)| **k != "guards").map(|(k, v)| format!("{v} {k}")).collect::<Vec<_>>().join(", ")
    ));
    if !unit_left.is_empty() {
        batch.notes.push(format!(
            "{} exposed corners in typical units ({}) left to the units' own sheets, which repeat no corner note: guarding them too is the alternative (ask the architect)",
            tally.get("in typical units their sheets leave out").copied().unwrap_or(0),
            unit_left.iter().take(12).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    batch.checks.insert(
        "corner_guards".into(),
        json!({
            "guards": guards,
            "notes": docs.notes.iter().zip(&by_note).map(|(n, c)| json!({"sheet": n.sheet, "item": n.item, "levels": n.levels, "rooms": n.rooms, "guards": c})).collect::<Vec<_>>(),
            "corners": tally.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
            "units_left": unit_left,
            "behind": behind_what,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 1.0, rotation: 0.0 }
    }

    #[test]
    fn a_numbered_note_over_several_lines_is_read_with_its_size_and_height() {
        let r = Rules::default();
        let texts = vec![
            t("8.", 0.0, 20.0),
            t("FOR UNIT LAYOUTS, SEE THE ENLARGED PLANS.", 2.0, 20.0),
            t("9.", 0.0, 16.0),
            t("PROVIDE 1 1/2\" x 1 1/2\" FULL HEIGHT", 2.0, 16.0),
            t("MECHANICALLY FASTENED PLASTIC", 2.0, 14.5),
            t("CORNER GUARDS AT ALL EXPOSED", 2.0, 13.0),
            t("CORNERS.", 2.0, 11.5),
            t("10.", 0.0, 8.0),
            t("SEE THE FINISH SCHEDULE.", 2.0, 8.0),
        ];
        let notes = read_notes("A101", &["Level 1".into()], &texts, &r);
        assert_eq!(notes.len(), 1, "{notes:?}");
        let n = &notes[0];
        assert_eq!(n.item, "1 1/2\" X 1 1/2\" FULL HEIGHT MECHANICALLY FASTENED PLASTIC CORNER GUARDS");
        assert_eq!(n.wing_in, Some(1.5));
        assert_eq!(n.height_in, None, "full height");
        assert!(n.rooms.is_empty());
        assert_eq!(n.levels, vec!["Level 1".to_string()]);
    }

    #[test]
    fn a_note_with_a_height_and_rooms_and_notes_that_are_not_corner_items() {
        let r = Rules::default();
        let texts = vec![
            t("1. INSTALL STAINLESS STEEL CORNER GUARDS 48\" HIGH AT ALL OUTSIDE CORNERS IN CORRIDORS AND LOBBIES.", 0.0, 10.0),
            t("2. PROVIDE CORNER BEAD AT ALL EXPOSED CORNERS.", 0.0, 6.0),
            t("3. PATCH AND PAINT ALL EXPOSED CORNERS.", 0.0, 3.0),
        ];
        let notes = read_notes("G001", &[], &texts, &r);
        assert_eq!(notes.len(), 1, "{notes:?}");
        let n = &notes[0];
        assert_eq!(n.height_in, Some(48.0));
        assert_eq!(n.wing_in, None);
        assert_eq!(n.rooms, vec!["CORRIDOR".to_string(), "LOBBY".to_string()]);
        assert!(n.item.starts_with("STAINLESS STEEL CORNER GUARDS"), "{}", n.item);
        let h = |u: &str| height_in(u, &r.words("specialties.corner_guard_height_words"));
        assert_eq!(h("GUARDS 4'-0\" HIGH AT"), Some(48.0));
        assert_eq!(h("GUARDS 4'- 0\" HIGH AT"), Some(48.0));
        assert_eq!(h("GUARDS HIGH AT"), None);
    }

    #[test]
    fn notes_read_on_several_sheets_are_one_note_over_their_levels() {
        let n = |sheet: &str, levels: &[&str]| CornerNote {
            sheet: sheet.into(),
            levels: levels.iter().map(|l| l.to_string()).collect(),
            note: "PROVIDE CORNER GUARDS AT ALL EXPOSED CORNERS.".into(),
            item: "CORNER GUARDS".into(),
            ..CornerNote::default()
        };
        let mut docs = Docs::default();
        docs.extend(vec![n("A101", &["Level 1"])]);
        docs.extend(vec![n("A102", &["Level 2"]), n("A101", &["Level 1"])]);
        assert_eq!(docs.notes.len(), 1);
        assert_eq!(docs.notes[0].levels, vec!["Level 1".to_string(), "Level 2".to_string()]);
        assert_eq!(docs.notes[0].sheet, "A101, A102");
        docs.extend(vec![n("G001", &[])]);
        assert!(docs.notes[0].levels.is_empty(), "a general sheet's note covers every level");
        let mut sp = BuildingSpec::default();
        docs.store(&mut sp);
        assert_eq!(Docs::of(&sp), docs);
        Docs::default().store(&mut sp);
        assert!(sp.trades.get("corner_notes").is_none());
    }

    /// A wall box from `a` to `b`, `t` thick, full height (inches; 1 unit an inch).
    fn solid(a: (f64, f64), b: (f64, f64), t: f64) -> Solid {
        let (a, b) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
        let len = a.dist(b);
        Solid { a, u: (b - a) * (1.0 / len), len, half: t / 2.0, z0: 0.0, z1: 96.0, wall: 0 }
    }

    fn at(cs: &[Corner]) -> Vec<(i64, i64)> {
        let mut v: Vec<(i64, i64)> = cs.iter().map(|c| (c.at.x.round() as i64, c.at.y.round() as i64)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    #[test]
    fn the_outside_corners_of_walls_are_exposed_not_their_joints_or_inside_corners() {
        let cr = CornerRules::of(&Rules::default());
        // An L: a wall along x (0..120, 5 thick about y = 2.5), one along y butting into it.
        let l = vec![solid((0.0, 2.5), (120.0, 2.5), 5.0), solid((2.5, 5.0), (2.5, 120.0), 5.0)];
        let c = at(&exposed_corners(&l, &cr, 1.0));
        assert!(c.contains(&(0, 0)), "the L's outside corner: {c:?}");
        assert!(!c.contains(&(5, 5)), "its inside corner is no corner: {c:?}");
        // The free ends: both corners of each.
        assert!(c.contains(&(120, 0)) && c.contains(&(120, 5)) && c.contains(&(0, 120)) && c.contains(&(5, 120)), "{c:?}");
        assert_eq!(c.len(), 5, "{c:?}");
        // A T: the stem's end against the run's face makes no corner; a hair's gap is a joint.
        let tee = vec![solid((0.0, 2.5), (120.0, 2.5), 5.0), solid((60.0, 5.3), (60.0, 120.0), 5.0)];
        let c = at(&exposed_corners(&tee, &cr, 1.0));
        assert!(!c.iter().any(|p| p.1 == 5 && (p.0 == 58 || p.0 == 63 || p.0 == 57 || p.0 == 62)), "{c:?}");
        // Two walls on one line with a joint between: no corner at the joint.
        let run = vec![solid((0.0, 2.5), (60.0, 2.5), 5.0), solid((60.2, 2.5), (120.0, 2.5), 5.0)];
        let c = at(&exposed_corners(&run, &cr, 1.0));
        assert_eq!(c, vec![(0, 0), (0, 5), (120, 0), (120, 5)]);
        // A 1" jog where a thinner wall carries on is no corner.
        let jog = vec![solid((0.0, 2.5), (60.0, 2.5), 5.0), solid((60.0, 2.0), (120.0, 2.0), 4.0)];
        let c = at(&exposed_corners(&jog, &cr, 1.0));
        assert!(!c.contains(&(60, 5)), "{c:?}");
        // Hostile: nothing, a zero-length box, NaN.
        assert!(exposed_corners(&[], &cr, 1.0).is_empty());
        let bad = Solid { a: Vec2::new(f64::NAN, 0.0), u: Vec2::new(1.0, 0.0), len: 10.0, half: 2.0, z0: 0.0, z1: 96.0, wall: 0 };
        let _ = exposed_corners(&[bad, solid((0.0, 0.0), (0.0, 0.0001), 5.0)], &cr, 1.0);
    }

    #[test]
    fn a_note_covers_its_levels_its_rooms_and_units_only_by_their_sheets() {
        let rm = |level: &str, name: &str| RoomEl {
            level: level.into(),
            name: name.into(),
            number: "101".into(),
            finish: String::new(),
            outline: Vec::new(),
            z: 0.0,
            handle: Handle(1),
            guest: false,
            bare_walls: false,
        };
        let n = CornerNote { sheet: "A101".into(), levels: vec!["Level 1".into()], ..CornerNote::default() };
        assert!(covers(&n, &rm("Level 1", "CORRIDOR"), None));
        assert!(!covers(&n, &rm("Level 2", "CORRIDOR"), None));
        let sheets: BTreeSet<String> = ["A701".to_string()].into();
        assert!(!covers(&n, &rm("Level 1", "GUEST ROOM"), Some(&sheets)), "a unit follows its own sheets");
        let on_unit = CornerNote { sheet: "A101, A701".into(), ..n.clone() };
        assert!(covers(&on_unit, &rm("Level 1", "GUEST ROOM"), Some(&sheets)));
        let named = CornerNote { rooms: vec!["CORRIDOR".into()], ..n };
        assert!(covers(&named, &rm("Level 1", "EAST CORRIDOR"), None));
        assert!(!covers(&named, &rm("Level 1", "OFFICE"), None));
    }
}
