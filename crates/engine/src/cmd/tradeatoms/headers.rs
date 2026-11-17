//! Opening headers as the documents size them (Q6741).
//!
//! - The structural header schedule: one column per stud wall (`2x4 STUD WALL`, `2x6 STUD WALL`),
//!   each with its beam and its jack studs by span (`4'-0"  3-2x8  2`). An opening's header and
//!   jacks are the row of its wall's column for its rough opening.
//! - A typical opening detail that names a header for a kind of room (`TYPICAL OPENING @
//!   GUESTROOM DETAIL`: `(3) 2X6 HEADER`, `(2) 2X6 JACK STUDS EA. SIDE`, `6'-1" MAX.`) overrides
//!   the schedule for its openings ("schedule is for beams not specifically noted elsewhere").
//!
//! The words a schedule's title, columns and a detail's callouts are read by are rules data
//! (`tradeatoms.json` `framing.header_docs`); nothing here names a job.

use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most texts of one sheet looked at, rows of a schedule, details kept (hostile sheets).
const MAX_TEXTS: usize = 50_000;
const MAX_ROWS: usize = 24;
const MAX_DETAILS: usize = 64;

/// A header member as printed: built-up sawn lumber (`3-2x8`, `(3) 2X6`) or an engineered beam
/// (`5 1/4x9 1/4 LVL`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Beam {
    /// As printed.
    pub text: String,
    /// Plies of sawn lumber; 1 for an engineered beam.
    pub plies: u32,
    /// The sawn lumber (`2x8`); none for an engineered beam.
    pub lumber: Option<String>,
    /// Its width across the wall and its depth, inches (actual sizes).
    pub width_in: f64,
    pub depth_in: f64,
    /// The engineered product's word (`LVL`); none for sawn lumber.
    pub engineered: Option<String>,
}

impl Beam {
    /// What it is bought as: `2x8 header, 3 plies`, `5 1/4x9 1/4 LVL header`.
    pub fn item(&self) -> String {
        match (&self.engineered, &self.lumber) {
            (Some(e), _) => format!("{}x{} {e} header", num_text(self.width_in), num_text(self.depth_in)),
            (None, Some(l)) => format!("{l} header, {} plies", self.plies),
            (None, None) => format!("{} header", self.text),
        }
    }
}

/// One span row of a header schedule's column: openings up to `span_in` get `beam` on `jacks`
/// jack studs a side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row {
    pub span_in: f64,
    pub beam: Beam,
    pub jacks: Option<u32>,
}

/// A header schedule's column: the stud wall it is for (`2x6`; none: the schedule has one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Column {
    pub wall: Option<String>,
    pub rows: Vec<Row>,
}

/// A header schedule read off a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Schedule {
    /// The sheet and the schedule's title.
    pub source: String,
    pub columns: Vec<Column>,
}

/// A typical opening detail naming the header of a kind of room's openings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Detail {
    /// The sheet and the detail's title.
    pub source: String,
    /// The room words of its title (`GUESTROOM`).
    pub rooms: String,
    /// Its rooms are guest rooms (or dwelling units): the typical units.
    pub guest: bool,
    pub beam: Beam,
    /// The widest rough opening it is for, inches.
    pub max_span_in: Option<f64>,
    /// Jack and full-height (king) studs a side, and the stud they name (`2x6`).
    pub jacks: Option<u32>,
    pub kings: Option<u32>,
    pub stud: Option<String>,
    /// The openings it is for, as its callouts name them (`window`, `door`); none: every one.
    #[serde(default)]
    pub kinds: Vec<String>,
}

/// What the documents say of the headers: their schedule and the details overriding it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Docs {
    #[serde(default)]
    pub schedule: Option<Schedule>,
    #[serde(default)]
    pub details: Vec<Detail>,
}

