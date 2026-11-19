//! Window and storefront types drawn as elevations (Q6711).
//!
//! A set types its windows on a window schedule (a table: mark, width, height, sill), or draws
//! each type as an elevation: a graphical schedule or a storefront elevation sheet, each type with
//! its mark under it (or in a tag in it), its overall width dimensioned along it and its overall
//! height beside it. [`elevation_types`] reads the second kind:
//!
//! - a dimension is a length figure written along a line of its own direction, the line about as
//!   long as the figure says at the scale the sheet's other dimensions agree on (so a note, a
//!   level mark or a figure off its line is no dimension);
//! - a type's outline is the box an across dimension (above or below it) and an up dimension
//!   (beside it) bound; the outermost pair (the largest box) is the type's overall size;
//! - a type's mark is a window mark (`W-4`, `SF2`), a type title's (`WINDOW TYPE 3`), else a
//!   tag's (a short mark in a small closed outline, printed once or twice on the sheet), in the
//!   box or just under or over it; each box goes to the mark nearest it;
//! - a type standing on a floor mark (`LEVEL 1`, `T.O. SLAB`) at its bottom starts at the floor
//!   (its sill is 0), one over an up dimension down to a floor mark sits that high; one whose
//!   sheet or label says storefront is a storefront.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::wordrules;
use cadaddy_walk3d::{FamilyKind, ScheduleRow};

/// Texts read off one sheet, at most (hostile files).
const MAX_TEXTS: usize = 20_000;
/// Dimensions kept off one sheet, at most.
const MAX_DIMS: usize = 2_000;
/// Marks looked at on one sheet, at most.
const MAX_MARKS: usize = 400;
/// Closed outlines (tag shapes) looked at, at most.
const MAX_SHAPES: usize = 20_000;
/// Line segments looked at, at most.
const MAX_SEGS: usize = 200_000;
/// A window type's width or height, inches: at least a foot, at most 60 feet.
const MIN_TYPE_IN: f64 = 12.0;
const MAX_TYPE_IN: f64 = 720.0;
/// Dimensions at least this long (inches) set the sheet's scale (short ones are mostly their
/// lines' overrun past the ticks).
const SCALE_DIM_IN: f64 = 24.0;
/// A dimension's line within this share of the length its figure gives at the sheet's scale.
const SCALE_TOL: f64 = 0.15;
/// How many times a tag's mark may be printed on the sheet and still name a type (a type is
/// drawn once; a glass or safety mark is printed on every pane).
const MAX_TAG_REPEATS: usize = 2;
/// A letter's width for its height, about (a text's middle along its baseline).
const CHAR_WIDTH: f64 = 0.7;

/// A text on the sheet: its lettering, its insertion point, height and angle (radians).
#[derive(Clone, Debug)]
struct Txt {
    value: String,
    at: Vec2,
    h: f64,
    angle: f64,
}

impl Txt {
    fn dir(&self) -> Vec2 {
        Vec2::new(self.angle.cos(), self.angle.sin())
    }
    /// The middle of its lettering.
    fn mid(&self) -> Vec2 {
        let n = self.value.chars().count() as f64;
        self.at + self.dir() * (0.5 * CHAR_WIDTH * self.h * n) + self.dir().perp() * (0.5 * self.h)
    }
    fn upright(&self) -> bool {
        self.angle.sin().abs() < 0.05 && self.angle.cos() > 0.0
    }
}

/// A dimension: its figure (inches), its line's ends on the sheet, across (`true`) or up, and the
/// way to the object it measures (its extension lines run that way; zero when they don't say).
#[derive(Clone, Copy, Debug)]
struct Dim {
    value: f64,
    a: Vec2,
    b: Vec2,
    across: bool,
    text_h: f64,
    toward: Vec2,
}

/// A type's outline: the box an across and an up dimension bound, and their figures.
#[derive(Clone, Copy, Debug)]
struct TypeBox {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    width_in: f64,
    height_in: f64,
    text_h: f64,
}

impl TypeBox {
    fn area(&self) -> f64 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }
    /// How far `p` is from the box (0 inside).
    fn dist(&self, p: Vec2) -> f64 {
        let dx = (self.x0 - p.x).max(p.x - self.x1).max(0.0);
        let dy = (self.y0 - p.y).max(p.y - self.y1).max(0.0);
        dx.hypot(dy)
    }
}

