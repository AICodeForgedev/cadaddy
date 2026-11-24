//! Walls above openings (Q6823). A plan draws a partition that stops at a head height over a wide
//! opening, and runs on up to the ceiling over it, as a dashed pair of lines the wall's thickness
//! apart, noted `LINE OF WALL ABOVE`, `SOFFIT ABOVE` (rule data `walls.wall_above_words`). The
//! dashes are no wall's faces (they are taken out before the faces pair up), so nothing was built
//! there: the opening stood open to the ceiling.
//!
//! Each such note's dashed pair (the nearest by the note, or where its leader lands) is built as a
//! wall on the dashed lines from the opening's head up to the wall's top, the opening below left
//! open. The head is the height the note gives (`SOFFIT ABOVE AT 7'-6" A.F.F.`, marked as a height:
//! derived), else the level's door head (inferred, as a cased opening's). The wall takes the type
//! the note names, else the type of the wall it continues (a wall on its line meeting its end),
//! and its thickness and top from that wall; it carries its basis. Its ends run on to the walls
//! its dashes stop a space short of. A gap already built with a header (a cased opening's, a door's) keeps it, lowered or raised to
//! the height the note gives. A note with no dashed pair by it is listed, not built.
//!
//! The reach is rule data (`wallcheck.json` `wall_above_note_reach_ft`).

use std::sync::Arc;

use cadaddy_doc::{Drawing, Entity, Handle};
use cadaddy_geom::Vec2;

use super::{Cut, PlanLevel, PlanWall, seg_dist};
use crate::cmd::perceive::geometry::Seg;

/// The basis of a wall above an opening whose head the note gives.
pub(super) const NOTED_HEAD_WHY: &str = "a dashed outline the plan notes as wall (or soffit) above an opening: built on the dashed lines from the head height the note gives up to the wall's top, the opening below left open";
/// The basis of a wall above an opening whose head is the level's door head.
pub(super) const DOOR_HEAD_WHY: &str = "a dashed outline the plan notes as wall (or soffit) above an opening, the note giving no height: built on the dashed lines from the door head (as a cased opening's header) up to the wall's top, the opening below left open; the reflected ceiling plan's soffit height, where it gives one, is the alternative";

/// Notes read on one level, at most (hostile drawings).
const MAX_NOTES: usize = 256;
/// Lines of one note read together (a note wrapped over lines).
const NOTE_LINES: usize = 3;
/// Dashed lines looked at by one note, at most.
const MAX_NEAR: usize = 64;
/// A leader's tip lands on the outline it points at within this, inches (past the wall's half).
const TIP_REACH_IN: f64 = 12.0;
/// A wall-above outline is at least this long, inches (no tick, no hatch dash).
const MIN_LEN_IN: f64 = 12.0;
/// The two dashed lines of one outline overlap along at least this share of the shorter.
const PAIR_OVERLAP: f64 = 0.75;
/// The lowest head a note's height is taken for, inches (a smaller figure is no head height).
const MIN_HEAD_IN: f64 = 48.0;
/// A wall above runs on to a wall this close past its outline's end, inches (a dashed line's
/// space: its last dash stops short of the wall it meets).
const END_REACH_IN: f64 = 12.0;
/// Places listed in the level's note, at most.
const MAX_LISTED: usize = 20;
/// Most words a phrase holds (the matcher's window).
const MAX_PHRASE_WORDS: usize = 8;

/// A note saying there is wall above: where it is printed, its height, its words.
struct Note {
    handle: Handle,
    centre: Vec2,
    half_w: f64,
    h: f64,
    text: String,
}

/// What the pass did on one level.
#[derive(Default, Debug)]
pub(super) struct Report {
    /// Walls built over openings: (from, to, head above the floor in drawing units, noted height).
    pub built: Vec<(Vec2, Vec2, f64, bool)>,
    /// Outlines over a gap that has a header already (a cased opening's, a door's): its height
    /// set to the note's where it gives one.
    pub headed: usize,
    /// Outlines on a wall the plan draws solid there: nothing to build.
    pub solid: usize,
    /// Notes with no dashed pair by them: where.
    pub no_outline: Vec<Vec2>,
}

