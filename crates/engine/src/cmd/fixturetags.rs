//! The shape a set draws its plumbing fixtures' tags in (Q6893).
//!
//! A plumbing fixture schedule that marks its fixtures with bare numbers or letters (`1` to `11`,
//! `A`) shares those marks with every other numbered symbol on the plans: plan notes in hexagons,
//! detail callouts in circles, revision marks in diamonds, a table's row numbers. The plumbing
//! legend draws the fixture's tag (`PLUMBING FIXTURE PLAN MARK TAG` beside an `X` in a square):
//! a bare mark is a fixture's only inside that shape, about its size ([`LegendTag::takes`]).
//! The words of the legend's line are rules data (`schedules.plumbing_fixture_tag_legend`, and
//! `schedules.fixture_tag_legend` on a plumbing sheet's legend).

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::{Mat3, Vec2};
use cadaddy_mepfix::sheet_facts::TextItem;

/// How far a tag's outline may be from the legend's in size, as a share of it: tags are drawn
/// from one block, so a printed tag is its legend's size give or take what printing and
/// lettering widths change.
pub(crate) const SIZE_TOLERANCE: f64 = 0.25;
/// Most lettered lines of a legend page looked at.
const MAX_LEGEND_TEXTS: usize = 20_000;
/// Most pieces of one page taken for outlines (a guard on hostile files).
const MAX_PIECES: usize = 400_000;
/// Most entities of a block opened for its pieces.
const MAX_BLOCK_ENTITIES: usize = 400;
/// A round shape drawn as a polygon has this many vertices at least (a hexagon has six).
const MIN_ROUND_VERTICES: usize = 10;
/// Most vertices of one outline read.
const MAX_OUTLINE_VERTICES: usize = 512;

/// What a tag's outline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutlineKind {
    /// Sides square to the sheet: a box.
    Box,
    /// Slanted sides left and right: a hexagon or a diamond.
    Slanted,
    /// A circle or an oval.
    Round,
}

impl OutlineKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            OutlineKind::Box => "box",
            OutlineKind::Slanted => "hexagon or diamond",
            OutlineKind::Round => "circle or oval",
        }
    }
}

/// A lettered mark's outline: its kind, and its size across and up in the mark's letter heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outline {
    pub kind: OutlineKind,
    pub w: f64,
    pub h: f64,
}

/// A sheet's drawn pieces a tag's outline is made of: its straight pieces, and its round shapes
/// (middle, half across, half up).
#[derive(Clone, Debug, Default)]
pub(crate) struct Pieces {
    pub segs: Vec<(Vec2, Vec2)>,
    pub rounds: Vec<(Vec2, f64, f64)>,
}

impl Pieces {
    /// The pieces of `d` in `rect` (drawing units), those of the blocks inserted there too (a
    /// repeated tag is often a symbol block of its outline).
    pub(crate) fn of(d: &Drawing, rect: [f64; 4]) -> Self {
        let inside = |p: Vec2| p.x >= rect[0] && p.x <= rect[2] && p.y >= rect[1] && p.y <= rect[3];
        let mut out = Pieces::default();
        for e in d.model.iter() {
            if out.segs.len() + out.rounds.len() >= MAX_PIECES {
                break;
            }
            match &e.kind {
                EntityKind::Insert(ins) => {
                    if !inside(ins.insert.xy()) {
                        continue;
                    }
                    let Some(b) = d.block(&ins.block) else { continue };
                    if b.entities.len() > MAX_BLOCK_ENTITIES {
                        continue;
                    }
                    let m = ins.transform(b.base.xy());
                    for be in b.entities.iter() {
                        out.add(&be.kind, &m);
                    }
                }
                kind => {
                    let before = (out.segs.len(), out.rounds.len());
                    out.add(kind, &Mat3::IDENTITY);
                    // Only what lies in the rectangle.
                    let segs: Vec<(Vec2, Vec2)> = out.segs.drain(before.0..).filter(|(a, b)| inside(*a) || inside(*b)).collect();
                    out.segs.extend(segs);
                    let rounds: Vec<(Vec2, f64, f64)> = out.rounds.drain(before.1..).filter(|r| inside(r.0)).collect();
                    out.rounds.extend(rounds);
                }
            }
        }
        out
    }