/// A length written as a dimension's figure, inches: `10' - 7"`, `12'-0" R.O.`, `2' - 6 1/2"`,
/// `48" R.O.`, `47-1/2"`, `8'`. The figure starts the text; words may follow it after a space
/// (`R.O.`). `None` for anything else (`UNIT SIZE 47-1/2"`, `LEVEL 1`, `3`).
pub(crate) fn length_in(s: &str) -> Option<f64> {
    let b: Vec<char> = s.trim().chars().take(64).collect();
    let mut i = 0usize;
    let first = number(&b, &mut i)?;
    let total = match b.get(i) {
        Some('\'') => {
            i += 1;
            let mut j = i;
            while matches!(b.get(j), Some(' ' | '-')) {
                j += 1;
            }
            if b.get(j).is_some_and(char::is_ascii_digit) {
                let inch = number(&b, &mut j)?;
                let frac = fraction(&b, &mut j);
                if b.get(j) == Some(&'"') {
                    j += 1;
                }
                i = j;
                first * 12.0 + inch + frac
            } else {
                first * 12.0
            }
        }
        _ => {
            let frac = fraction(&b, &mut i);
            if b.get(i) != Some(&'"') {
                return None;
            }
            i += 1;
            first + frac
        }
    };
    if b.get(i).is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    (total.is_finite() && total > 0.0).then_some(total)
}

/// Digits (with a decimal point) at `i`, moving past them.
fn number(b: &[char], i: &mut usize) -> Option<f64> {
    let start = *i;
    while b.get(*i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
        *i += 1;
    }
    let s: String = b.get(start..*i)?.iter().collect();
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A fraction of an inch at `i` (` 1/2`, `-1/2`), moving past it; 0 (and `i` kept) when there is
/// none.
fn fraction(b: &[char], i: &mut usize) -> f64 {
    let mut j = *i;
    if matches!(b.get(j), Some(' ' | '-')) {
        j += 1;
    }
    let Some(n) = number(b, &mut j) else { return 0.0 };
    if b.get(j) != Some(&'/') {
        return 0.0;
    }
    j += 1;
    let Some(d) = number(b, &mut j).filter(|d| *d > 0.0) else { return 0.0 };
    *i = j;
    n / d
}

/// The sheet's texts.
fn sheet_texts(d: &Drawing) -> Vec<Txt> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= MAX_TEXTS {
            break;
        }
        let (value, at, h, angle) = match &e.kind {
            EntityKind::Text(t) => (t.value.trim().to_string(), t.insert.xy(), t.height, t.rotation),
            EntityKind::MText(t) => {
                (cadaddy_fonts::plain_text(&t.contents).split_whitespace().collect::<Vec<_>>().join(" "), t.insert.xy(), t.height, t.rotation)
            }
            _ => continue,
        };
        if value.is_empty() || !at.is_finite() || !(h.is_finite() && h > 0.0) || !angle.is_finite() {
            continue;
        }
        out.push(Txt { value, at, h, angle });
    }
    out
}