/// The words of `t`: upper case, letters and digits, one space between.
fn words(t: &str) -> Vec<String> {
    t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Whether `ws` hold one of `phrases` word for word (not after `NO`/`NOT`: `NO WALL ABOVE`).
fn says_wall_above(ws: &[String], phrases: &[Vec<String>]) -> bool {
    phrases.iter().filter(|p| !p.is_empty() && p.len() <= MAX_PHRASE_WORDS).any(|p| {
        ws.windows(p.len())
            .enumerate()
            .any(|(i, w)| w == p.as_slice() && !i.checked_sub(1).and_then(|j| ws.get(j)).is_some_and(|b| b == "NO" || b == "NOT"))
    })
}

/// Whether a line under a note's phrase gives its height: a feet-and-inches figure marked as a
/// height (`@ 7'-6"`, `AT 7'-6" A.F.F.`: rule data `walls.wall_above_height_words`).
fn height_line(t: &str, height_words: &[Vec<String>]) -> bool {
    let ws = words(t);
    super::super::perceive::feet_inches(t).is_some()
        && (t.contains('@') || height_words.iter().filter(|p| !p.is_empty()).any(|p| ws.windows(p.len()).any(|w| w == p.as_slice())))
}

/// The level's notes saying there is wall above (rule data `walls.wall_above_words`): a line of
/// text, or up to [`NOTE_LINES`] lines printed one under the other (the phrase in the first ones,
/// a height on the next: `SOFFIT ABOVE` / `AT 7'-6" A.F.F.`).
fn notes_of(ents: &[&Arc<Entity>]) -> Vec<Note> {
    let phrases: Vec<Vec<String>> = cadaddy_mepfix::wordrules::words("walls.wall_above_words").iter().map(|p| words(p)).collect();
    let any_word = |t: &str| words(t).iter().any(|w| phrases.iter().any(|p| p.contains(w)));
    let height_words: Vec<Vec<String>> = cadaddy_mepfix::wordrules::words("walls.wall_above_height_words").iter().map(|p| words(p)).collect();
    // Every line of text, highest first.
    let mut lines: Vec<(Handle, String, Vec2, f64)> = super::super::perceive::texts(ents)
        .into_iter()
        .filter(|(_, _, at, h)| at.is_finite() && h.is_finite() && *h > 0.0)
        .take(super::MAX_OBJECTS)
        .collect();
    lines.sort_by(|a, b| b.2.y.total_cmp(&a.2.y));
    // The line printed under line `i`: about a line's height lower, starting about where it starts.
    let under = |i: usize, used: &[bool]| -> Option<usize> {
        let (_, _, at, h) = lines.get(i)?;
        let from = lines.partition_point(|l| l.2.y > at.y - 0.8 * h);
        (from..lines.len())
            .take_while(|&j| lines.get(j).is_some_and(|l| l.2.y >= at.y - 2.2 * h))
            .find(|&j| j != i && !used.get(j).copied().unwrap_or(true) && lines.get(j).is_some_and(|l| (l.2.x - at.x).abs() <= 1.5 * h))
    };
    let mut used = vec![false; lines.len()];
    let mut out = Vec::new();
    for i in 0..lines.len() {
        if out.len() >= MAX_NOTES {
            break;
        }
        if used.get(i).copied().unwrap_or(true) || !lines.get(i).is_some_and(|l| any_word(&l.1)) {
            continue;
        }
        let mut group = vec![i];
        while group.len() < NOTE_LINES {
            let Some(j) = group.last().and_then(|&g| under(g, &used)).filter(|j| !group.contains(j)) else { break };
            group.push(j);
        }
        // The fewest lines from the first that say it; the note is those and the lines under them
        // giving its height (`AT 7'-6" A.F.F.`), not a room's tag or a ceiling height printed under.
        let Some(n) = (1..=group.len()).find(|&n| {
            let text = group.iter().take(n).filter_map(|&j| lines.get(j)).map(|l| l.1.as_str()).collect::<Vec<_>>().join(" ");
            says_wall_above(&words(&text), &phrases)
        }) else {
            continue;
        };
        let heights = group.iter().skip(n).take_while(|&&j| lines.get(j).is_some_and(|l| height_line(&l.1, &height_words))).count();
        group.truncate(n + heights);
        let parts: Vec<&(Handle, String, Vec2, f64)> = group.iter().filter_map(|&j| lines.get(j)).collect();
        for &j in &group {
            if let Some(u) = used.get_mut(j) {
                *u = true;
            }
        }
        let Some(first) = parts.first() else { continue };
        let text = parts.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(" ");
        let h = first.3;
        let chars = parts.iter().map(|p| p.1.chars().count()).max().unwrap_or(0);
        let half_w = 0.35 * h * chars as f64;
        let lowest = parts.iter().map(|p| p.2.y).fold(first.2.y, f64::min);
        let centre = Vec2::new(first.2.x + half_w, (first.2.y + h + lowest) / 2.0);
        out.push(Note { handle: first.0, centre, half_w, h, text });
    }
    out
}

/// The dashed pair nearest `points` among `dashed` (within `reach` of one of them): its
/// centreline over the stretch both lines run along, its thickness, and how far from the nearest
/// point. Two dashed lines are a pair when parallel, `min_t`–`max_t` apart, overlapping along
/// [`PAIR_OVERLAP`] of the shorter and at least `min_len`.
fn nearest_pair(dashed: &[(Vec2, Vec2)], points: &[(Vec2, f64)], min_t: f64, max_t: f64, min_len: f64) -> Option<(Vec2, Vec2, f64, f64)> {
    let near: Vec<&(Vec2, Vec2)> =
        dashed.iter().filter(|(a, b)| points.iter().any(|(p, r)| seg_dist(*p, *a, *b) <= r + max_t)).take(MAX_NEAR).collect();
    let mut best: Option<(Vec2, Vec2, f64, f64)> = None;
    for (i, (a0, a1)) in near.iter().enumerate() {
        let la = a0.dist(*a1);
        if !(la >= min_len && la.is_finite()) {
            continue;
        }
        let u = (*a1 - *a0) * (1.0 / la);
        for (b0, b1) in near.iter().skip(i + 1) {
            let lb = b0.dist(*b1);
            if !(lb >= min_len && lb.is_finite()) || u.cross((*b1 - *b0) * (1.0 / lb)).abs() > 0.02 {
                continue;
            }
            let t = u.perp().dot(*b0 - *a0);
            if !(t.abs() >= min_t && t.abs() <= max_t) || (u.perp().dot(*b1 - *a0) - t).abs() > 0.25 * min_t {
                continue;
            }
            let (s0, s1) = (u.dot(*b0 - *a0).min(u.dot(*b1 - *a0)), u.dot(*b0 - *a0).max(u.dot(*b1 - *a0)));
            let (o0, o1) = (s0.max(0.0), s1.min(la));
            if o1 - o0 < min_len || o1 - o0 < PAIR_OVERLAP * la.min(lb) {
                continue;
            }
            let mid = u.perp() * (t / 2.0);
            let (c0, c1) = (*a0 + u * o0 + mid, *a0 + u * o1 + mid);
            let Some(dist) = points.iter().filter(|(p, r)| seg_dist(*p, c0, c1) <= r + t.abs()).map(|(p, _)| seg_dist(*p, c0, c1)).reduce(f64::min)
            else {
                continue;
            };
            if best.is_none_or(|b| dist < b.3) {
                best = Some((c0, c1, t.abs(), dist));
            }
        }
    }
    best
}

/// The outline `c0`–`c1` (a wall `t` thick) with each end run on to the wall it stops short of
/// within `reach`: to the face of a wall crossing its line there, or to the end of a wall on its
/// line.
fn run_on(c0: Vec2, c1: Vec2, t: f64, walls: &[PlanWall], reach: f64) -> (Vec2, Vec2) {
    let len = c0.dist(c1);
    if !(len > 1e-9 && reach.is_finite() && reach > 0.0) {
        return (c0, c1);
    }
    let u = (c1 - c0) * (1.0 / len);
    let ahead = |p: Vec2, out: Vec2| -> f64 {
        let mut best: Option<f64> = None;
        for w in walls.iter().take(super::MAX_OBJECTS) {
            let lw = w.a.dist(w.b);
            if lw.is_nan() || lw <= 1e-9 {
                continue;
            }
            let wu = (w.b - w.a) * (1.0 / lw);
            let sin = out.cross(wu);
            let s = if sin.abs() > 0.5 {
                // Crossing: where `p + s·out` meets its near face, the meeting within its length.
                let at = wu.cross(w.a - p) / -sin;
                let along = wu.dot(p + out * at - w.a);
                if along < -w.thickness / 2.0 || along > lw + w.thickness / 2.0 {
                    continue;
                }
                at - w.thickness / 2.0 / sin.abs()
            } else if sin.abs() <= 0.02 && wu.perp().dot(p - w.a).abs() <= w.thickness.max(t) / 2.0 {
                // On its line: the nearer of its ends ahead.
                let (sa, sb) = (out.dot(w.a - p), out.dot(w.b - p));
                if sa.min(sb) <= 0.0 && sa.max(sb) > 0.0 {
                    // It runs past the end already.
                    0.0
                } else {
                    sa.min(sb)
                }
            } else {
                continue;
            };
            if s > 1e-9 && s <= reach && best.is_none_or(|b| s < b) {
                best = Some(s);
            }
        }
        best.unwrap_or(0.0)
    };
    (c0 - u * ahead(c0, u * -1.0), c1 + u * ahead(c1, u))
}

/// How much of `c0`–`c1` (a wall `t` thick) the boxes `spans` (on its line) cover, as a share.
fn covered(c0: Vec2, c1: Vec2, t: f64, spans: &[(Vec2, Vec2)]) -> f64 {
    let len = c0.dist(c1);
    if len.is_nan() || len <= 1e-9 {
        return 0.0;
    }
    let u = (c1 - c0) * (1.0 / len);
    let mut parts: Vec<(f64, f64)> = spans
        .iter()
        .filter(|(a, b)| {
            let l = a.dist(*b);
            l > 1e-9 && u.cross((*b - *a) * (1.0 / l)).abs() <= 0.02 && u.perp().dot(*a - c0).abs() <= t && u.perp().dot(*b - c0).abs() <= t
        })
        .map(|(a, b)| {
            let (x, y) = (u.dot(*a - c0), u.dot(*b - c0));
            (x.min(y).max(0.0), x.max(y).min(len))
        })
        .filter(|(x, y)| y > x)
        .collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut sum, mut upto) = (0.0, 0.0f64);
    for (x, y) in parts {
        let from = x.max(upto);
        if y > from {
            sum += y - from;
        }
        upto = upto.max(y);
    }
    sum / len
}