    /// One object's pieces, placed by `m`.
    fn add(&mut self, kind: &EntityKind, m: &Mat3) {
        let s = m.scale_factor().abs();
        match kind {
            EntityKind::Line(l) => self.segs.push((m.apply(l.a.xy()), m.apply(l.b.xy()))),
            EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => {
                self.rounds.push((m.apply(c.center.xy()), c.radius * s, c.radius * s));
            }
            EntityKind::Arc(a) if a.radius.is_finite() && a.radius > 0.0 => {
                let sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
                // A round tag's outline broken where its leader leaves it.
                if sweep >= 1.6 * std::f64::consts::PI {
                    self.rounds.push((m.apply(a.center.xy()), a.radius * s, a.radius * s));
                }
            }
            EntityKind::Ellipse(el) => {
                let major = el.major.xy();
                let (a, b) = (major.len() * s, major.len() * el.ratio.abs() * s);
                if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 {
                    let flat = major.y.abs() <= major.x.abs();
                    let (rx, ry) = if flat { (a, b) } else { (b, a) };
                    self.rounds.push((m.apply(el.center.xy()), rx, ry));
                }
            }
            EntityKind::LwPolyline(p) => {
                let n = p.vertices.len().min(MAX_OUTLINE_VERTICES);
                let pts: Vec<Vec2> = p.vertices.iter().take(n).map(|v| m.apply(v.p)).collect();
                if p.closed
                    && let Some(r) = round_outline(&pts, p.vertices.iter().take(n).map(|v| v.bulge))
                {
                    self.rounds.push(r);
                    return;
                }
                let last = if p.closed { n } else { n.saturating_sub(1) };
                for i in 0..last {
                    if let (Some(a), Some(b), Some(v)) = (pts.get(i), pts.get((i + 1) % n.max(1)), p.vertices.get(i))
                        && v.bulge.abs() < 1e-9
                    {
                        self.segs.push((*a, *b));
                    }
                }
            }
            _ => {}
        }
    }
}

/// A closed outline that is round: a circle drawn as two half-circle bulges, or a polygon of many
/// short sides (a circle or an oval flattened to chords), never a hexagon. Its middle and half
/// sizes across and up.
fn round_outline(pts: &[Vec2], bulges: impl Iterator<Item = f64>) -> Option<(Vec2, f64, f64)> {
    let bulges: Vec<f64> = bulges.collect();
    if pts.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
        return None;
    }
    if let ([a, b], [ba, bb]) = (pts, bulges.as_slice())
        && (ba.abs() - 1.0).abs() < 0.05
        && (bb.abs() - 1.0).abs() < 0.05
    {
        let r = a.dist(*b) / 2.0;
        return (r > 0.0).then(|| ((*a + *b) * 0.5, r, r));
    }
    if pts.len() < MIN_ROUND_VERTICES || bulges.iter().any(|b| b.abs() > 1e-9) {
        return None;
    }
    let (lo, hi) = pts.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| {
        (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)))
    });
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    // No long straight side (every side well under the outline's size), and every vertex on the
    // ellipse its extents give (a box's corners are not).
    let n = pts.len();
    let longest = (0..n).filter_map(|i| Some(pts.get(i)?.dist(*pts.get((i + 1) % n)?))).fold(0.0f64, f64::max);
    let (c, rx, ry) = ((lo + hi) * 0.5, w / 2.0, h / 2.0);
    let on_ellipse = pts.iter().all(|p| {
        let e = ((p.x - c.x) / rx).powi(2) + ((p.y - c.y) / ry).powi(2);
        (0.8..=1.2).contains(&e)
    });
    (longest <= 0.35 * w.min(h) && on_ellipse).then_some((c, rx, ry))
}