impl Docs {
    /// The documents' headers a spec keeps (`trades.headers`).
    pub fn of(sp: &BuildingSpec) -> Docs {
        sp.trades.get("headers").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.is_empty() {
            o.remove("headers");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("headers".into(), v);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.schedule.is_none() && self.details.is_empty()
    }

    /// The most kings and jacks a side any of its headers for a wall of `stud` (`2x6`) calls for
    /// (0: none named).
    pub fn most_studs(&self, stud: &str) -> (usize, usize) {
        let mine = |w: Option<&str>| w.is_none_or(|w| w.eq_ignore_ascii_case(stud));
        let details = || self.details.iter().filter(|d| mine(d.stud.as_deref()));
        let jacks = self
            .schedule
            .iter()
            .flat_map(|s| &s.columns)
            .filter(|c| mine(c.wall.as_deref()))
            .flat_map(|c| &c.rows)
            .filter_map(|r| r.jacks)
            .chain(details().filter_map(|d| d.jacks))
            .max();
        let kings = details().filter_map(|d| d.kings).max();
        (kings.unwrap_or(0).min(4) as usize, jacks.unwrap_or(0).min(4) as usize)
    }
}

/// The words the readers go by (`framing.header_docs` of the rules).
struct Words {
    schedule_title: Vec<String>,
    span: Vec<String>,
    beam: Vec<String>,
    jack: Vec<String>,
    wall: Vec<String>,
    detail: Vec<String>,
    detail_title: Vec<String>,
    header: Vec<String>,
    max: Vec<String>,
    king: Vec<String>,
    engineered: Vec<String>,
    not_room: Vec<String>,
    kinds: [(&'static str, Vec<String>); 2],
}

impl Words {
    fn of(r: &Rules) -> Words {
        let w = |k: &str| r.words(&format!("framing.header_docs_{k}"));
        Words {
            schedule_title: w("schedule_title"),
            span: w("span"),
            beam: w("beam"),
            jack: w("jack"),
            wall: w("wall"),
            detail: w("detail"),
            detail_title: w("detail_title"),
            header: w("header"),
            max: w("max"),
            king: w("king"),
            engineered: w("engineered"),
            not_room: w("not_room"),
            kinds: [("window", w("kind_window")), ("door", w("kind_door"))],
        }
    }
}

fn has_any(up: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.is_empty() && up.contains(w.as_str()))
}

/// A text's upper case with its runs of spaces made one.
fn up(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// A text's centre along the sheet's x (its lettering's width estimated from its height).
fn cx(t: &TextItem) -> f64 {
    t.at.x + 0.3 * t.height * t.value.chars().count() as f64
}

/// Half a text's lettering's width (estimated from its height).
fn half_width(t: &TextItem) -> f64 {
    0.3 * t.height * t.value.chars().count() as f64
}

fn level(t: &TextItem) -> bool {
    t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0
}

/// Sawn lumber's actual depth by its nominal (`2x8`: 7 1/4").
pub(crate) fn lumber_depth(nominal: u32) -> f64 {
    if nominal >= 8 { f64::from(nominal) - 0.75 } else { f64::from(nominal) - 0.5 }
}

/// A `2xN` in a text (`2X6`, `2x10`): N.
fn two_by(up: &str) -> Option<(usize, u32)> {
    let b = up.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        let before_ok = i == 0 || !b.get(i - 1).is_some_and(u8::is_ascii_digit);
        if before_ok && b.get(i) == Some(&b'2') && b.get(i + 1) == Some(&b'X') {
            let n: String = up.get(i + 2..).unwrap_or_default().chars().take_while(char::is_ascii_digit).take(2).collect();
            if let Ok(v) = n.parse::<u32>()
                && (3..=16).contains(&v)
            {
                return Some((i, v));
            }
        }
        i += 1;
    }
    None
}

/// A count printed before a thing: `(3)` anywhere, else `3-` / `3 -` / `3 ` just before `at`.
fn count_before(up: &str, at: usize) -> Option<u32> {
    if let Some(i) = up.find('(')
        && let Some(j) = up.get(i + 1..).and_then(|r| r.find(')'))
        && let Ok(n) = up.get(i + 1..i + 1 + j).unwrap_or_default().trim().parse::<u32>()
    {
        return (1..=12).contains(&n).then_some(n);
    }
    let head = up.get(..at).unwrap_or_default().trim_end().trim_end_matches('-').trim_end();
    let n: String = head.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    let before = head.get(..head.len().saturating_sub(n.len())).unwrap_or_default();
    // A count stands alone (`3-2x8`), not the tail of a size (`5 1/4x9`).
    if before.ends_with('/') || before.ends_with('.') {
        return None;
    }
    n.parse::<u32>().ok().filter(|n| (1..=12).contains(n))
}

/// A header member printed in `text`, by the rules' engineered-product words.
fn beam_of(text: &str, w: &Words) -> Option<Beam> {
    let u = up(text).replace('×', "X");
    if let Some(e) = w.engineered.iter().find(|e| u.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == e.as_str())) {
        // `5 1/4x9 1/4 LVL`, `3 1/2" X 11 7/8" LVL`: width x depth before the word.
        let at = u.find(e.as_str())?;
        let size = u.get(..at)?.replace('"', " ");
        let (a, b) = size.rsplit_once('X')?;
        let width = super::docs::whole_and_fraction(a.trim())?;
        let depth = b.split_whitespace().take(2).collect::<Vec<_>>();
        let depth = match depth.as_slice() {
            [d, f] if f.contains('/') => super::docs::whole_and_fraction(&format!("{d} {f}")),
            [d, ..] => super::docs::whole_and_fraction(d),
            [] => None,
        }?;
        if !((1.0..=12.0).contains(&width) && (3.0..=36.0).contains(&depth)) {
            return None;
        }
        return Some(Beam { text: text.trim().to_string(), plies: 1, lumber: None, width_in: width, depth_in: depth, engineered: Some(e.clone()) });
    }
    let (at, n) = two_by(&u)?;
    let plies = count_before(&u, at).unwrap_or(1);
    Some(Beam {
        text: text.trim().to_string(),
        plies,
        lumber: Some(format!("2x{n}")),
        width_in: 1.5 * f64::from(plies),
        depth_in: lumber_depth(n),
        engineered: None,
    })
}

/// A feet-and-inches length in a text (`6'-1" MAX.`, `4'-0"`), inches.
fn length_in(text: &str) -> Option<f64> {
    let t = text.replace(['’', '′'], "'").replace(['”', '″'], "\"");
    let q = t.find('\'')?;
    let ft: String = t.get(..q)?.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    let ft: f64 = ft.parse().ok()?;
    let rest = t.get(q + 1..)?.trim_start().trim_start_matches('-').trim_start();
    let inch = match rest.find('"') {
        Some(e) => super::docs::whole_and_fraction(rest.get(..e)?.trim()).unwrap_or(0.0),
        None => 0.0,
    };
    let v = ft * 12.0 + inch;
    (v.is_finite() && v > 0.0 && v < 100.0 * 12.0).then_some(v)
}

/// A whole count in a cell (`2`).
fn count_cell(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().filter(|n| (1..=8).contains(n))
}

/// The header schedule printed on a sheet's texts: under its title, its `SPAN` column and per
/// stud wall a beam and a jack column (one beam column with no wall over it: a schedule for every
/// wall). None when no title, span column or row reads.
pub(crate) fn read_schedule(texts: &[TextItem], sheet: &str, r: &Rules) -> Option<Schedule> {
    let w = Words::of(r);
    let texts: Vec<&TextItem> = texts.iter().filter(|t| level(t)).take(MAX_TEXTS).collect();
    let title = texts.iter().find(|t| has_any(&up(&t.value), &w.schedule_title))?;
    let h = title.height.max(1e-6);
    let near = |t: &TextItem| t.at.y < title.at.y + h * 0.5 && t.at.y > title.at.y - 60.0 * h && (cx(t) - cx(title)).abs() < 80.0 * h;
    let cand: Vec<&TextItem> = texts.iter().copied().filter(|t| near(t)).collect();
    let is_word = |t: &TextItem, words: &[String]| words.iter().any(|x| up(&t.value) == *x);
    // The span heading nearest under the title, and its row of column headings.
    let span = cand.iter().filter(|t| is_word(t, &w.span) && t.at.y < title.at.y).max_by(|a, b| a.at.y.total_cmp(&b.at.y))?;
    let th = span.height.max(1e-6);
    let same_row = |t: &TextItem, y: f64| (t.at.y - y).abs() <= 0.6 * th;
    let mut beams: Vec<&TextItem> = cand.iter().copied().filter(|t| same_row(t, span.at.y) && is_word(t, &w.beam)).collect();
    let mut jacks: Vec<&TextItem> = cand.iter().copied().filter(|t| same_row(t, span.at.y) && has_any(&up(&t.value), &w.jack)).collect();
    beams.sort_by(|a, b| cx(a).total_cmp(&cx(b)));
    jacks.sort_by(|a, b| cx(a).total_cmp(&cx(b)));
    if beams.is_empty() {
        return None;
    }
    // The stud walls over the columns.
    let walls: Vec<(&TextItem, String)> = cand
        .iter()
        .copied()
        .filter(|t| t.at.y > span.at.y + 0.3 * th && t.at.y < span.at.y + 6.0 * th && has_any(&up(&t.value), &w.wall))
        .filter_map(|t| two_by(&up(&t.value)).map(|(_, n)| (t, format!("2x{n}"))))
        .collect();
    // The span rows under the headings, top down, while they keep their spacing.
    let mut rows: Vec<(&TextItem, f64)> = cand
        .iter()
        .copied()
        .filter(|t| t.at.y < span.at.y - 0.3 * th && (cx(t) - cx(span)).abs() < 3.0 * th)
        .filter_map(|t| length_in(&t.value).map(|v| (t, v)))
        .collect();
    rows.sort_by(|a, b| b.0.at.y.total_cmp(&a.0.at.y));
    let mut kept: Vec<(&TextItem, f64)> = Vec::new();
    let mut gap: Option<f64> = None;
    let mut last_y = span.at.y;
    for (t, v) in rows.into_iter().take(MAX_ROWS) {
        let g = last_y - t.at.y;
        if g > gap.map_or(4.0 * th, |x: f64| x * 2.5) {
            break;
        }
        if gap.is_none() && !kept.is_empty() {
            gap = Some(g);
        }
        last_y = t.at.y;
        kept.push((t, v));
    }
    if kept.is_empty() {
        return None;
    }
    // Each beam column: its wall (the nearest wall heading over it) and its jack column (the
    // nearest jack heading to its right, before the next beam column).
    let mut columns: Vec<Column> = Vec::new();
    for (i, b) in beams.iter().enumerate() {
        let wall = walls.iter().min_by(|x, y| (cx(x.0) - cx(b)).abs().total_cmp(&(cx(y.0) - cx(b)).abs())).map(|x| x.1.clone());
        let next = beams.get(i + 1).map_or(f64::INFINITY, |n| cx(n));
        let jack = jacks.iter().find(|j| cx(j) > cx(b) && cx(j) < next);
        let cell = |y: f64, x: f64, others: &[f64]| -> Option<&TextItem> {
            cand.iter()
                .copied()
                .filter(|t| same_row(t, y) && t.at.x > cx(span))
                .min_by(|p, q| (cx(p) - x).abs().total_cmp(&(cx(q) - x).abs()))
                .filter(|t| {
                    let d = (cx(t) - x).abs();
                    others.iter().all(|o| (cx(t) - o).abs() >= d)
                })
        };
        let mut others: Vec<f64> = beams.iter().map(|x| cx(x)).chain(jacks.iter().map(|x| cx(x))).collect();
        others.retain(|o| (o - cx(b)).abs() > 1e-9);
        let mut rows = Vec::new();
        for (t, span_in) in &kept {
            let Some(bt) = cell(t.at.y, cx(b), &others) else { continue };
            let Some(beam) = beam_of(&bt.value, &w) else { continue };
            let jacks = jack.and_then(|j| {
                let o: Vec<f64> = others.iter().copied().filter(|o| (o - cx(j)).abs() > 1e-9).chain([cx(b)]).collect();
                cell(t.at.y, cx(j), &o)
            });
            rows.push(Row { span_in: *span_in, beam, jacks: jacks.and_then(|j| count_cell(&j.value)) });
        }
        if !rows.is_empty() {
            rows.sort_by(|a, b| a.span_in.total_cmp(&b.span_in));
            columns.push(Column { wall, rows });
        }
    }
    if columns.is_empty() {
        return None;
    }
    Some(Schedule { source: format!("{sheet} {}", title.value.trim()), columns })
}

/// The typical opening details on a sheet's texts that name a header: each title (`TYPICAL
/// OPENING @ GUESTROOM DETAIL`) and the callouts drawn over it, in its column of the sheet (to
/// halfway to the next title of its row, up to the title over it).
pub(crate) fn read_details(texts: &[TextItem], sheet: &str, r: &Rules, guest: &dyn Fn(&str) -> bool) -> Vec<Detail> {
    let w = Words::of(r);
    let texts: Vec<&TextItem> = texts.iter().filter(|t| level(t)).take(MAX_TEXTS).collect();
    let titled = |t: &TextItem| {
        let u = up(&t.value);
        has_any(&u, &w.detail_title) && u.split_whitespace().count() >= 2
    };
    let titles: Vec<&TextItem> = texts.iter().copied().filter(|t| titled(t)).collect();
    let mut out = Vec::new();
    for t in titles.iter().copied().filter(|t| has_any(&up(&t.value), &w.detail)) {
        let h = t.height.max(1e-6);
        // Its column: halfway to the titles beside it on its row; up to the next title over it.
        // A title is lettered as tall as its row's others (a callout saying TYPICAL is smaller).
        let peer = |o: &&TextItem| o.height >= 0.8 * h && !std::ptr::eq(*o, t);
        let row: Vec<&TextItem> = titles.iter().copied().filter(|o| peer(o) && (o.at.y - t.at.y).abs() < 3.0 * h).collect();
        let left = row.iter().map(|o| cx(o)).filter(|x| *x < cx(t)).fold(f64::NEG_INFINITY, f64::max);
        let right = row.iter().map(|o| cx(o)).filter(|x| *x > cx(t)).fold(f64::INFINITY, f64::min);
        let (x0, x1) = ((left + cx(t)) / 2.0, (right + cx(t)) / 2.0);
        let (x0, x1) = (if x0.is_finite() { x0 } else { cx(t) - 40.0 * h }, if x1.is_finite() { x1 } else { cx(t) + 40.0 * h });
        let top = titles
            .iter()
            // Over its own title (a title above and beside it heads the next detail over).
            .filter(|o| peer(o) && o.at.y > t.at.y + 3.0 * h && (cx(o) - cx(t)).abs() < half_width(t))
            .map(|o| o.at.y)
            .fold(t.at.y + 60.0 * h, f64::min);
        let mine: Vec<&TextItem> = texts.iter().copied().filter(|x| x.at.y > t.at.y + 0.3 * h && x.at.y < top && cx(x) > x0 && cx(x) < x1).collect();
        let Some(beam) = mine.iter().filter(|x| has_any(&up(&x.value), &w.header)).find_map(|x| beam_of(&x.value, &w)) else { continue };
        let max_span_in = mine.iter().filter(|x| has_any(&up(&x.value), &w.max)).find_map(|x| length_in(&x.value));
        let counted = |words: &[String]| -> Option<(u32, Option<String>)> {
            mine.iter().filter(|x| has_any(&up(&x.value), words)).find_map(|x| {
                let u = up(&x.value);
                let at = two_by(&u);
                let n = count_before(&u, at.map_or(u.len(), |a| a.0))?;
                Some((n, at.map(|a| format!("2x{}", a.1))))
            })
        };
        let jacks = counted(&w.jack);
        let kings = counted(&w.king);
        // The title's room words: after `@` / `AT`, its detail words left out.
        let u = up(&t.value);
        let after = u.split_once('@').map(|x| x.1.to_string()).or_else(|| u.split_once(" AT ").map(|x| x.1.to_string())).unwrap_or_default();
        let rooms: Vec<&str> = after
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|x| {
                !x.is_empty() && !w.not_room.iter().any(|n| n == x) && !w.detail.iter().any(|n| n == x) && !w.detail_title.iter().any(|n| n == x)
            })
            .collect();
        let rooms = rooms.join(" ");
        // The openings its title and callouts name.
        let kinds: Vec<String> = w
            .kinds
            .iter()
            .filter(|(_, words)| {
                std::iter::once(t).chain(mine.iter().copied()).any(|x| {
                    let u = up(&x.value);
                    u.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|tok| words.iter().any(|wd| wd == tok))
                })
            })
            .map(|(k, _)| (*k).to_string())
            .collect();
        if rooms.is_empty() || out.len() >= MAX_DETAILS {
            continue;
        }
        out.push(Detail {
            source: format!("{sheet} {}", t.value.trim()),
            guest: guest(&rooms),
            rooms,
            beam,
            max_span_in,
            jacks: jacks.as_ref().map(|x| x.0),
            kings: kings.as_ref().map(|x| x.0),
            stud: jacks.and_then(|x| x.1).or_else(|| kings.and_then(|x| x.1)),
            kinds,
        });
    }
    out
}

