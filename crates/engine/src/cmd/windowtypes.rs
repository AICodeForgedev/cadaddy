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
    /// Its sill, inches, when an up dimension stacked under it reaches the bottom of an overall
    /// one beside it (the overall measures the floor to the head, [`heads_over_sills`]).
    sill_in: Option<f64>,
    /// Where its up dimension's line is across the sheet.
    up_x: f64,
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
        if value.is_empty() || !at.is_finite() || !h.is_finite() || h <= 0.0 || !angle.is_finite() {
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
/// each dimension on the side of the box its extension lines run toward. An across dimension no
/// up one bounds (Q6931: a storefront elevation dimensioned only across, its height the same as
/// its neighbours') bounds the outline whose jambs stand at its two ends, its height measured at
/// the scale the dimension itself gives ([`measured_box`]).
fn type_boxes(dims: &[Dim], segs: &[(Vec2, Vec2)]) -> Vec<TypeBox> {
    let mut out = Vec::new();
    let across: Vec<&Dim> = dims.iter().filter(|d| d.across).collect();
    let up: Vec<&Dim> = dims.iter().filter(|d| !d.across).collect();
    for h in &across {
        let before = out.len();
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
                out.push(TypeBox { x0, x1, y0, y1, width_in: h.value, height_in: v.value, text_h: h.text_h.max(v.text_h), sill_in: None, up_x: xv });
            }
        }
        if out.len() == before
            && let Some(b) = measured_box(h, segs)
        {
            out.push(b);
        }
        if out.len() >= MAX_DIMS * 4 {
            break;
        }
    }
    out
}

/// A jamb under an across dimension stands within this share of its length of the dimension's end.
const JAMB_END_SHARE: f64 = 0.02;
/// The two jambs of one outline are as long as each other within this share.
const JAMB_MATCH: f64 = 0.05;
/// A jamb starts within this many of the dimension's letter heights of its line, at most
/// (its extension lines between).
const JAMB_REACH_TEXT: f64 = 15.0;