/// The outline around a mark whose middle is `c` (lettering `h` tall): a box (straight sides above,
/// below and beside it), a round shape about it, or slanted sides left and right of it (a
/// hexagon's, a diamond's). `None`: the mark is lettered with no outline round it.
pub(crate) fn outline(c: Vec2, h: f64, p: &Pieces) -> Option<Outline> {
    if !(h.is_finite() && h > 0.0 && c.x.is_finite() && c.y.is_finite()) {
        return None;
    }
    let near = |s: &&(Vec2, Vec2)| (s.0.x - c.x).abs() < 4.0 * h && (s.0.y - c.y).abs() < 4.0 * h;
    // The box: the nearest square sides above, below, left and right.
    let (mut top, mut bottom, mut left, mut right): (Option<(f64, f64)>, Option<(f64, f64)>, Option<f64>, Option<f64>) = (None, None, None, None);
    let mut slanted: [Option<(f64, f64, f64)>; 2] = [None, None];
    for (a, b) in p.segs.iter().filter(near) {
        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let len = dx.hypot(dy);
        if !(0.3 * h..=6.0 * h).contains(&len) {
            continue;
        }
        let (x, y) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let crosses_x = a.x.min(b.x) < c.x && a.x.max(b.x) > c.x;
        let crosses_y = a.y.min(b.y) < c.y && a.y.max(b.y) > c.y;
        if dy < 0.1 * len && crosses_x && len >= 0.5 * h {
            let off = y - c.y;
            if off > 0.4 * h && off < 2.0 * h && top.is_none_or(|t| off < t.0) {
                top = Some((off, len));
            } else if off < -0.4 * h && off > -2.0 * h && bottom.is_none_or(|t| -off < t.0) {
                bottom = Some((-off, len));
            }
        } else if dx < 0.1 * len && crosses_y && len >= 0.5 * h {
            let off = x - c.x;
            if off < -0.4 * h && off > -2.5 * h && left.is_none_or(|l| -off < l) {
                left = Some(-off);
            } else if off > 0.4 * h && off < 2.5 * h && right.is_none_or(|r| off < r) {
                right = Some(off);
            }
        } else if dx >= 0.2 * len && dy >= 0.2 * len {
            let reaches = a.y.min(b.y) < c.y + 1.2 * h && a.y.max(b.y) > c.y - 1.2 * h;
            let off = (x - c.x).abs();
            if reaches && off > 0.3 * h && off < 3.0 * h {
                let side = usize::from(x > c.x);
                let far = (a.x - c.x).abs().max((b.x - c.x).abs());
                let (lo, hi) = (a.y.min(b.y), a.y.max(b.y));
                if let Some(s) = slanted.get_mut(side) {
                    *s = Some(match *s {
                        Some((f, l, u)) => (f.max(far), l.min(lo), u.max(hi)),
                        None => (far, lo, hi),
                    });
                }
            }
        }
    }
    if let (Some(t), Some(b)) = (top, bottom)
        && (left.is_some() || right.is_some())
    {
        let across = match (left, right) {
            (Some(l), Some(r)) => l + r,
            _ => t.1.min(b.1),
        };
        return Some(Outline { kind: OutlineKind::Box, w: across / h, h: (t.0 + b.0) / h });
    }
    let round = p
        .rounds
        .iter()
        .filter(|(m, rx, ry)| {
            let r = rx.min(*ry);
            m.dist(c) <= 0.5 * r.max(h) && r >= 0.5 * h && rx.max(*ry) <= 4.0 * h
        })
        .min_by(|a, b| a.0.dist(c).total_cmp(&b.0.dist(c)));
    if let Some((_, rx, ry)) = round {
        return Some(Outline { kind: OutlineKind::Round, w: 2.0 * rx / h, h: 2.0 * ry / h });
    }
    if let [Some(l), Some(r)] = slanted {
        let up = match (top, bottom) {
            (Some(t), Some(b)) => t.0 + b.0,
            _ => l.2.max(r.2) - l.1.min(r.1),
        };
        return Some(Outline { kind: OutlineKind::Slanted, w: (l.0 + r.0) / h, h: up / h });
    }
    None
}