/// The line a dimension's figure `t` is written on: the longest run of lines along it just under
/// (or through) its lettering that passes its middle, cut at the ticks (or extension lines)
/// nearest the figure either side; its ends on the sheet.
fn dim_line(t: &Txt, segs: &[(Vec2, Vec2)]) -> Option<(Vec2, Vec2, Vec2)> {
    let (u, v) = (t.dir(), t.dir().perp());
    let n = t.value.chars().count() as f64;
    let len = CHAR_WIDTH * t.h * n;
    let s_mid = 0.5 * len;
    // Lines along the figure in its band, in its own frame: (offset across, from, to).
    let mut along: Vec<(f64, f64, f64)> = segs
        .iter()
        .filter_map(|(p, q)| {
            let (sp, tp) = (u.dot(*p - t.at), v.dot(*p - t.at));
            let (sq, tq) = (u.dot(*q - t.at), v.dot(*q - t.at));
            let off = 0.5 * (tp + tq);
            ((tp - tq).abs() <= 0.1 * t.h && (-2.5 * t.h..=1.5 * t.h).contains(&off) && (sp - sq).abs() > 0.5 * t.h)
                .then(|| (off, sp.min(sq), sp.max(sq)))
        })
        .collect();
    along.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    // Runs at one offset, pieces joined across a gap the figure's width (a line broken round
    // its figure).
    let gap = len + 2.0 * t.h;
    let mut best: Option<(f64, f64, f64)> = None;
    let mut i = 0;
    while i < along.len() {
        let Some(&(off, _, _)) = along.get(i) else { break };
        let mut level: Vec<(f64, f64)> = Vec::new();
        while let Some(&(o, s0, s1)) = along.get(i) {
            if (o - off).abs() > 0.2 * t.h {
                break;
            }
            level.push((s0, s1));
            i += 1;
        }
        level.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut run: Option<(f64, f64)> = None;
        for (s0, s1) in level {
            run = match run {
                Some((r0, r1)) if s0 <= r1 + gap => Some((r0, r1.max(s1))),
                Some((r0, r1)) => {
                    if r0 <= s_mid && r1 >= s_mid && best.is_none_or(|b| r1 - r0 > b.2 - b.1) {
                        best = Some((off, r0, r1));
                    }
                    Some((s0, s1))
                }
                None => Some((s0, s1)),
            };
        }
        if let Some((r0, r1)) = run
            && r0 <= s_mid
            && r1 >= s_mid
            && best.is_none_or(|b| r1 - r0 > b.2 - b.1)
        {
            best = Some((off, r0, r1));
        }
    }
    let (off, r0, r1) = best?;
    // The dimension's own stretch of the run: between the ticks or extension lines nearest its
    // figure either side (a chain of dimensions shares one line, each figure between its ticks).
    let (mut s0, mut s1) = (r0, r1);
    // Each tick's or extension line's place along the run and its reach either side of it.
    let mut stops: Vec<(f64, f64, f64)> = Vec::new();
    for (p, q) in segs {
        let (sp, tp) = (u.dot(*p - t.at), v.dot(*p - t.at) - off);
        let (sq, tq) = (u.dot(*q - t.at), v.dot(*q - t.at) - off);
        if (tp - tq).abs() <= 0.3 * t.h {
            continue;
        }
        let at = if tp * tq <= 0.0 {
            sp + (sq - sp) * (-tp / (tq - tp))
        } else if tp.abs().min(tq.abs()) <= 0.3 * t.h {
            if tp.abs() <= tq.abs() { sp } else { sq }
        } else {
            continue;
        };
        if !at.is_finite() || at < r0 - t.h || at > r1 + t.h {
            continue;
        }
        if stops.len() < MAX_DIMS {
            stops.push((at, tp.min(tq), tp.max(tq)));
        }
        if at < s_mid - 0.5 * len && at > s0 {
            s0 = at;
        } else if at > s_mid + 0.5 * len && at < s1 {
            s1 = at;
        }
    }
    // The extension lines at its ends run from the line to the object: the side they reach
    // farther (twice as far) is the object's.
    let at_ends = stops.iter().filter(|(at, ..)| (at - s0).abs().min((at - s1).abs()) <= 0.5 * t.h);
    let (neg, pos) = at_ends.fold((0.0, 0.0), |(n, p), (_, lo, hi)| (n + (-lo).max(0.0), p + hi.max(0.0)));
    let side = if neg > 2.0 * pos {
        -1.0
    } else if pos > 2.0 * neg {
        1.0
    } else {
        0.0
    };
    Some((t.at + u * s0 + v * off, t.at + u * s1 + v * off, v * side))
}

/// The sheet's dimensions of a window type's size: length figures across or up the sheet on a
/// line as long as the figure says at the scale most of the sheet's long dimensions agree on.
fn dimensions(texts: &[Txt], segs: &[(Vec2, Vec2)]) -> Vec<Dim> {
    let mut found: Vec<(Dim, f64)> = Vec::new();
    for t in texts {
        let (c, s) = (t.angle.cos(), t.angle.sin());
        let across = c.abs() > 0.998;
        if !across && s.abs() <= 0.998 {
            continue;
        }
        let Some(value) = length_in(&t.value).filter(|v| (MIN_TYPE_IN..=MAX_TYPE_IN).contains(v)) else { continue };
        let Some((a, b, toward)) = dim_line(t, segs) else { continue };
        let ratio = a.dist(b) / value;
        if ratio.is_finite() && ratio > 0.0 {
            found.push((Dim { value, a, b, across, text_h: t.h, toward }, ratio));
        }
        if found.len() >= MAX_DIMS {
            break;
        }
    }
    let mut ratios: Vec<f64> = found.iter().filter(|(d, _)| d.value >= SCALE_DIM_IN).map(|(_, r)| *r).collect();
    ratios.sort_by(f64::total_cmp);
    let Some(scale) = ratios.get(ratios.len() / 2).copied() else { return Vec::new() };
    found.into_iter().filter(|(_, r)| (r / scale - 1.0).abs() <= SCALE_TOL).map(|(d, _)| d).collect()
}