/// The outline an across dimension `h` bounds with no up dimension of its own (Q6931): the
/// longest line running up the sheet, on the side its extension lines run toward, at each of its
/// ends; both as long within [`JAMB_MATCH`], the height theirs at the dimension's own scale
/// (its line's length over its figure). None when either end has no such line.
fn measured_box(h: &Dim, segs: &[(Vec2, Vec2)]) -> Option<TypeBox> {
    let (x0, x1, yh) = (h.a.x.min(h.b.x), h.a.x.max(h.b.x), 0.5 * (h.a.y + h.b.y));
    let w = x1 - x0;
    let per_in = w / h.value;
    if !(per_in.is_finite() && per_in > 0.0 && w > 0.0) {
        return None;
    }
    let side = if h.toward.y < 0.0 {
        -1.0
    } else if h.toward.y > 0.0 {
        1.0
    } else {
        return None;
    };
    let reach = JAMB_REACH_TEXT * h.text_h;
    // The longest up line at `x`: its near end (to the dimension) and far end, as heights.
    let jamb = |x: f64| -> Option<(f64, f64)> {
        segs.iter()
            .filter(|(a, b)| (a.x - b.x).abs() <= 1e-6 * w.max(1.0) + 0.01 * h.text_h && (0.5 * (a.x + b.x) - x).abs() <= JAMB_END_SHARE * w)
            .map(|(a, b)| {
                let (n, f) = if side < 0.0 { (a.y.max(b.y), a.y.min(b.y)) } else { (a.y.min(b.y), a.y.max(b.y)) };
                (n, f)
            })
            .filter(|(n, f)| (side * (n - yh)) >= -0.5 * h.text_h && side * (n - yh) <= reach && side * (f - n) > 0.0)
            .max_by(|a, b| (a.1 - a.0).abs().total_cmp(&(b.1 - b.0).abs()))
    };
    let (l, r) = (jamb(x0)?, jamb(x1)?);
    let (ll, rl) = ((l.1 - l.0).abs(), (r.1 - r.0).abs());
    if ll.min(rl) <= 0.0 || (ll - rl).abs() > JAMB_MATCH * ll.max(rl) {
        return None;
    }
    let ht = ll.min(rl);
    let height_in = ht / per_in;
    if !(MIN_TYPE_IN..=MAX_TYPE_IN).contains(&height_in) {
        return None;
    }
    let (near, far) = if ll <= rl { l } else { r };
    Some(TypeBox { x0, x1, y0: near.min(far), y1: near.max(far), width_in: h.value, height_in, text_h: h.text_h, sill_in: None, up_x: x0 })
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

/// Whether `mark` is a finish or material code (`PT-4`, `WF1`, `CG`: rule data
/// `openings.finish_code_prefixes`): a prefix alone (two letters or more), or a prefix and a
/// number after an optional dash.
fn finish_code(mark: &str) -> bool {
    let u = mark.trim().to_ascii_uppercase();
    wordrules::words("openings.finish_code_prefixes").iter().any(|p| {
        let p = p.to_ascii_uppercase();
        let Some(rest) = u.strip_prefix(&p) else { return false };
        let rest = rest.strip_prefix('-').unwrap_or(rest);
        (rest.is_empty() && p.len() >= 2) || rest.chars().next().is_some_and(|c| c.is_ascii_digit())
    })
}

/// Whether the one-letter text `t` is a letter of a word spaced out letter by letter (a title
/// block's `P R O J E C T`): another one-letter text on its baseline, its size, a few letters
/// away.
fn letter_spaced(t: &Txt, texts: &[Txt]) -> bool {
    let one_letter = |v: &str| {
        let v = v.trim();
        v.chars().count() == 1 && v.chars().all(|c| c.is_ascii_alphabetic())
    };
    one_letter(&t.value)
        && texts.iter().any(|o| {
            let dx = (o.at.x - t.at.x).abs();
            one_letter(&o.value)
                && o.upright()
                && (o.at.y - t.at.y).abs() <= 0.2 * t.h
                && (o.h - t.h).abs() <= 0.2 * t.h
                && dx > 0.1 * t.h
                && dx <= LETTER_SPACING * t.h
        })
}

/// A letter-spaced word's letters stand at most this many letter heights apart.
const LETTER_SPACING: f64 = 2.5;

/// Whether a mark may name a window type at all (Q6910 rule 2): no finish or material code, no
/// view's or elevation's bubble number (`bubbles`: each view title's number and where its title
/// is), no letter of a letter-spaced word.
fn may_be_type_mark(t: &Txt, texts: &[Txt], bubbles: &[(String, Vec2)]) -> bool {
    let v = t.value.trim();
    let bubble = bubbles.iter().any(|(n, at)| n.trim().eq_ignore_ascii_case(v) && at.dist(t.mid()) <= BUBBLE_REACH * t.h.max(1e-9));
    !finish_code(v) && !bubble && !letter_spaced(t, texts)
}

/// A view title's number bubble stands within this many letter heights of its title.
const BUBBLE_REACH: f64 = 12.0;

/// The region's type marks and where they are: window marks and type titles; else (none of
/// those) the tags' marks printed at most twice in the region, never a glass mark, a finish code,
/// a callout or view bubble's number or a letter of a spaced-out word.
fn type_marks(d: &Drawing, texts: &[Txt], segs: &[(Vec2, Vec2)], region: &Region, bubbles: &[(String, Vec2)]) -> Vec<Mark> {
    let mut named: Vec<Mark> = texts
        .iter()
        .filter(|t| t.upright() && may_be_type_mark(t, texts, bubbles))
        .filter_map(|t| {
            let v = t.value.trim();
            if super::wallgen::window_mark_by_prefix(v) {
                return Some((v.to_ascii_uppercase(), t.mid(), t.h, None));
            }
            titled_mark(v).map(|m| (m, t.mid(), t.h, None))
        })
        .take(MAX_MARKS)
        .collect();
    if !named.is_empty() {
        return named;
    }
    // Small closed outlines in the region: circles, closed polylines and tag symbols inserted as
    // blocks (their middle, their half size, their shape).
    let shapes: Vec<Outline> = d.model.iter().filter_map(|e| outline(d, e)).filter(|o| region.holds(o.0)).take(MAX_SHAPES).collect();
    let not_marks = wordrules::words("openings.not_type_mark_prefixes");
    let mut tagged: Vec<(String, Vec2, f64, usize, Option<String>)> = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let v = t.value.trim();
        if !t.upright()
            || !super::schedules::mark_like(v)
            || not_marks.iter().any(|p| v.to_ascii_uppercase().starts_with(p))
            || !may_be_type_mark(t, texts, bubbles)
        {
            continue;
        }
        let m = t.mid();
        // The tag's outline: the smallest one round its lettering, no more than a few letters
        // high (a circle or a closed outline, else lines shutting it in on all four sides: a
        // hexagon drawn a side at a time); a callout bubble also holds a sheet number (another
        // text in it).
        let half = 0.5 * CHAR_WIDTH * t.h * v.chars().count() as f64;
        let round =
            shapes.iter().filter(|(c, r, _)| *r <= 3.0 * t.h && *r >= 0.5 * t.h && c.dist(m) <= *r).min_by(|a, b| a.1.total_cmp(&b.1)).cloned();
        let Some((c, r, symbol)) = round.or_else(|| shut_in(m, half + 2.0 * t.h, 2.5 * t.h, segs).map(|r| (m, r, None))) else {
            continue;
        };
        let crowded = texts.iter().enumerate().any(|(j, o)| j != i && o.mid().dist(c) <= r);
        if !crowded {
            tagged.push((v.to_ascii_uppercase(), m, t.h, i, symbol));
        }
        if tagged.len() >= MAX_MARKS {
            break;
        }
    }
    let count = |m: &str| tagged.iter().filter(|x| x.0 == m).count();
    named = tagged.iter().filter(|x| count(&x.0) <= MAX_TAG_REPEATS).map(|x| (x.0.clone(), x.1, x.2, x.4.clone())).collect();
    named
}

/// A type mark: its lettering, its middle, its height, and the tag symbol it is drawn in
/// ([`outline`]), when it is in one.
type Mark = (String, Vec2, f64, Option<String>);

/// A closed outline: its middle, its half size, and its shape ([`symbol_of`]).
type Outline = (Vec2, f64, Option<String>);