/// A lettered mark's middle (a text anchors at its baseline's start; a capital or a digit is
/// about 0.6 of its height across).
pub(crate) fn middle(at: Vec2, h: f64, value: &str) -> Vec2 {
    Vec2::new(at.x + 0.3 * h * value.trim().chars().count() as f64, at.y + 0.5 * h)
}

/// A bare mark: one to three digits, or one letter (a schedule's `7`, `B`), the kind of mark
/// other symbols share (notes, callouts, grid bubbles, revisions).
pub(crate) fn is_bare_mark(t: &str) -> bool {
    let t = t.trim();
    cadaddy_mepfix::fixture_schedule::is_numbered_tag(t) || (t.len() == 1 && t.chars().all(|c| c.is_ascii_uppercase()))
}

/// The fixture tag a plumbing legend draws: its outline (in its placeholder mark's letter
/// heights), the sheet it is on and the legend's words. `others`: the other tags the same legend
/// draws for marks a fixture table lists (the drainage specialties' tag, an `X` over its size in
/// a box cut by a diagonal: a floor drain's or a floor sink's letter mark), each with its words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LegendTag {
    pub outline: Outline,
    pub sheet: String,
    pub label: String,
    pub others: Vec<(Outline, String)>,
}

impl LegendTag {
    /// Whether a mark `chars` long drawn in `o` is in the legend's tag: the same kind of outline,
    /// its size within [`SIZE_TOLERANCE`] of the legend's (a longer mark's box may be wider by the
    /// letters it adds).
    /// Or in one of the legend's other fixture tags (`others`).
    pub(crate) fn takes(&self, o: Option<&Outline>, chars: usize) -> bool {
        let Some(o) = o else { return false };
        let wider = 0.8 * chars.saturating_sub(1) as f64;
        let fits = |l: &Outline| {
            o.kind == l.kind
                && o.h >= (1.0 - SIZE_TOLERANCE) * l.h
                && o.h <= (1.0 + SIZE_TOLERANCE) * l.h
                && o.w >= (1.0 - SIZE_TOLERANCE) * l.w
                && o.w <= (1.0 + SIZE_TOLERANCE) * l.w + wider
        };
        fits(&self.outline) || self.others.iter().any(|(l, _)| fits(l))
    }

    pub(crate) fn said(&self) -> String {
        let one = |o: &Outline, label: &str| format!("a {} {:.1} x {:.1} letters high ({} on {})", o.kind.name(), o.w, o.h, label.trim(), self.sheet);
        std::iter::once(one(&self.outline, &self.label)).chain(self.others.iter().map(|(o, l)| one(o, l))).collect::<Vec<_>>().join(", or ")
    }
}

/// Whether a legend line names the plumbing fixtures' tag: a line with one of
/// `schedules.plumbing_fixture_tag_legend`'s words, or on a plumbing sheet's legend
/// (`plumbing_page`) one of `schedules.fixture_tag_legend`'s with no luminaire's word.
pub(crate) fn is_fixture_tag_label(value: &str, plumbing_page: bool) -> bool {
    let t: String = value.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    let has = |list: &[&str]| list.iter().any(|w| t.contains(&w.to_ascii_uppercase()));
    use cadaddy_mepfix::wordrules;
    has(wordrules::words("schedules.plumbing_fixture_tag_legend"))
        || (plumbing_page && has(wordrules::words("schedules.fixture_tag_legend")) && !has(wordrules::words("fixtures.luminaire_words")))
}