/// The boxes an across dimension (just above or below) and an up dimension (just beside) bound,
/// each dimension on the side of the box its extension lines run toward.
fn type_boxes(dims: &[Dim]) -> Vec<TypeBox> {
    let mut out = Vec::new();
    let across: Vec<&Dim> = dims.iter().filter(|d| d.across).collect();
    let up: Vec<&Dim> = dims.iter().filter(|d| !d.across).collect();
    for h in &across {
        let (x0, x1, yh) = (h.a.x.min(h.b.x), h.a.x.max(h.b.x), 0.5 * (h.a.y + h.b.y));
        let w = x1 - x0;
        for v in &up {
            let (y0, y1, xv) = (v.a.y.min(v.b.y), v.a.y.max(v.b.y), 0.5 * (v.a.x + v.b.x));
            let ht = y1 - y0;
            let reach_v = (0.6 * ht).max(15.0 * h.text_h);
            let reach_h = (0.6 * w).max(15.0 * v.text_h);
            let above = yh >= y1 - 0.05 * ht && yh <= y1 + reach_v && h.toward.y <= 0.0;
            let below = yh <= y0 + 0.05 * ht && yh >= y0 - reach_v && h.toward.y >= 0.0;
            let left = xv <= x0 + 0.05 * w && xv >= x0 - reach_h && v.toward.x >= 0.0;
            let right = xv >= x1 - 0.05 * w && xv <= x1 + reach_h && v.toward.x <= 0.0;
            if (above || below) && (left || right) {
                out.push(TypeBox { x0, x1, y0, y1, width_in: h.value, height_in: v.value, text_h: h.text_h.max(v.text_h) });
            }
        }
        if out.len() >= MAX_DIMS * 4 {
            break;
        }
    }
    out
}

/// A type mark a title names: `WINDOW TYPE 3` → `3` (rule data `openings.type_title_words`).
fn titled_mark(t: &str) -> Option<String> {
    let u = t.trim().to_ascii_uppercase();
    wordrules::words("openings.type_title_words").iter().find_map(|w| {
        let rest = u.strip_prefix(&w.to_ascii_uppercase())?.trim();
        let mark = rest.split_whitespace().next()?;
        (rest.split_whitespace().count() == 1 && super::schedules::mark_like(mark)).then(|| mark.to_string())
    })
}

/// The sheet's type marks and where they are: window marks and type titles; else (none of those)
/// the tags' marks printed at most twice, never a glass mark or a callout bubble's number.
fn type_marks(d: &Drawing, texts: &[Txt], segs: &[(Vec2, Vec2)]) -> Vec<(String, Vec2, f64)> {
    let mut named: Vec<(String, Vec2, f64)> = texts
        .iter()
        .filter(|t| t.upright())
        .filter_map(|t| {
            let v = t.value.trim();
            if super::wallgen::window_mark_by_prefix(v) {
                return Some((v.to_ascii_uppercase(), t.mid(), t.h));
            }
            titled_mark(v).map(|m| (m, t.mid(), t.h))
        })
        .take(MAX_MARKS)
        .collect();
    if !named.is_empty() {
        return named;
    }
    // Small closed outlines: circles and closed polylines (their middle, their half size).
    let mut shapes: Vec<(Vec2, f64)> = Vec::new();
    for e in d.model.iter() {
        if shapes.len() >= MAX_SHAPES {
            break;
        }
        match &e.kind {
            EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => shapes.push((c.center.xy(), c.radius)),
            EntityKind::LwPolyline(p) if p.closed && p.vertices.len() >= 3 => {
                let b = cadaddy_geom::Bounds2::from_points(p.vertices.iter().map(|v| v.p));
                if !b.is_empty() {
                    shapes.push((b.center(), 0.5 * b.width().max(b.height())));
                }
            }
            _ => {}
        }
    }
    let not_marks = wordrules::words("openings.not_type_mark_prefixes");
    let mut tagged: Vec<(String, Vec2, f64, usize)> = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let v = t.value.trim();
        if !t.upright() || !super::schedules::mark_like(v) || not_marks.iter().any(|p| v.to_ascii_uppercase().starts_with(p)) {
            continue;
        }
        let m = t.mid();
        // The tag's outline: the smallest one round its lettering, no more than a few letters
        // high (a circle or a closed outline, else lines shutting it in on all four sides: a
        // hexagon drawn a side at a time); a callout bubble also holds a sheet number (another
        // text in it).
        let half = 0.5 * CHAR_WIDTH * t.h * v.chars().count() as f64;
        let outline =
            shapes.iter().filter(|(c, r)| *r <= 3.0 * t.h && *r >= 0.5 * t.h && c.dist(m) <= *r).min_by(|a, b| a.1.total_cmp(&b.1)).copied();
        let Some((c, r)) = outline.or_else(|| shut_in(m, half + 2.0 * t.h, 2.5 * t.h, segs).map(|r| (m, r))) else {
            continue;
        };
        let crowded = texts.iter().enumerate().any(|(j, o)| j != i && o.mid().dist(c) <= r);
        if !crowded {
            tagged.push((v.to_ascii_uppercase(), m, t.h, i));
        }
        if tagged.len() >= MAX_MARKS {
            break;
        }
    }
    let count = |m: &str| tagged.iter().filter(|x| x.0 == m).count();
    named = tagged.iter().filter(|x| count(&x.0) <= MAX_TAG_REPEATS).map(|x| (x.0.clone(), x.1, x.2)).collect();
    named
}