/// A closed outline's shape, the same however large or turned it is drawn: `circle`, or
/// `sides:N` for an outline of `N` straight sides (a hexagon `sides:6`). `None` for an outline
/// not closed or with curved sides.
fn polyline_symbol(p: &cadaddy_doc::LwPolyline) -> Option<String> {
    let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
    let b = cadaddy_geom::Bounds2::from_points(pts.iter().copied());
    let size = b.width().max(b.height());
    if b.is_empty() || !(size.is_finite() && size > 0.0) {
        return None;
    }
    let (first, last) = (pts.first()?, pts.last()?);
    let shut = first.dist(*last) <= 0.02 * size;
    if !(p.closed || shut) {
        return None;
    }
    if p.vertices.iter().all(|v| v.bulge.abs() > 1e-6) {
        return Some("circle".into());
    }
    if p.vertices.iter().any(|v| v.bulge.abs() > 1e-6) {
        return None;
    }
    let n = if shut { pts.len() - 1 } else { pts.len() };
    // Four sides (Q6930): not alike, a box longer than it is high (a room number's, a wall
    // type's); alike and slanting across the sheet's lettering, a diamond (a window type's); else
    // a square (a keynote's).
    if n == 4 {
        let sides: Vec<Vec2> = (0..4).filter_map(|i| Some(*pts.get((i + 1) % 4)? - *pts.get(i)?)).collect();
        let (lo, hi) = sides.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), s| (lo.min(s.len()), hi.max(s.len())));
        if sides.len() == 4 && hi > OBLONG_SIDES * lo {
            return Some("oblong".into());
        }
        let slanting = |v: &Vec2| (v.x.abs() - v.y.abs()).abs() <= DIAMOND_SLANT * v.len();
        if sides.len() == 4 && sides.iter().all(slanting) {
            return Some("diamond".into());
        }
    }
    (n >= 3).then(|| format!("sides:{n}"))
}

/// Four sides this much longer than the shortest is a box, not a diamond or square.
const OBLONG_SIDES: f64 = 1.25;
/// A side this close to 45° across the sheet's lettering (|dx| − |dy| over its length) slants as
/// a diamond's.
const DIAMOND_SLANT: f64 = 0.25;

/// The tag symbol a block draws: its largest closed outline's shape ([`polyline_symbol`], a
/// circle's `circle`); the lettering and fills in it are smaller.
fn block_symbol(d: &Drawing, name: &str) -> Option<String> {
    let block = d.block(name)?;
    let mut best: Option<(f64, String)> = None;
    for e in block.entities.iter().take(MAX_BLOCK_SYMBOL_PARTS) {
        let (size, sym) = match &e.kind {
            EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => (2.0 * c.radius, Some("circle".to_string())),
            EntityKind::LwPolyline(p) => {
                let b = cadaddy_geom::Bounds2::from_points(p.vertices.iter().map(|v| v.p));
                if b.is_empty() {
                    continue;
                }
                (b.width().max(b.height()), polyline_symbol(p))
            }
            _ => continue,
        };
        if size.is_finite() && best.as_ref().is_none_or(|(s, _)| size > *s) {
            best = Some((size, sym.unwrap_or_default()));
        }
    }
    best.map(|(_, s)| s).filter(|s| !s.is_empty())
}

/// Parts of a block looked at for its symbol, at most.
const MAX_BLOCK_SYMBOL_PARTS: usize = 400;

/// `e` as a tag's outline: a circle, a closed polyline, or a block inserted (its bounds, the
/// symbol it draws).
fn outline(d: &Drawing, e: &cadaddy_doc::Entity) -> Option<Outline> {
    match &e.kind {
        EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => Some((c.center.xy(), c.radius, Some("circle".into()))),
        EntityKind::LwPolyline(p) if p.vertices.len() >= 3 => {
            let sym = polyline_symbol(p)?;
            let b = cadaddy_geom::Bounds2::from_points(p.vertices.iter().map(|v| v.p));
            (!b.is_empty()).then(|| (b.center(), 0.5 * b.width().max(b.height()), Some(sym)))
        }
        EntityKind::Insert(i) => {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (!b.is_empty() && b.min.is_finite() && b.max.is_finite())
                .then(|| (b.center(), 0.5 * b.width().max(b.height()), block_symbol(d, &i.block)))
        }
        _ => None,
    }
}

/// A plan's tag outlines: its small circles, closed outlines and tag symbols inserted as
/// blocks, and its lines (a tag drawn a side at a time), to tell a tag's mark from a letter
/// standing alone, and a window's tag from another trade's (Q6910 rule 4).
pub(crate) struct TagShapes {
    shapes: Vec<Outline>,
    segs: Vec<(Vec2, Vec2)>,
}

impl TagShapes {
    pub(crate) fn of(d: &Drawing, ents: &[&std::sync::Arc<cadaddy_doc::Entity>]) -> Self {
        let mut shapes: Vec<Outline> = Vec::new();
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        for e in ents {
            if shapes.len() < MAX_SHAPES
                && let Some(o) = outline(d, e)
            {
                shapes.push(o);
            }
            match &e.kind {
                EntityKind::Line(l) if segs.len() < MAX_SEGS => segs.push((l.a.xy(), l.b.xy())),
                EntityKind::LwPolyline(p) => {
                    for w in p.vertices.windows(2) {
                        if let [a, b] = w
                            && segs.len() < MAX_SEGS
                        {
                            segs.push((a.p, b.p));
                        }
                    }
                    if p.closed
                        && let (Some(a), Some(b)) = (p.vertices.last(), p.vertices.first())
                        && segs.len() < MAX_SEGS
                    {
                        segs.push((a.p, b.p));
                    }
                }
                _ => {}
            }
        }
        segs.retain(|(a, b)| a.is_finite() && b.is_finite());
        Self { shapes, segs }
    }