/// Whether a legend line names the drainage specialties' tag (rules data
/// `schedules.drain_specialty_tag_legend`: `DRAINAGE PIPE SPECIALTY TAG`): the shape a floor
/// drain's, floor sink's or roof drain's letter mark is drawn in, a drainage specialty schedule
/// listing them.
pub(crate) fn is_specialty_tag_label(value: &str) -> bool {
    let t: String = value.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    cadaddy_mepfix::wordrules::words("schedules.drain_specialty_tag_legend").iter().any(|w| t.contains(&w.to_ascii_uppercase()))
}

/// The fixture tag the legend on page `d` (sheet `sheet`) draws: beside a line naming it
/// ([`is_fixture_tag_label`]), a short placeholder mark (`X`, `#`, `1`) left of the line in its
/// row, and the outline round that mark. `None` when the page has no such line or its tag has
/// no outline to read. The drainage specialties' tag the legend draws too
/// ([`is_specialty_tag_label`]) joins it as another of its tags (`others`): a drainage specialty
/// schedule's drains are fixtures, marked in that tag (fix-r02-fixtures-dropped-regression).
pub(crate) fn legend_tag(sheet: &str, d: &Drawing, plumbing_page: bool) -> Option<LegendTag> {
    let texts: Vec<TextItem> = cadaddy_mepfix::sheet_facts::texts_with_tags(d).into_iter().take(MAX_LEGEND_TEXTS).collect();
    let flat = |t: &&TextItem| t.rotation.abs() < 0.05;
    let labels: Vec<&TextItem> = texts.iter().filter(flat).filter(|t| is_fixture_tag_label(&t.value, plumbing_page)).collect();
    if labels.is_empty() {
        return None;
    }
    let mut pieces: Option<Pieces> = None;
    let mut tag = legend_tag_of(sheet, d, &texts, &labels, &mut pieces)?;
    let specialty: Vec<&TextItem> = texts.iter().filter(flat).filter(|t| is_specialty_tag_label(&t.value)).collect();
    if let Some(other) = legend_tag_of(sheet, d, &texts, &specialty, &mut pieces)
        && other.outline != tag.outline
    {
        tag.others.push((other.outline, other.label));
    }
    Some(tag)
}