/// The header (and jamb studs) an opening gets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pick {
    pub beam: Beam,
    pub jacks: Option<u32>,
    pub kings: Option<u32>,
    /// Where it came from: the schedule's row or the detail, as a property source.
    pub source: Source,
    /// `schedule` or `detail`.
    pub by: &'static str,
}

/// The rooms either side of an opening, as the pick asks of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sides {
    /// Each side's room name (upper case) and whether it is a guest room (a typical unit).
    pub rooms: Vec<(String, bool)>,
}

/// The documents' header for an opening `ro_in` wide (its rough opening) in a wall of `stud`
/// lumber (`2x6`, `stud_in` deep), holding `unit` (`door`, `window`; none: a cased opening), with
/// `sides` its rooms: a detail naming its room and its kind of opening (fitting the wall: its
/// stud, its plies across the stud's depth, its span), else its wall's schedule row. None: the
/// documents give none (the rules' defaults then).
pub(crate) fn pick(docs: &Docs, stud: &str, stud_in: f64, ro_in: f64, unit: Option<&str>, sides: &Sides) -> Option<Pick> {
    for d in &docs.details {
        let kind_ok = d.kinds.is_empty() || unit.is_some_and(|u| d.kinds.iter().any(|k| u.split(" and ").all(|x| x == k)));
        if !kind_ok {
            continue;
        }
        let room_hit = sides.rooms.iter().any(|(name, guest)| (d.guest && *guest) || (!d.rooms.is_empty() && name.contains(&d.rooms)));
        let stud_ok = d.stud.as_deref().is_none_or(|s| s.eq_ignore_ascii_case(stud));
        let fits = d.beam.width_in <= stud_in + 0.05;
        let span_ok = d.max_span_in.is_none_or(|m| ro_in <= m + 1e-6);
        if room_hit && stud_ok && fits && span_ok {
            return Some(Pick {
                beam: d.beam.clone(),
                jacks: d.jacks,
                kings: d.kings,
                source: Source::from_doc(SourceKind::Note, &format!("{}: {}", d.source, d.beam.text)),
                by: "detail",
            });
        }
    }
    let s = docs.schedule.as_ref()?;
    let col = s
        .columns
        .iter()
        .find(|c| c.wall.as_deref().is_some_and(|w| w.eq_ignore_ascii_case(stud)))
        .or_else(|| s.columns.iter().find(|c| c.wall.is_none()).filter(|_| s.columns.len() == 1))?;
    let row = col.rows.iter().find(|r| ro_in <= r.span_in + 1e-6)?;
    let wall = col.wall.as_deref().map_or_else(String::new, |w| format!(", {w} stud wall"));
    Some(Pick {
        beam: row.beam.clone(),
        jacks: row.jacks,
        kings: None,
        source: Source::from_doc(SourceKind::Schedule, &format!("{}{wall}, span {}: {}", s.source, feet_text(row.span_in), row.beam.text)),
        by: "schedule",
    })
}