    /// The outline round the mark `value` lettered at `at` (its insertion, `h` high; 0 when not
    /// known: the outline holding `at`, no larger than `max_r` across its middle): the smallest
    /// circle, closed outline or tag block round it no more than a few letters across. `None`
    /// when it stands in none.
    fn round(&self, at: Vec2, h: f64, value: &str, max_r: f64) -> Option<&Outline> {
        if !at.is_finite() {
            return None;
        }
        let known = h.is_finite() && h > 0.0;
        let m = if known { at + Vec2::new(0.5 * CHAR_WIDTH * h * value.chars().count() as f64, 0.5 * h) } else { at };
        self.shapes
            .iter()
            .filter(|(c, r, _)| (if known { *r <= 3.0 * h && *r >= 0.5 * h } else { *r <= max_r }) && c.dist(m) <= *r)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Whether the mark `value` lettered at `at` (`h` high) stands in a tag's outline: a circle,
    /// closed outline or tag block round it, else lines shutting it in on all four sides.
    pub(crate) fn holds(&self, at: Vec2, h: f64, value: &str) -> bool {
        if !(h.is_finite() && h > 0.0 && at.is_finite()) {
            return false;
        }
        let half = 0.5 * CHAR_WIDTH * h * value.chars().count() as f64;
        let m = at + Vec2::new(half, 0.5 * h);
        self.round(at, h, value, 0.0).is_some() || shut_in(m, half + 2.0 * h, 2.5 * h, &self.segs).is_some()
    }

    /// Whether the mark at `at` (`h` high; 0 when not known, then in an outline no larger than
    /// `max_r` across its middle) is drawn in the tag symbol `symbol` ([`polyline_symbol`]).
    pub(crate) fn in_symbol(&self, at: Vec2, h: f64, value: &str, symbol: &str, max_r: f64) -> bool {
        self.round(at, h, value, max_r).is_some_and(|(_, _, s)| s.as_deref() == Some(symbol))
    }
}

/// The tag symbol a plan draws its window marks in, read off the plan's own objects `ents`
/// (Q6930: a set whose schedule names none): of the outlines its lettering stands in, the shape
/// whose lettering is window marks (`is_mark`) [`WINDOW_SYMBOL_SHARE`] of the time or more, two
/// different marks at least, the most different marks. A shape keynotes, sections' sheet numbers
/// or doors' numbers stand in is another symbol's. None when no shape is, or two tie.
pub(crate) fn plan_window_symbol(d: &Drawing, ents: &[&std::sync::Arc<cadaddy_doc::Entity>], is_mark: &dyn Fn(&str) -> bool) -> Option<String> {
    let shapes = TagShapes::of(d, ents);
    // Each shape's different marks, the marks it holds and the other lettering it holds.
    let mut by_symbol: std::collections::BTreeMap<String, (std::collections::BTreeSet<String>, usize, usize)> = std::collections::BTreeMap::new();
    for (_, text, at, h) in super::perceive::texts(ents).into_iter().take(MAX_SHAPES) {
        let text = text.trim().to_ascii_uppercase();
        if text.is_empty() || !(h.is_finite() && h > 0.0) {
            continue;
        }
        let Some((_, _, Some(sym))) = shapes.round(at, h, &text, 0.0) else { continue };
        let entry = by_symbol.entry(sym.clone()).or_default();
        if is_mark(&text) {
            entry.0.insert(text);
            entry.1 += 1;
        } else {
            entry.2 += 1;
        }
    }
    let held: Vec<(&String, usize)> = by_symbol
        .iter()
        .filter(|(_, (marks, n, other))| marks.len() >= 2 && *n as f64 >= WINDOW_SYMBOL_SHARE * (*n + *other) as f64)
        .map(|(s, (m, ..))| (s, m.len()))
        .collect();
    let most = held.iter().map(|(_, n)| *n).max()?;
    let mut best = held.into_iter().filter(|(_, n)| *n == most);
    match (best.next(), best.next()) {
        (Some((s, _)), None) => Some(s.clone()),
        _ => None,
    }
}

/// The share of a shape's lettering that window marks are when it is the window tag symbol.
const WINDOW_SYMBOL_SHARE: f64 = 0.75;

/// The symbol a block insert draws (its largest closed outline's shape), for a tag given by its
/// attribute.
pub(crate) fn insert_symbol(d: &Drawing, i: &cadaddy_doc::Insert) -> Option<String> {
    block_symbol(d, &i.block)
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

/// The boxes whose up dimension measures the floor to the head (Q6910): an overall up dimension
/// beside a type's own height with its sill's dimension stacked under it is no window's height.
/// Such a box gives way to the inner one (same width, same top) with the sill under it, when the
/// type's sides are not drawn down over the sill (`segs`): a storefront's frame drawn to the
/// floor with a transom over its lower lites keeps its overall height.
fn heads_over_sills(outer: Vec<TypeBox>, all: &[TypeBox], dims: &[Dim], segs: &[(Vec2, Vec2)]) -> Vec<TypeBox> {
    // How much of `y0`..`y1` the lines up the sheet at `x` cover (within `tol` of it).
    let side_cover = |x: f64, y0: f64, y1: f64, tol: f64| -> f64 {
        let mut spans: Vec<(f64, f64)> = segs
            .iter()
            .filter(|(a, b)| (a.x - x).abs() <= tol && (b.x - x).abs() <= tol)
            .map(|(a, b)| (a.y.min(b.y).max(y0), a.y.max(b.y).min(y1)))
            .filter(|(lo, hi)| hi > lo)
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut got, mut reach) = (0.0, y0);
        for (lo, hi) in spans {
            if hi > reach {
                got += hi - lo.max(reach);
                reach = hi;
            }
        }
        if y1 > y0 { got / (y1 - y0) } else { 0.0 }
    };
    outer
        .into_iter()
        .map(|o| {
            let tol = 2.0 * o.text_h;
            let inner = all
                .iter()
                .filter(|i| {
                    (i.x0 - o.x0).abs() <= tol
                        && (i.x1 - o.x1).abs() <= tol
                        && (i.y1 - o.y1).abs() <= tol
                        && i.y0 > o.y0 + tol
                        && i.height_in < o.height_in
                })
                .filter(|i| {
                    // The type's sides drawn on down over the sill: the overall is the frame's.
                    let (lo, hi) = (o.y0 + tol, i.y0 - tol);
                    hi <= lo || [o.x0, o.x1].iter().all(|x| side_cover(*x, lo, hi, o.text_h) < SIDE_DRAWN_SHARE)
                })
                .filter_map(|i| {
                    // The sill's dimension in line with the type's height dimension.
                    let sill = dims
                        .iter()
                        .filter(|d| !d.across)
                        .filter(|d| {
                            let (lo, hi) = (d.a.y.min(d.b.y), d.a.y.max(d.b.y));
                            (hi - i.y0).abs() <= tol && (lo - o.y0).abs() <= tol && (d.value + i.height_in - o.height_in).abs() <= STACK_TOL_IN
                        })
                        .min_by(|a, b| (0.5 * (a.a.x + a.b.x) - i.up_x).abs().total_cmp(&(0.5 * (b.a.x + b.b.x) - i.up_x).abs()))?;
                    Some(TypeBox { sill_in: Some(sill.value), ..*i })
                })
                // The type's own height: the one dimensioned nearest the overall (a neighbour's
                // stack can add up the same).
                .min_by(|a, b| (a.up_x - o.up_x).abs().total_cmp(&(b.up_x - o.up_x).abs()));
            inner.unwrap_or(o)
        })
        .collect()
}

/// A type's side drawn over at least this share of the span under it is its frame's.
const SIDE_DRAWN_SHARE: f64 = 0.5;

/// A sill and a type's height add up to the overall floor-to-head dimension within this many
/// inches (rounding of the figures).
const STACK_TOL_IN: f64 = 1.5;

/// A part of a sheet window types are read in: its rectangle, less the other views in it.
#[derive(Clone, Debug)]
struct Region {
    rect: [f64; 4],
    holes: Vec<[f64; 4]>,
}

fn in_rect(r: &[f64; 4], p: Vec2) -> bool {
    p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3]
}