/// The tag drawn beside the first of `labels` that has one ([`legend_tag`]), the page's pieces
/// read once into `pieces`.
fn legend_tag_of(sheet: &str, d: &Drawing, texts: &[TextItem], labels: &[&TextItem], pieces: &mut Option<Pieces>) -> Option<LegendTag> {
    for label in labels.iter().copied() {
        let lh = label.height.max(1e-9);
        let mut marks: Vec<&TextItem> = texts
            .iter()
            .filter(|t| {
                let v = t.value.trim();
                (1..=3).contains(&v.chars().count())
                    && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
                    && t.rotation.abs() < 0.05
                    && t.at.x < label.at.x
                    && label.at.x - t.at.x <= 25.0 * lh
                    && (t.at.y - label.at.y).abs() <= 2.5 * lh
            })
            .collect();
        marks.sort_by(|a, b| a.at.dist(label.at).total_cmp(&b.at.dist(label.at)));
        let p = pieces.get_or_insert_with(|| Pieces::of(d, [f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY]));
        for m in marks {
            let h = m.height.max(1e-9);
            if let Some(o) = outline(middle(m.at, h, &m.value), h, p) {
                return Some(LegendTag { outline: o, sheet: sheet.to_string(), label: label.value.trim().to_string(), others: Vec::new() });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Circle, Line, LwPolyline};
    use cadaddy_geom::{PolyVertex, Vec3};

    fn pieces(kinds: Vec<EntityKind>) -> Pieces {
        let mut p = Pieces::default();
        for k in &kinds {
            p.add(k, &Mat3::IDENTITY);
        }
        p
    }

    fn poly(pts: &[[f64; 2]]) -> EntityKind {
        EntityKind::LwPolyline(LwPolyline {
            vertices: pts.iter().map(|[x, y]| PolyVertex { p: Vec2::new(*x, *y), ..Default::default() }).collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        })
    }

    /// The outline of a mark 1 high at the origin: a box, a hexagon, a diamond, a circle (drawn as
    /// one, as two half-circle bulges, flattened to chords), an oval, and none.
    #[test]
    fn each_tag_outline_is_told_by_its_kind_and_size() {
        let c = Vec2::new(0.0, 0.0);
        let line = |a: [f64; 2], b: [f64; 2]| EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) });
        let boxed = pieces(vec![
            line([-0.8, -0.8], [0.8, -0.8]),
            line([0.8, -0.8], [0.8, 0.8]),
            line([0.8, 0.8], [-0.8, 0.8]),
            line([-0.8, 0.8], [-0.8, -0.8]),
        ]);
        let o = outline(c, 1.0, &boxed).unwrap_or_else(|| panic!("a box"));
        assert_eq!(o.kind, OutlineKind::Box);
        assert!((o.w - 1.6).abs() < 1e-9 && (o.h - 1.6).abs() < 1e-9, "{o:?}");
        let hexagon = pieces(vec![poly(&[[-1.4, 0.0], [-0.7, 1.1], [0.7, 1.1], [1.4, 0.0], [0.7, -1.1], [-0.7, -1.1]])]);
        let o = outline(c, 1.0, &hexagon).unwrap_or_else(|| panic!("a hexagon"));
        assert_eq!(o.kind, OutlineKind::Slanted, "{o:?}");
        assert!((o.w - 2.8).abs() < 1e-9 && (o.h - 2.2).abs() < 1e-9, "{o:?}");
        let diamond = pieces(vec![poly(&[[-1.5, 0.0], [0.0, 1.5], [1.5, 0.0], [0.0, -1.5]])]);
        assert_eq!(outline(c, 1.0, &diamond).map(|o| o.kind), Some(OutlineKind::Slanted));
        let circle = pieces(vec![EntityKind::Circle(Circle { center: Vec3::new(0.05, 0.0, 0.0), radius: 1.5 })]);
        let o = outline(c, 1.0, &circle).unwrap_or_else(|| panic!("a circle"));
        assert_eq!(o.kind, OutlineKind::Round);
        assert!((o.w - 3.0).abs() < 1e-9, "{o:?}");
        let halves = EntityKind::LwPolyline(LwPolyline {
            vertices: vec![
                PolyVertex { p: Vec2::new(-1.5, 0.0), bulge: 1.0, ..Default::default() },
                PolyVertex { p: Vec2::new(1.5, 0.0), bulge: 1.0, ..Default::default() },
            ],
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        });
        assert_eq!(outline(c, 1.0, &pieces(vec![halves])).map(|o| o.kind), Some(OutlineKind::Round));
        let chords: Vec<[f64; 2]> = (0..16).map(|k| f64::from(k) * std::f64::consts::TAU / 16.0).map(|a| [1.5 * a.cos(), 1.5 * a.sin()]).collect();
        assert_eq!(outline(c, 1.0, &pieces(vec![poly(&chords)])).map(|o| o.kind), Some(OutlineKind::Round));
        let oval: Vec<[f64; 2]> = (0..24).map(|k| f64::from(k) * std::f64::consts::TAU / 24.0).map(|a| [2.2 * a.cos(), 1.2 * a.sin()]).collect();
        let o = outline(c, 1.0, &pieces(vec![poly(&oval)])).unwrap_or_else(|| panic!("an oval"));
        assert_eq!(o.kind, OutlineKind::Round);
        assert!((o.w - 4.4).abs() < 0.01 && (o.h - 2.4).abs() < 0.01, "{o:?}");
        // Lettered plain, a pipe passing by: none. Hostile numbers: none.
        assert_eq!(outline(c, 1.0, &pieces(vec![line([-20.0, -3.0], [20.0, -3.0])])), None);
        assert_eq!(outline(Vec2::new(f64::NAN, 0.0), 1.0, &boxed), None);
        assert_eq!(outline(c, 0.0, &boxed), None);
    }

    /// The legend's square takes a mark in a square of its size (a wider one for a two-digit mark),
    /// not a hexagon, a circle, a table's cell or a square much smaller.
    #[test]
    fn the_legend_tag_takes_its_own_shape_about_its_size() {
        let tag = LegendTag {
            outline: Outline { kind: OutlineKind::Box, w: 1.5, h: 1.5 },
            sheet: "M-5".into(),
            label: "PLUMBING FIXTURE PLAN MARK TAG".into(),
            others: Vec::new(),
        };
        let o = |kind, w, h| Some(Outline { kind, w, h });
        assert!(tag.takes(o(OutlineKind::Box, 1.6, 1.4).as_ref(), 1));
        assert!(tag.takes(o(OutlineKind::Box, 2.4, 1.5).as_ref(), 2));
        assert!(!tag.takes(o(OutlineKind::Box, 2.4, 1.5).as_ref(), 1));
        assert!(!tag.takes(o(OutlineKind::Slanted, 1.5, 1.5).as_ref(), 1));
        assert!(!tag.takes(o(OutlineKind::Round, 1.5, 1.5).as_ref(), 1));
        assert!(!tag.takes(o(OutlineKind::Box, 10.0, 2.5).as_ref(), 1));
        assert!(!tag.takes(o(OutlineKind::Box, 0.9, 0.9).as_ref(), 1));
        assert!(!tag.takes(None, 1));
        assert!(is_bare_mark("7") && is_bare_mark("11") && is_bare_mark("B") && !is_bare_mark("P-1") && !is_bare_mark("WC"));
        // A box drawn with its sides in short pieces is no round shape.
        let mut sides: Vec<[f64; 2]> = Vec::new();
        for k in 0..3 {
            let t = f64::from(k) / 3.0;
            sides.extend([[-0.8 + 1.6 * t, -0.8], [0.8, -0.8 + 1.6 * t], [0.8 - 1.6 * t, 0.8], [-0.8, 0.8 - 1.6 * t]]);
        }
        sides.sort_by(|a, b| a[1].atan2(a[0]).total_cmp(&b[1].atan2(b[0])));
        assert_eq!(outline(Vec2::new(0.0, 0.0), 1.0, &pieces(vec![poly(&sides)])).map(|o| o.kind), Some(OutlineKind::Box));
        assert!(is_fixture_tag_label("PLUMBING  FIXTURE PLAN MARK TAG", false));
        assert!(is_fixture_tag_label("FIXTURE TAG", true) && !is_fixture_tag_label("FIXTURE TAG", false));
        assert!(!is_fixture_tag_label("LIGHT FIXTURE TAG", true));
        assert!(!is_fixture_tag_label("DRAINAGE PIPE SPECIALTY TAG", true));
        // The legend's drainage specialty tag, a larger box, takes a drain's letter in its size
        // too (fix-r02-fixtures-dropped-regression); still no hexagon or circle.
        assert!(is_specialty_tag_label("DRAINAGE  PIPE SPECIALTY TAG") && !is_specialty_tag_label("PLUMBING FIXTURE PLAN MARK TAG"));
        assert!(!tag.takes(o(OutlineKind::Box, 2.7, 2.7).as_ref(), 1));
        let both = LegendTag { others: vec![(Outline { kind: OutlineKind::Box, w: 2.7, h: 2.7 }, "DRAINAGE PIPE SPECIALTY TAG".into())], ..tag };
        assert!(both.takes(o(OutlineKind::Box, 2.7, 2.7).as_ref(), 1) && both.takes(o(OutlineKind::Box, 1.6, 1.4).as_ref(), 1));
        assert!(!both.takes(o(OutlineKind::Slanted, 2.7, 2.7).as_ref(), 1) && !both.takes(o(OutlineKind::Round, 2.7, 2.7).as_ref(), 1));
        assert!(both.said().contains("DRAINAGE PIPE SPECIALTY TAG"), "{}", both.said());
    }
}