/// Whether lines shut `m` in on all four sides, within `across` left and right and `up` above
/// and below: the farthest of the four (a tag's size), or `None`.
fn shut_in(m: Vec2, across: f64, up: f64, segs: &[(Vec2, Vec2)]) -> Option<f64> {
    let mut near = [f64::INFINITY; 4];
    for (p, q) in segs {
        if p.x.min(q.x) > m.x + across || p.x.max(q.x) < m.x - across || p.y.min(q.y) > m.y + up || p.y.max(q.y) < m.y - up {
            continue;
        }
        if (p.y - m.y) * (q.y - m.y) <= 0.0 && (q.y - p.y).abs() > 1e-12 {
            let d = p.x + (q.x - p.x) * (m.y - p.y) / (q.y - p.y) - m.x;
            if d > 0.0 {
                near[0] = near[0].min(d);
            } else if d < 0.0 {
                near[1] = near[1].min(-d);
            }
        }
        if (p.x - m.x) * (q.x - m.x) <= 0.0 && (q.x - p.x).abs() > 1e-12 {
            let d = p.y + (q.y - p.y) * (m.x - p.x) / (q.x - p.x) - m.y;
            if d > 0.0 {
                near[2] = near[2].min(d);
            } else if d < 0.0 {
                near[3] = near[3].min(-d);
            }
        }
    }
    let [r, l, t, b] = near;
    (r <= across && l <= across && t <= up && b <= up).then(|| r.max(l).max(t).max(b))
}

/// The boxes no other holds (a type's overall outline, not a pane's or a sill's inside it).
fn outermost(boxes: Vec<TypeBox>) -> Vec<TypeBox> {
    let mut out: Vec<TypeBox> = Vec::new();
    for b in &boxes {
        let tol = 2.0 * b.text_h;
        let held = boxes.iter().any(|o| o.area() > b.area() && o.x0 - tol <= b.x0 && b.x1 <= o.x1 + tol && o.y0 - tol <= b.y0 && b.y1 <= o.y1 + tol);
        let same =
            out.iter().any(|o| (o.x0 - b.x0).abs() < 1e-9 && (o.x1 - b.x1).abs() < 1e-9 && (o.y0 - b.y0).abs() < 1e-9 && (o.y1 - b.y1).abs() < 1e-9);
        if !held && !same {
            out.push(*b);
        }
    }
    out
}