impl Region {
    fn holds(&self, p: Vec2) -> bool {
        in_rect(&self.rect, p) && !self.holes.iter().any(|h| in_rect(h, p))
    }
}

/// A region's title has at most this many words (more: a note's line).
const MAX_TITLE_WORDS: usize = 6;
/// A region's title is lettered at least this many times the sheet's usual height.
const TITLE_SIZE: f64 = 1.2;
/// Titles looked at on one sheet, at most.
const MAX_TITLES: usize = 40;
/// A region's title stands this many of its letter heights from the linework it titles, at
/// most: over it (a schedule's heading) or under it (a view's title).
const TITLE_BELOW_REACH: f64 = 15.0;
const TITLE_ABOVE_REACH: f64 = 12.0;
/// Pieces of a titled region (a row of types drawn apart) stand this many title heights apart
/// at most.
const REGION_GAP: f64 = 20.0;
/// Rounds a titled region grows by the pieces beside it, at most.
const MAX_REGION_GROWTH: usize = 16;
/// Room round a region found from its linework for the marks under or beside its types, in
/// title heights.
const REGION_MARGIN: f64 = 6.0;
/// A bordered region holding its title is no more than this share of the sheet's drawing area.
const MAX_PANEL_SHARE: f64 = 0.5;

/// Whether a title names window types (Q6910 rule 1): a window, storefront, glazing or
/// curtain-wall word (rule data `openings.type_sheet_words`) with a schedule, type or elevation
/// word (`openings.type_region_words`): `WINDOW SCHEDULE`, `WINDOW TYPES`, `STOREFRONT
/// ELEVATIONS`. A title naming doors names window types only by a word of its own, not by the
/// frame types doors share (`DOOR FRAME TYPE SCHEDULE`). Interior elevations, finish schedules
/// and details name none.
pub(crate) fn names_window_types(title: &str) -> bool {
    let u = title.to_ascii_uppercase();
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| list.iter().any(|w| words.iter().any(|x| x.eq_ignore_ascii_case(w)));
    if !has(wordrules::words("openings.type_region_words")) {
        return false;
    }
    let door = has(wordrules::words("openings.door_title_words"));
    let shared = wordrules::words("openings.door_shared_type_words");
    let hay = format!(" {}", words.join(" "));
    wordrules::words("openings.type_sheet_words")
        .iter()
        .filter(|w| !(door && shared.iter().any(|s| s.eq_ignore_ascii_case(w))))
        .any(|w| hay.contains(&format!(" {}", w.to_ascii_uppercase())))
}