/// Builds the walls the level's plan notes as above its openings (see the module's note).
/// `segs`: every line on the level; `min_t`/`max_t`: a wall's thickness range; `k` drawing units
/// per inch, `upf` per foot.
#[allow(clippy::too_many_arguments)]
pub(super) fn walls_above(
    d: &Drawing,
    ents: &[&Arc<Entity>],
    segs: &[Seg],
    region: Option<[f64; 4]>,
    spec: Option<&cadaddy_walk3d::BuildingSpec>,
    pl: &mut PlanLevel,
    (min_t, max_t): (f64, f64),
    upf: f64,
) -> Report {
    let mut report = Report::default();
    let k = upf / 12.0;
    let notes = notes_of(ents);
    if notes.is_empty() || !(k.is_finite() && k > 0.0) {
        return report;
    }
    let dashed = super::super::perceive::geometry::dashed_lines(segs, k);
    let cell = notes.iter().map(|n| n.h).fold(0.0, f64::max) * 4.0;
    let leaders = super::super::walltypes::Leaders::of(d, region, &|_| true, cell.max(k));
    let reach = super::super::wallcheck::rules().wall_above_note_reach_ft.max(0.0) * upf;
    let height_words: Vec<Vec<String>> = cadaddy_mepfix::wordrules::words("walls.wall_above_height_words").iter().map(|p| words(p)).collect();
    let mut done: Vec<(Vec2, Vec2)> = Vec::new();
    for note in &notes {
        let mut points = vec![(note.centre, reach.max(note.half_w))];
        points.extend(leaders.tip(note.centre, note.half_w, note.h).map(|p| (p, TIP_REACH_IN * k)));
        let Some((c0, c1, t, _)) = nearest_pair(&dashed, &points, min_t, max_t, MIN_LEN_IN * k) else {
            report.no_outline.push(note.centre);
            continue;
        };
        if done.iter().any(|(a, b)| (a.dist(c0) <= t && b.dist(c1) <= t) || (a.dist(c1) <= t && b.dist(c0) <= t)) {
            continue;
        }
        done.push((c0, c1));
        // The dashes stop a space short of the walls the wall above meets: run on to them.
        let (c0, c1) = run_on(c0, c1, t, &pl.walls, END_REACH_IN * k);
        let top_room = pl.top - pl.z0;
        let noted = height_line(&note.text, &height_words)
            .then(|| super::super::perceive::feet_inches(&note.text))
            .flatten()
            .map(|h| h * k)
            .filter(|h| *h >= MIN_HEAD_IN * k && *h < top_room);
        let head = noted.unwrap_or(pl.door_head);
        // A header built over the gap already (a cased opening's, a door's): it is the wall above,
        // at the note's height where it gives one.
        let headers: Vec<(Vec2, Vec2)> =
            pl.walls.iter().flat_map(|w| w.extra.iter()).filter(|(_, _, lo, _)| *lo > pl.z0 + 1e-6).map(|(a, b, ..)| (*a, *b)).collect();
        if covered(c0, c1, t, &headers) >= 0.5 {
            if let Some(h) = noted {
                for w in &mut pl.walls {
                    let wt = w.thickness.max(t);
                    for x in &mut w.extra {
                        if x.2 > pl.z0 + 1e-6 && covered(x.0, x.1, wt, &[(c0, c1)]) >= 0.5 {
                            x.2 = (pl.z0 + h).min(x.3);
                        }
                    }
                }
            }
            report.headed += 1;
            continue;
        }
        // A wall the plan draws solid along it: nothing to build.
        let bodies: Vec<(Vec2, Vec2)> = pl.walls.iter().filter(|w| w.cuts.is_empty()).map(|w| (w.a, w.b)).collect();
        if covered(c0, c1, t, &bodies) >= 0.5 {
            report.solid += 1;
            continue;
        }
        // The wall it continues: on its line, an end at one of its ends.
        let len = c0.dist(c1);
        let u = (c1 - c0) * (1.0 / len.max(1e-12));
        let like = pl
            .walls
            .iter()
            .filter(|w| {
                let lw = w.a.dist(w.b);
                lw > 1e-9 && u.cross((w.b - w.a) * (1.0 / lw)).abs() <= 0.02 && {
                    let off = w.thickness.max(t) / 2.0;
                    u.perp().dot(w.a - c0).abs() <= off && u.perp().dot(w.b - c0).abs() <= off
                }
            })
            .map(|w| (w, [w.a, w.b].iter().flat_map(|e| [e.dist(c0), e.dist(c1)]).fold(f64::INFINITY, f64::min)))
            .filter(|(w, gap)| *gap <= w.thickness.max(t) + 2.0 * k)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(w, _)| w);
        // The type the note names (a type of the legend among its words).
        let note_words = words(&note.text);
        let named = spec.and_then(|sp| {
            sp.wall_types
                .iter()
                .find(|ty| ty.name.chars().any(|c| c.is_ascii_digit()) && note_words.iter().any(|w| w.eq_ignore_ascii_case(ty.name.trim())))
        });
        let wall = PlanWall {
            a: c0,
            b: c1,
            thickness: like.map_or(t, |w| w.thickness),
            top: like.map_or(pl.top, |w| w.top),
            source: note.handle,
            cuts: vec![Cut { s0: 0.0, s1: len, window: false, head: Some(head), sill: None, lift: 0.0 }],
            extra: Vec::new(),
            wall_type: named.map(|ty| ty.name.clone()).or_else(|| like.and_then(|w| w.wall_type.clone())),
            fixed_top: like.is_some_and(|w| w.fixed_top),
            head: like.and_then(|w| w.head.clone()),
            basis: Some(if noted.is_some() { NOTED_HEAD_WHY } else { DOOR_HEAD_WHY }),
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        if pl.walls.len() < super::MAX_OBJECTS {
            pl.walls.push(wall);
            report.built.push((c0, c1, head, noted.is_some()));
        }
    }
    report
}