/// Inches as feet and inches (`4'-0"`).
fn feet_text(v: f64) -> String {
    let ft = (v / 12.0).floor();
    format!("{}'-{}\"", num_text(ft), num_text(((v - ft * 12.0) * 100.0).round() / 100.0))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 6.0, rotation: 0.0 }
    }

    fn words() -> Words {
        Words::of(&Rules::default())
    }

    #[test]
    fn beams_read_as_printed() {
        let w = words();
        let b = beam_of("3-2x8", &w).unwrap();
        assert_eq!((b.plies, b.lumber.as_deref(), b.depth_in, b.width_in), (3, Some("2x8"), 7.25, 4.5));
        assert_eq!(b.item(), "2x8 header, 3 plies");
        let b = beam_of("(3) 2X6 HEADER", &w).unwrap();
        assert_eq!((b.plies, b.lumber.as_deref(), b.depth_in), (3, Some("2x6"), 5.5));
        let b = beam_of("2 - 2X12", &w).unwrap();
        assert_eq!((b.plies, b.depth_in), (2, 11.25));
        let b = beam_of("5 1/4x9 1/4 LVL", &w).unwrap();
        assert_eq!((b.plies, b.width_in, b.depth_in, b.engineered.as_deref()), (1, 5.25, 9.25, Some("LVL")));
        assert_eq!(b.item(), "5.25x9.25 LVL header");
        let b = beam_of("3 1/2\" x 11 7/8\" LVL", &w).unwrap();
        assert_eq!((b.width_in, b.depth_in), (3.5, 11.875));
        assert!(beam_of("WOOD HEADER", &w).is_none());
        assert_eq!(length_in("6'-1\" MAX."), Some(73.0));
        assert_eq!(length_in("8' - 0\""), Some(96.0));
        assert_eq!(length_in("4'-6 1/2\""), Some(54.5));
    }

    /// A schedule as a structural sheet prints it: the title, the stud walls over their beam and
    /// jack columns, the span rows. `cols`: (wall heading, beam x, jack x) in any order.
    fn schedule_texts(cols: &[(&str, f64, f64)], rows: &[(&str, &[(&str, &str)])]) -> Vec<TextItem> {
        let mut v = vec![t("WOOD HEADER SCHEDULE", 40.0, 200.0), t("SPAN", 0.0, 170.0)];
        for (wall, bx, jx) in cols {
            v.push(t(wall, (bx + jx) / 2.0 - 20.0, 180.0));
            v.push(t("BEAM", *bx, 170.0));
            v.push(t("JACK STUDS", *jx, 170.0));
        }
        for (i, (span, cells)) in rows.iter().enumerate() {
            let y = 160.0 - 10.0 * i as f64;
            v.push(t(span, 0.0, y));
            for ((beam, jacks), (_, bx, jx)) in cells.iter().zip(cols) {
                v.push(t(beam, *bx, y));
                v.push(t(jacks, *jx + 10.0, y));
            }
        }
        // A note under it, and unrelated text beside.
        v.push(t("NOTE: SCHEDULE IS FOR BEAMS NOT SPECIFICALLY NOTED ELSEWHERE.", 0.0, 100.0));
        v.push(t("4'-0\"", 900.0, 160.0));
        v
    }

    #[test]
    fn a_header_schedule_reads_per_stud_wall_whichever_column_comes_first() {
        let r = Rules::default();
        let rows: Vec<(&str, &[(&str, &str)])> = vec![
            ("4'-0\"", &[("2-2x10", "2"), ("3-2x8", "2")]),
            ("6'-0\"", &[("2-2x12", "2"), ("3-2x10", "2")]),
            ("8'-0\"", &[("3 1/2x9 1/4 LVL", "3"), ("5 1/4x9 1/4 LVL", "2")]),
        ];
        let s = read_schedule(&schedule_texts(&[("2x4 STUD WALL", 60.0, 110.0), ("2x6 STUD WALL", 180.0, 230.0)], &rows), "S-9", &r).unwrap();
        assert_eq!(s.columns.len(), 2, "{s:?}");
        let c6 = s.columns.iter().find(|c| c.wall.as_deref() == Some("2x6")).unwrap();
        assert_eq!(
            c6.rows.iter().map(|r| (r.span_in, r.beam.text.as_str(), r.jacks)).collect::<Vec<_>>(),
            vec![(48.0, "3-2x8", Some(2)), (72.0, "3-2x10", Some(2)), (96.0, "5 1/4x9 1/4 LVL", Some(2))]
        );
        let c4 = s.columns.iter().find(|c| c.wall.as_deref() == Some("2x4")).unwrap();
        assert_eq!(c4.rows.last().map(|r| r.jacks), Some(Some(3)));
        assert!(s.source.starts_with("S-9 WOOD HEADER SCHEDULE"));
        // The 2x6 column printed first: the same reading.
        let rows: Vec<(&str, &[(&str, &str)])> =
            vec![("4'-0\"", &[("3-2x8", "2"), ("2-2x10", "2")]), ("6'-0\"", &[("3-2x10", "2"), ("2-2x12", "2")])];
        let s = read_schedule(&schedule_texts(&[("2X6 STUD WALL", 60.0, 110.0), ("2X4 STUD WALL", 180.0, 230.0)], &rows), "S-9", &r).unwrap();
        let c6 = s.columns.iter().find(|c| c.wall.as_deref() == Some("2x6")).unwrap();
        assert_eq!(c6.rows.first().map(|r| r.beam.plies), Some(3));
        // One beam column, no walls over it: one column for every wall.
        let rows: Vec<(&str, &[(&str, &str)])> = vec![("3'-0\"", &[("(2) 2X8", "1")]), ("5'-0\"", &[("(2) 2X10", "2")])];
        let mut v = schedule_texts(&[("", 60.0, 110.0)], &rows);
        v.retain(|x| !x.value.is_empty());
        let s = read_schedule(&v, "S-9", &r).unwrap();
        assert_eq!(s.columns.len(), 1);
        assert_eq!(s.columns[0].wall, None);
        assert_eq!(s.columns[0].rows[1].beam.depth_in, 9.25);
        // No schedule title: nothing.
        assert!(read_schedule(&[t("SPAN", 0.0, 0.0), t("BEAM", 50.0, 0.0)], "S-9", &r).is_none());
    }

    /// Two details side by side as a typical details sheet draws them: callouts over each title.
    fn detail_texts() -> Vec<TextItem> {
        vec![
            t("TYPICAL OPENING DETAIL @ LOAD BEARING WALLS", 0.0, 0.0),
            t("WOOD HEADER", 60.0, 300.0),
            t("JACK STUDS TO MATCH SCHED. STUD SIZE (2 MIN. @ EA. JAMB)", 50.0, 150.0),
            t("ROUGH OPENING (DOOR, WINDOW OR LOUVER)", 50.0, 120.0),
            t("TYPICAL OPENING @ GUESTROOM DETAIL", 500.0, 10.0),
            t("(3) 2X6 HEADER", 600.0, 300.0),
            t("(2) 2X6 FULL HEIGHT STUDS EA. SIDE OF OPENING", 560.0, 260.0),
            t("(2) 2X6 JACK STUDS EA. SIDE", 560.0, 200.0),
            t("6'-1\" MAX.", 600.0, 160.0),
            t("PTAC OPENING FRAMING", 560.0, 100.0),
            // The next detail's title up and to the right of it (beside its callouts).
            t("TYPICAL BEAM BEARING ON WALL", 700.0, 50.0),
            t("EXTEND BEAM TO FACE", 720.0, 200.0),
            t("(3) 2X STUD PACK", 1050.0, 200.0),
        ]
    }

    #[test]
    fn an_opening_detail_naming_a_header_for_a_room_reads_with_its_callouts() {
        let r = Rules::default();
        let guest = |w: &str| w.contains("GUEST");
        let d = read_details(&detail_texts(), "S-9", &r, &guest);
        // The load-bearing one names no header size: not an override.
        assert_eq!(d.len(), 1, "{d:?}");
        let g = &d[0];
        assert_eq!(g.rooms, "GUESTROOM");
        assert!(g.guest);
        assert_eq!((g.beam.plies, g.beam.lumber.as_deref()), (3, Some("2x6")));
        assert_eq!((g.max_span_in, g.jacks, g.kings, g.stud.as_deref()), (Some(73.0), Some(2), Some(2), Some("2x6")));
        // Its callouts name a through-wall unit's opening: it is for windows' openings.
        assert_eq!(g.kinds, vec!["window".to_string()]);
        assert!(g.source.starts_with("S-9 TYPICAL OPENING @ GUESTROOM DETAIL"));
    }

    #[test]
    fn the_detail_overrides_the_schedule_for_its_rooms_within_its_span_and_wall() {
        let r = Rules::default();
        let rows: Vec<(&str, &[(&str, &str)])> = vec![
            ("4'-0\"", &[("2-2x10", "2"), ("3-2x8", "2")]),
            ("6'-0\"", &[("2-2x12", "2"), ("3-2x10", "2")]),
            ("8'-0\"", &[("3 1/2x9 1/4 LVL", "3"), ("5 1/4x9 1/4 LVL", "2")]),
        ];
        let schedule = read_schedule(&schedule_texts(&[("2x4 STUD WALL", 60.0, 110.0), ("2x6 STUD WALL", 180.0, 230.0)], &rows), "S-9", &r);
        let guest = |w: &str| w.contains("GUEST");
        let docs = Docs { schedule, details: read_details(&detail_texts(), "S-9", &r, &guest) };
        let guest_side = Sides { rooms: vec![("CORRIDOR".into(), false), (String::new(), true)] };
        let plain = Sides { rooms: vec![("OFFICE".into(), false)] };
        // A 3' door in a 2x6 wall of an office: the schedule's 2x6 column, 3 plies.
        let p = pick(&docs, "2x6", 5.5, 38.25, Some("door"), &plain).unwrap();
        assert_eq!((p.by, p.beam.text.as_str(), p.jacks), ("schedule", "3-2x8", Some(2)));
        assert!(p.source.doc.as_deref().unwrap().contains("2x6 stud wall, span 4'-0\""), "{:?}", p.source);
        // The same in a 2x4 wall: its column.
        assert_eq!(pick(&docs, "2x4", 3.5, 38.25, Some("door"), &plain).unwrap().beam.text, "2-2x10");
        // In a guest room's 2x6 wall up to 6'-1": the detail.
        let p = pick(&docs, "2x6", 5.5, 60.5, Some("window"), &guest_side).unwrap();
        assert_eq!((p.by, p.beam.plies, p.beam.depth_in, p.kings), ("detail", 3, 5.5, Some(2)));
        // A door of a guest room: the detail is for its window openings, the door the schedule's.
        assert_eq!(pick(&docs, "2x6", 5.5, 38.25, Some("door"), &guest_side).unwrap().by, "schedule");
        assert_eq!(pick(&docs, "2x6", 5.5, 38.25, None, &guest_side).unwrap().by, "schedule");
        // Wider than the detail's: the schedule's 8' row.
        assert_eq!(pick(&docs, "2x6", 5.5, 80.0, Some("window"), &guest_side).unwrap().beam.engineered.as_deref(), Some("LVL"));
        // A guest room's 2x4 partition: the detail is for 2x6 walls (three plies don't fit a 2x4).
        assert_eq!(pick(&docs, "2x4", 3.5, 38.25, Some("window"), &guest_side).unwrap().by, "schedule");
        // Past the schedule's last span, or a wall it has no column for: none (the rules' then).
        assert!(pick(&docs, "2x6", 5.5, 120.0, Some("window"), &plain).is_none());
        assert!(pick(&docs, "2x8", 7.25, 38.25, Some("door"), &plain).is_none());
        assert!(pick(&Docs::default(), "2x6", 5.5, 38.25, Some("door"), &plain).is_none());
        // How far apart two openings' jamb studs must be: by the wall's own column and details.
        assert_eq!(docs.most_studs("2x6"), (2, 2));
        assert_eq!(docs.most_studs("2x4"), (0, 3));
    }

    /// A structural sheet's header schedule (2x4 and 2x6 stud walls) and its guest room detail,
    /// as read.
    pub(crate) fn sample_docs() -> Docs {
        let r = Rules::default();
        let rows: Vec<(&str, &[(&str, &str)])> = vec![
            ("4'-0\"", &[("2-2x10", "2"), ("3-2x8", "2")]),
            ("6'-0\"", &[("2-2x12", "2"), ("3-2x10", "2")]),
            ("8'-0\"", &[("3 1/2x9 1/4 LVL", "3"), ("5 1/4x9 1/4 LVL", "2")]),
        ];
        let schedule = read_schedule(&schedule_texts(&[("2x4 STUD WALL", 60.0, 110.0), ("2x6 STUD WALL", 180.0, 230.0)], &rows), "S-9", &r);
        let guest = |w: &str| w.contains("GUEST");
        Docs { schedule, details: read_details(&detail_texts(), "S-9", &r, &guest) }
    }

    #[test]
    fn the_documents_headers_keep_in_the_spec() {
        let r = Rules::default();
        let guest = |w: &str| w.contains("GUEST");
        let docs = Docs { schedule: None, details: read_details(&detail_texts(), "S-9", &r, &guest) };
        let mut sp = BuildingSpec::default();
        docs.store(&mut sp);
        assert_eq!(Docs::of(&sp), docs);
        Docs::default().store(&mut sp);
        assert!(Docs::of(&sp).is_empty() && sp.trades.get("headers").is_none());
    }
}