/// The regions of a sheet titled for window types (Q6910 rule 1), and the sheet's view bubbles
/// (each view title's number and where the title is). A title naming window types
/// ([`names_window_types`], lettered larger than the sheet's usual, a few words) titles the view
/// [`cadaddy_mepfix::sheet_facts::view_titles`] gives for it, else the bordered panel holding it,
/// else the linework just under or over it and the pieces beside that. A sheet titled for window
/// types (`title`) with no such title on it is one region: its drawing area less its other
/// views. Never the title block or the margin strip.
fn type_regions(d: &Drawing, title: &str) -> (Vec<Region>, Vec<(String, Vec2)>) {
    use cadaddy_mepfix::sheet_facts as sf;
    let ext = d.extents(&cadaddy_doc::Space::Model);
    if ext.is_empty() || !(ext.min.is_finite() && ext.max.is_finite()) {
        return (Vec::new(), Vec::new());
    }
    let whole = [ext.min.x, ext.min.y, ext.max.x, ext.max.y];
    let frame = super::guided::sheet_frames(d, &[whole]).into_iter().next();
    // A sheet's frame is its border with its title block (a drawing of a few views alone has
    // neither; its outermost outline is no border).
    let area = frame.as_ref().filter(|f| f.border && f.title_block.is_some()).map_or(whole, |f| f.area);
    let title_block: Vec<[f64; 4]> = frame.and_then(|f| f.title_block).into_iter().collect();
    let in_area = |p: Vec2| in_rect(&area, p) && !title_block.iter().any(|r| in_rect(r, p));
    let items = sf::texts(d);
    let views = sf::view_titles(d, &items);
    let bubbles: Vec<(String, Vec2)> = views.iter().filter_map(|v| Some((v.number.clone()?, Vec2::new(v.at[0], v.at[1])))).collect();
    let flat: Vec<&sf::TextItem> =
        items.iter().filter(|t| t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0 && t.at.is_finite() && in_area(t.at)).collect();
    let mut heights: Vec<f64> = flat.iter().map(|t| t.height).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let headings: Vec<&&sf::TextItem> = flat
        .iter()
        .filter(|t| {
            t.height >= TITLE_SIZE * usual
                && t.value.split_whitespace().count() <= MAX_TITLE_WORDS
                && names_window_types(&t.value)
                && !views.iter().any(|v| !names_window_types(&v.title) && v.title.trim().eq_ignore_ascii_case(t.value.trim()))
        })
        .take(MAX_TITLES)
        .collect();
    let area_size = (area[2] - area[0]) * (area[3] - area[1]);
    let clip = |r: [f64; 4]| [r[0].max(area[0]), r[1].max(area[1]), r[2].min(area[2]), r[3].min(area[3])];
    // Every titled thing's place: the other views' titles and the window-type titles.
    let title_points: Vec<Vec2> = views.iter().map(|v| Vec2::new(v.at[0], v.at[1])).chain(headings.iter().map(|t| t.at)).collect();
    let mut blocks: Option<Vec<[f64; 4]>> = None;
    let mut regions: Vec<Region> = Vec::new();
    for t in &headings {
        let h = t.height;
        let width = CHAR_WIDTH * h * t.value.trim().chars().count() as f64;
        let mid = t.at + Vec2::new(0.5 * width, 0.5 * h);
        // The view the sheet's view titles give for it.
        let view =
            views.iter().filter(|v| names_window_types(&v.title) && Vec2::new(v.at[0], v.at[1]).dist(t.at) <= 2.0 * h).find_map(|v| v.region).map(
                |r| {
                    let m = REGION_MARGIN * h;
                    [r[0] - m, r[1] - m, r[2] + m, r[3] + m]
                },
            );
        let blocks = blocks.get_or_insert_with(|| sf::view_regions(d).into_iter().map(|(r, _)| r).collect());
        let others = |r: &[f64; 4]| title_points.iter().any(|p| p.dist(t.at) > 2.0 * h && in_rect(r, *p));
        // The bordered panel holding it (more than its own title's box).
        let panel = || {
            blocks
                .iter()
                .filter(|b| {
                    in_rect(b, mid) && b[3] - b[1] >= 6.0 * h && b[2] - b[0] >= width && (b[2] - b[0]) * (b[3] - b[1]) <= MAX_PANEL_SHARE * area_size
                })
                .min_by(|a, b| ((a[2] - a[0]) * (a[3] - a[1])).total_cmp(&((b[2] - b[0]) * (b[3] - b[1]))))
                .copied()
        };
        // The linework just under or over it, and the pieces of the same row beside that.
        let near = || {
            let (s0, s1) = (t.at.x - 4.0 * h, t.at.x + width + 4.0 * h);
            let first = blocks
                .iter()
                .filter(|b| b[0] < s1 && b[2] > s0 && !others(b))
                .filter_map(|b| {
                    let below = (b[3] <= mid.y && b[3] >= mid.y - TITLE_BELOW_REACH * h).then(|| mid.y - b[3]);
                    let above = (b[1] >= mid.y - h && b[1] <= mid.y + TITLE_ABOVE_REACH * h).then(|| (b[1] - mid.y).max(0.0));
                    below.or(above).map(|d| (d, *b))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, b)| b)?;
            let mut r = first;
            for _ in 0..MAX_REGION_GROWTH {
                let before = r;
                for b in blocks.iter() {
                    let gap = (b[0] - r[2]).max(r[0] - b[2]).max(0.0);
                    if b[1] < r[3] && b[3] > r[1] && gap <= REGION_GAP * h && !others(b) {
                        r = [r[0].min(b[0]), r[1].min(b[1]), r[2].max(b[2]), r[3].max(b[3])];
                    }
                }
                if r == before {
                    break;
                }
            }
            let m = REGION_MARGIN * h;
            Some([r[0] - m, r[1] - m, r[2] + m, r[3] + m])
        };
        if let Some(r) = view.or_else(panel).or_else(near) {
            regions.push(Region { rect: clip(r), holes: title_block.clone() });
        }
    }
    if regions.is_empty() && names_window_types(title) {
        let holes: Vec<[f64; 4]> =
            views.iter().filter(|v| !names_window_types(&v.title)).filter_map(|v| v.region).chain(title_block.iter().copied()).collect();
        regions.push(Region { rect: area, holes });
    }
    (regions, bubbles)
}