/// The window types a sheet draws as elevations (`title`: the sheet's title): each mark's width
/// and height (its outermost dimensions), its sill 0 when it stands on a floor mark, a storefront
/// frame when the sheet or its label says storefront. Sorted by mark; each mark once.
pub(crate) fn elevation_types(d: &Drawing, title: &str) -> Vec<ScheduleRow> {
    let texts = sheet_texts(d);
    let segs: Vec<(Vec2, Vec2)> = super::gridtable::segments(d).into_iter().filter(|(a, b)| a.is_finite() && b.is_finite()).take(MAX_SEGS).collect();
    let dims = dimensions(&texts, &segs);
    let boxes = type_boxes(&dims);
    if boxes.is_empty() {
        return Vec::new();
    }
    let boxes = outermost(boxes);
    let marks = type_marks(d, &texts, &segs);
    let storefront_words = wordrules::words("openings.storefront_words");
    let says_storefront = |t: &str| {
        let u = t.to_ascii_uppercase();
        storefront_words.iter().find(|w| u.contains(&w.to_ascii_uppercase())).map(|w| w.to_string())
    };
    let sheet_storefront = says_storefront(title);
    let floor_words = wordrules::words("openings.floor_mark_words");
    // Each mark's type: the outline nearest it that it is in or under or over (a label may sit
    // a little to one side, a raised window's well above it), by how far, then how near its
    // middle; a box is the nearest mark's.
    let picks: Vec<Option<(f64, f64, usize)>> = marks
        .iter()
        .map(|(_, m, h)| {
            boxes
                .iter()
                .enumerate()
                .filter_map(|(bi, b)| {
                    let (w, ht) = (b.x1 - b.x0, b.y1 - b.y0);
                    let margin = (0.15 * w).max(5.0 * h);
                    let d = b.dist(*m);
                    (m.x >= b.x0 - margin && m.x <= b.x1 + margin && d <= ht.max(30.0 * b.text_h)).then(|| (d, (m.x - 0.5 * (b.x0 + b.x1)).abs(), bi))
                })
                .min_by(|a, c| a.0.total_cmp(&c.0).then(a.1.total_cmp(&c.1)))
        })
        .collect();
    let mut rows: Vec<ScheduleRow> = Vec::new();
    for (mi, (mark, at, _)) in marks.iter().enumerate() {
        if rows.iter().any(|r| r.mark == *mark) {
            continue;
        }
        let Some((d, off, bi)) = picks.get(mi).copied().flatten() else { continue };
        let nearer = picks.iter().enumerate().any(|(mj, p)| mj != mi && p.is_some_and(|(d2, off2, b2)| b2 == bi && (d2, off2) < (d, off)));
        let Some(b) = boxes.get(bi).filter(|_| !nearer) else { continue };
        let w = b.x1 - b.x0;
        // A floor mark at height `y` by the type (`LEVEL 1`, `T.O. SLAB`).
        let floor_at = |y: f64| {
            texts.iter().any(|t| {
                let u = t.value.trim().to_ascii_uppercase();
                let m = t.mid();
                t.upright()
                    && floor_words.iter().any(|f| u.starts_with(&f.to_ascii_uppercase()))
                    && (m.y - y).abs() <= (0.12 * (b.y1 - b.y0)).max(4.0 * t.h)
                    && m.x >= b.x0 - 0.3 * w
                    && m.x <= b.x1 + 0.6 * w
            })
        };
        // Its sill: 0 standing on a floor mark, else an up dimension stacked under it (its top at
        // the type's bottom) down to a floor mark.
        let sill_in = if floor_at(b.y0) {
            Some(0.0)
        } else {
            dims.iter()
                .filter(|d| !d.across)
                .find(|d| {
                    let (lo, hi, x) = (d.a.y.min(d.b.y), d.a.y.max(d.b.y), 0.5 * (d.a.x + d.b.x));
                    (hi - b.y0).abs() <= 2.0 * d.text_h && x >= b.x0 - 0.6 * w && x <= b.x1 + 0.6 * w && floor_at(lo)
                })
                .map(|d| d.value)
        };
        // Its label: the texts by its mark (a frame's name under it).
        let label = texts
            .iter()
            .filter(|t| t.upright() && t.mid().dist(*at) <= 6.0 * t.h)
            .find_map(|t| says_storefront(&t.value))
            .or_else(|| sheet_storefront.clone());
        rows.push(ScheduleRow {
            kind: FamilyKind::Window,
            mark: mark.clone(),
            width_in: Some(b.width_in),
            height_in: Some(b.height_in),
            sill_ft: sill_in.map(|v| v / 12.0),
            head_ft: None,
            kind_type: None,
            frame: label,
            fire_rating: None,
            hardware: None,
        });
    }
    rows.sort_by(|a, b| a.mark.cmp(&b.mark));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_figures() {
        assert_eq!(length_in("10' - 7\" R.O."), Some(127.0));
        assert_eq!(length_in("12'-0\""), Some(144.0));
        assert_eq!(length_in("2' - 6 1/2\""), Some(30.5));
        assert_eq!(length_in("4' -0\""), Some(48.0));
        assert_eq!(length_in("48\" R.O."), Some(48.0));
        assert_eq!(length_in("47-1/2\""), Some(47.5));
        assert_eq!(length_in("8'"), Some(96.0));
        assert_eq!(length_in("28' - 1 7/8\""), Some(337.875));
        for no in ["UNIT SIZE 47-1/2\"", "LEVEL 1", "3", "W-4", "100'- 0\"X", "", "1/2\" = 1'-0\"x"] {
            assert_eq!(length_in(no), None, "{no}");
        }
    }
}