/// The level's note on what [`walls_above`] did, if anything.
pub(super) fn notes(level: &str, r: &Report, k: f64, upf: f64) -> Vec<String> {
    let mut out = Vec::new();
    if !r.built.is_empty() {
        let listed: Vec<String> = r
            .built
            .iter()
            .take(MAX_LISTED)
            .map(|(a, b, head, noted)| {
                format!(
                    "({:.0},{:.0})-({:.0},{:.0}) {:.0} in wide from {:.2} ft ({})",
                    a.x,
                    a.y,
                    b.x,
                    b.y,
                    a.dist(*b) / k,
                    head / upf,
                    if *noted { "the note's height" } else { "door head, inferred" }
                )
            })
            .collect();
        out.push(format!(
            "{level}: {} dashed outlines noted as wall or soffit above an opening built as walls from the opening's head up, the opening below left open: {}{}.",
            r.built.len(),
            listed.join(", "),
            if r.built.len() > listed.len() { ", …" } else { "" }
        ));
    }
    if r.headed > 0 {
        out.push(format!(
            "{level}: {} dashed outlines noted as wall above lie over a gap with a header already (a cased opening, a door): the header is the wall above, at the note's height where it gives one.",
            r.headed
        ));
    }
    if r.solid > 0 {
        out.push(format!("{level}: {} dashed outlines noted as wall above lie on a wall the plan draws solid there: nothing more built.", r.solid));
    }
    if !r.no_outline.is_empty() {
        let listed: Vec<String> = r.no_outline.iter().take(MAX_LISTED).map(|p| format!("({:.0},{:.0})", p.x, p.y)).collect();
        out.push(format!(
            "{level}: {} notes of wall or soffit above with no dashed pair of lines a wall's thickness apart by them (or where their leader lands): not built, listed for review: {}{}.",
            r.no_outline.len(),
            listed.join(", "),
            if r.no_outline.len() > listed.len() { ", …" } else { "" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(t: &str) -> Vec<String> {
        words(t)
    }

    #[test]
    fn a_note_says_wall_above_word_for_word_and_never_after_no() {
        let phrases = vec![ws("WALL ABOVE"), ws("SOFFIT ABOVE")];
        assert!(says_wall_above(&ws("Line of wall above"), &phrases));
        assert!(says_wall_above(&ws("SOFFIT ABOVE @ 7'-6\" A.F.F."), &phrases));
        assert!(!says_wall_above(&ws("NO WALL ABOVE"), &phrases));
        assert!(!says_wall_above(&ws("WALL BELOW, BEAM ABOVE"), &phrases));
        assert!(!says_wall_above(&ws(""), &phrases));
    }

    #[test]
    fn a_line_under_the_note_gives_its_height_only_when_marked_as_one() {
        let hw = vec![ws("AT"), ws("A.F.F.")];
        assert!(height_line("AT 7'-6\" A.F.F.", &hw));
        assert!(height_line("@ 8'-0\"", &hw));
        assert!(!height_line("9'-0\" CLG", &hw), "a ceiling height printed under");
        assert!(!height_line("AT CORRIDOR", &hw), "no figure");
    }

    #[test]
    fn a_dashed_pair_by_the_note_is_its_outline_and_a_single_line_is_none() {
        let v = Vec2::new;
        // Two dashed lines 6" apart over x 0–72, a third far off.
        let dashed = vec![(v(0.0, 0.0), v(72.0, 0.0)), (v(0.0, 6.0), v(72.0, 6.0)), (v(0.0, 300.0), v(72.0, 300.0))];
        let got = nearest_pair(&dashed, &[(v(36.0, 30.0), 72.0)], 2.5, 20.0, 12.0);
        let (c0, c1, t, _) = got.unwrap_or((v(0.0, 0.0), v(0.0, 0.0), 0.0, 0.0));
        assert!((t - 6.0).abs() < 1e-9 && (c0.y - 3.0).abs() < 1e-9 && (c1.x - c0.x).abs() > 71.9, "{got:?}");
        // One line alone, or two too far apart for a wall: no outline.
        assert!(nearest_pair(&dashed[..1], &[(v(36.0, 30.0), 72.0)], 2.5, 20.0, 12.0).is_none());
        let wide = vec![(v(0.0, 0.0), v(72.0, 0.0)), (v(0.0, 36.0), v(72.0, 36.0))];
        assert!(nearest_pair(&wide, &[(v(36.0, 18.0), 72.0)], 2.5, 20.0, 12.0).is_none());
        // Out of the note's reach: none.
        assert!(nearest_pair(&dashed[..2], &[(v(36.0, 200.0), 72.0)], 2.5, 20.0, 12.0).is_none());
    }

    fn wall(a: Vec2, b: Vec2) -> PlanWall {
        PlanWall {
            a,
            b,
            thickness: 6.0,
            top: 112.8,
            source: Handle(1),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        }
    }

    #[test]
    fn an_outline_runs_on_to_the_walls_it_stops_short_of() {
        let v = Vec2::new;
        // A wall across at y 357 (face 354), the partition on the line ending at y 270.
        let walls = [wall(v(0.0, 357.0), v(288.0, 357.0)), wall(v(144.0, 0.0), v(144.0, 270.0))];
        let (a, b) = run_on(v(144.0, 276.0), v(144.0, 351.0), 6.0, &walls, 12.0);
        assert!((a.y - 270.0).abs() < 1e-9 && (b.y - 354.0).abs() < 1e-9, "{a:?} {b:?}");
        // Farther than the reach: left where the dashes end.
        let (a, b) = run_on(v(144.0, 290.0), v(144.0, 330.0), 6.0, &walls, 12.0);
        assert!((a.y - 290.0).abs() < 1e-9 && (b.y - 330.0).abs() < 1e-9, "{a:?} {b:?}");
    }

    #[test]
    fn coverage_counts_overlaps_once_and_only_on_the_line() {
        let v = Vec2::new;
        let spans = [(v(0.0, 0.0), v(40.0, 0.0)), (v(20.0, 1.0), v(60.0, 1.0)), (v(0.0, 30.0), v(100.0, 30.0))];
        assert!((covered(v(0.0, 0.0), v(100.0, 0.0), 6.0, &spans) - 0.6).abs() < 1e-9);
        assert_eq!(covered(v(0.0, 0.0), v(0.0, 0.0), 6.0, &spans), 0.0);
    }
}