/// The window types a sheet draws as elevations (`title`: the sheet's title), read only in the
/// regions titled for window types ([`type_regions`], Q6910): each mark's width and height (its
/// outermost dimensions, or its own under an overall floor-to-head one), its sill when it stands
/// on a floor mark or its sill is dimensioned under it, a storefront frame when the sheet or its
/// label says storefront. Every row has a mark and an outline its own dimensions bound in the
/// region. Sorted by mark; each mark once.
pub(crate) fn elevation_types(d: &Drawing, title: &str) -> Vec<ScheduleRow> {
    elevation_types_tagged(d, title).0
}

/// [`elevation_types`], and the set's window tag symbol: the shape most of the rows' marks are
/// drawn in (`circle`, `sides:6`), when they are in one (Q6910).
pub(crate) fn elevation_types_tagged(d: &Drawing, title: &str) -> (Vec<ScheduleRow>, Option<String>) {
    let (regions, bubbles) = type_regions(d, title);
    if regions.is_empty() {
        return (Vec::new(), None);
    }
    let all_texts = sheet_texts(d);
    let all_segs: Vec<(Vec2, Vec2)> =
        super::gridtable::segments(d).into_iter().filter(|(a, b)| a.is_finite() && b.is_finite()).take(MAX_SEGS).collect();
    let mut rows: Vec<ScheduleRow> = Vec::new();
    let mut symbols: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for region in &regions {
        let texts: Vec<Txt> = all_texts.iter().filter(|t| region.holds(t.mid())).cloned().collect();
        let segs: Vec<(Vec2, Vec2)> = all_segs.iter().filter(|(a, b)| region.holds(*a) && region.holds(*b)).copied().collect();
        for (r, sym) in region_types(d, &texts, &segs, region, &bubbles, title) {
            if !rows.iter().any(|x| x.mark == r.mark) {
                if let Some(sym) = sym {
                    *symbols.entry(sym).or_default() += 1;
                }
                rows.push(r);
            }
        }
    }
    rows.sort_by(|a, b| a.mark.cmp(&b.mark));
    // The symbol most of the marks are drawn in, when it is most of them.
    let symbol = symbols.iter().max_by_key(|(_, n)| **n).filter(|(_, n)| 2 * **n > rows.len()).map(|(s, _)| s.clone());
    (rows, symbol)
}

/// How far (mark heights) a type's `QTY` label stands from its mark, at most.
const QTY_REACH: f64 = 10.0;

/// A quantity label's count (`QTY: 2`, `QTY. 2`, `QUANTITY = 2`; `openings.quantity_words`).
fn qty_label(t: &str) -> Option<u32> {
    let u = t.trim().to_ascii_uppercase();
    wordrules::words("openings.quantity_words").iter().find_map(|w| {
        let rest = u.strip_prefix(&w.to_ascii_uppercase())?;
        // The word whole: `QTY` not the start of a longer word.
        if rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let rest = rest.trim_start_matches(|c: char| c == ':' || c == '.' || c == '=' || c.is_whitespace());
        super::schedules::quantity(rest.split_whitespace().next()?)
    })
}

/// The window types drawn in one titled region (its texts and lines).
fn region_types(
    d: &Drawing,
    texts: &[Txt],
    segs: &[(Vec2, Vec2)],
    region: &Region,
    bubbles: &[(String, Vec2)],
    title: &str,
) -> Vec<(ScheduleRow, Option<String>)> {
    let dims = dimensions(texts, segs);
    let all_boxes = type_boxes(&dims, segs);
    if all_boxes.is_empty() {
        return Vec::new();
    }
    let boxes = heads_over_sills(outermost(all_boxes.clone()), &all_boxes, &dims, segs);
    let marks = type_marks(d, texts, segs, region, bubbles);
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
        .map(|(_, m, h, _)| {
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
    let mut rows: Vec<(ScheduleRow, Option<String>)> = Vec::new();
    for (mi, (mark, at, _, symbol)) in marks.iter().enumerate() {
        if rows.iter().any(|r| r.0.mark == *mark) {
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
        let sill_in = if let Some(v) = b.sill_in {
            Some(v)
        } else if floor_at(b.y0) {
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
        // Its quantity: a `QTY: 2` label by its mark (within ten mark heights, or the type's own
        // height), the mark nearest the label.
        let reach = (QTY_REACH * marks.get(mi).map_or(0.0, |m| m.2)).max(b.y1 - b.y0);
        let qty = texts
            .iter()
            .filter(|t| t.upright())
            .filter_map(|t| Some((qty_label(&t.value)?, t.mid())))
            .filter(|(_, p)| p.dist(*at) <= reach)
            .filter(|(_, p)| !marks.iter().enumerate().any(|(mj, m)| mj != mi && m.1.dist(*p) < at.dist(*p)))
            .min_by(|a, c| a.1.dist(*at).total_cmp(&c.1.dist(*at)))
            .map(|(q, _)| q);
        rows.push((
            ScheduleRow {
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
                qty,
            },
            symbol.clone(),
        ));
    }
    rows.sort_by(|a, b| a.0.mark.cmp(&b.0.mark));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6931: a type dimensioned only across (its height its neighbours', left off) bounds the
    /// outline whose jambs stand at the dimension's ends, its height theirs at the dimension's
    /// own scale; with an up dimension beside it, that one gives the height; with a jamb missing
    /// or the two jambs unlike, no box.
    #[test]
    fn a_type_dimensioned_only_across_takes_its_jambs_height() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        // 200" across drawn 100 long (0.5 a inch), its extension lines running down to the frame.
        let across = Dim { value: 200.0, a: v(0.0, 110.0), b: v(100.0, 110.0), across: true, text_h: 2.0, toward: v(0.0, -1.0) };
        let jambs =
            vec![(v(0.0, 108.0), v(0.0, 101.0)), (v(0.0, 100.0), v(0.0, 40.0)), (v(100.0, 40.0), v(100.0, 100.0)), (v(50.0, 100.0), v(50.0, 40.0))];
        let boxes = type_boxes(std::slice::from_ref(&across), &jambs);
        let got: Vec<(f64, f64, f64, f64)> = boxes.iter().map(|b| (b.width_in, b.height_in.round(), b.y0, b.y1)).collect();
        assert_eq!(got, vec![(200.0, 120.0, 40.0, 100.0)]);
        // One jamb missing, or the two unlike: no box.
        assert!(type_boxes(std::slice::from_ref(&across), &jambs[..2]).is_empty());
        let unlike = vec![(v(0.0, 100.0), v(0.0, 40.0)), (v(100.0, 100.0), v(100.0, 70.0))];
        assert!(type_boxes(std::slice::from_ref(&across), &unlike).is_empty());
        // An up dimension beside it gives the height, not the jambs.
        let up = Dim { value: 96.0, a: v(-8.0, 40.0), b: v(-8.0, 100.0), across: false, text_h: 2.0, toward: v(1.0, 0.0) };
        let got: Vec<f64> = type_boxes(&[across, up], &jambs).iter().map(|b| b.height_in).collect();
        assert_eq!(got, vec![96.0]);
    }

    /// Q6955: a type's quantity label: the word whole, then its count.
    #[test]
    fn quantity_labels() {
        assert_eq!(qty_label("QTY: 2"), Some(2));
        assert_eq!(qty_label("qty. 1"), Some(1));
        assert_eq!(qty_label("QUANTITY = 4"), Some(4));
        assert_eq!(qty_label("QTY 3 REQ'D"), Some(3));
        assert_eq!(qty_label("QTYS: 2"), None);
        assert_eq!(qty_label("QTY: TWO"), None);
        assert_eq!(qty_label("W-2"), None);
    }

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

    /// Q6910 rule 1: titles that name window types, and those that don't.
    #[test]
    fn titles_naming_window_types() {
        for yes in [
            "WINDOW SCHEDULE",
            "Window Types",
            "STOREFRONT ELEVATIONS",
            "STORE FRONT TYPES",
            "CURTAIN WALL ELEVATIONS",
            "FRAME TYPES",
            "GLAZING TYPES",
            "DOOR AND WINDOW TYPES",
        ] {
            assert!(names_window_types(yes), "{yes}");
        }
        for no in [
            "INTERIOR ELEVATIONS, FINISH SCHEDULE, AND HEAD, SILL, JAMB",
            "DOOR FRAME TYPE SCHEDULE",
            "48\" WIDE, WRAP FROM SERVICE WINDOW",
            "FLOOR PLAN/ DETAILS/ SCHEDULES",
            "EXTERIOR ELEVATIONS",
            "WINDOW",
            "",
        ] {
            assert!(!names_window_types(no), "{no}");
        }
    }

    /// Q6910: a tag outline's shape, however it is drawn: closed or coming back to its start.
    #[test]
    fn tag_outline_shapes() {
        let poly = |pts: &[(f64, f64)], closed: bool, bulge: f64| cadaddy_doc::LwPolyline {
            vertices: pts.iter().map(|(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(*x, *y), bulge, ..Default::default() }).collect(),
            closed,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        };
        let hex: Vec<(f64, f64)> = (0..6).map(|i| ((i as f64).cos(), (i as f64).sin())).collect();
        let mut back = hex.clone();
        back.push(hex[0]);
        assert_eq!(polyline_symbol(&poly(&hex, true, 0.0)).as_deref(), Some("sides:6"));
        assert_eq!(polyline_symbol(&poly(&back, false, 0.0)).as_deref(), Some("sides:6"));
        // Four sides alike: a diamond slants across the lettering, a square stands with it; a box
        // longer than it is high is another symbol, however it is turned (Q6930).
        assert_eq!(polyline_symbol(&poly(&[(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)], true, 0.0)).as_deref(), Some("diamond"));
        assert_eq!(polyline_symbol(&poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], true, 0.0)).as_deref(), Some("sides:4"));
        assert_eq!(polyline_symbol(&poly(&[(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)], true, 0.0)).as_deref(), Some("oblong"));
        assert_eq!(polyline_symbol(&poly(&[(0.0, 0.0), (2.0, 2.0), (1.5, 2.5), (-0.5, 0.5)], true, 0.0)).as_deref(), Some("oblong"));
        assert_eq!(polyline_symbol(&poly(&[(0.0, 0.0), (1.0, 0.0)], true, 1.0)).as_deref(), Some("circle"));
        assert_eq!(polyline_symbol(&poly(&hex, false, 0.0)), None, "an open outline is no tag's");
    }

    /// Q6910 rule 2: finish and material codes are no window marks.
    #[test]
    fn finish_codes_are_no_type_marks() {
        for yes in ["PT-04", "PT4", "WF-1", "CPT-2", "CG", "VCT-1", "ft-3"] {
            assert!(finish_code(yes), "{yes}");
        }
        for no in ["A", "B2", "W-4", "SF1", "04", "PTA", "C"] {
            assert!(!finish_code(no), "{no}");
        }
    }
}
