//! The base round a room as runs on its wall faces (Q6866).
//!
//! Base is laid the way a finisher lays it: along each wall face of the room, at the floor, at
//! the scheduled height (else the rules') and the base's thickness, one run per straight stretch
//! of face. A run stops at a door's opening or swing ([`DoorZone`]), where the room's outline has
//! no wall face along it (a side open to another space), and where something fixed stands
//! against the wall at the floor: casework, a tub, a floor-standing appliance or unit (the rules'
//! `finishes.base_stops` words; what stands off the wall or open below, a water closet or a
//! framed vanity, keeps the base behind it). Its length is its runs'; the room's perimeter less
//! its doors, what stands against its walls and its open sides is said on every run, so the runs
//! add up to it. A level with no built walls has the room's outline for its faces.
//!
//! Every scan is capped (hostile models); nothing here panics.

use super::*;
use cadaddy_mepfix::key;

/// Most standing elements looked at, and most vertices of one looked at for its footprint.
const MAX_STANDING: usize = 100_000;
const MAX_HULL_POINTS: usize = 4_096;
/// A face runs along a side of a room's outline within this angle (its cosine, about 10°).
const PARALLEL_COS: f64 = 0.985;
/// Slack past a face's ends, inches: faces of two walls meet at a joint or a corner.
const FACE_END_SLACK_IN: f64 = 0.5;
/// Two steps of one side are one run while their faces are within this of each other, inches.
const SAME_FACE_IN: f64 = 0.5;

/// The base rules (`finishes.base_*`).
pub(super) struct BaseRules {
    pub height_in: f64,
    pub thick_in: f64,
    face_reach_in: f64,
    min_run_in: f64,
    gap_in: f64,
    floor_reach_in: f64,
    clear_in: f64,
    words: Vec<String>,
    pub why: String,
}

impl BaseRules {
    pub(super) fn of(r: &Rules) -> BaseRules {
        let pos = |path: &str, fallback: f64| Some(r.num(path, fallback)).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(fallback);
        BaseRules {
            height_in: pos("finishes.base_height_in", 4.0).max(0.5),
            thick_in: pos("finishes.base_thick_in", 0.125).max(0.01),
            face_reach_in: pos("finishes.base_face_reach_in", 3.0),
            min_run_in: pos("finishes.base_min_run_in", 3.0),
            gap_in: pos("finishes.base_stops_gap_in", 2.5),
            floor_reach_in: pos("finishes.base_face_floor_in", 2.0),
            clear_in: pos("finishes.base_stops_clear_in", 0.5),
            words: r.words("finishes.base_stops"),
            why: r.source_text("finishes.base_stops"),
        }
    }
}

impl BaseRules {
    /// The rules a rail on the wall faces is laid by (Q6914): the base's, its top `top_in` over
    /// the floor (the faces it runs on stand at least that high; what stands against the wall
    /// under it breaks it), standing `thick_in` off the face, no run shorter than `min_run_in`.
    pub(super) fn rail(&self, top_in: f64, thick_in: f64, min_run_in: f64) -> BaseRules {
        BaseRules {
            height_in: top_in.max(0.5),
            thick_in: thick_in.max(0.01),
            face_reach_in: self.face_reach_in,
            min_run_in: min_run_in.max(self.min_run_in),
            gap_in: self.gap_in,
            floor_reach_in: self.floor_reach_in,
            clear_in: self.clear_in,
            words: self.words.clone(),
            why: self.why.clone(),
        }
    }
}

/// Something fixed standing on the floor that base does not run behind: its footprint (convex),
/// its bottom and top, its level (lower case) and what it is.
#[derive(Debug)]
pub(super) struct Standing {
    pub level: String,
    hull: Vec<Vec2>,
    lo: Vec2,
    hi: Vec2,
    z0: f64,
    z1: f64,
    pub what: String,
}

impl Standing {
    fn holds(&self, p: Vec2) -> bool {
        p.x >= self.lo.x && p.x <= self.hi.x && p.y >= self.lo.y && p.y <= self.hi.y && cadaddy_geom::point_in_polygon(&self.hull, p)
    }
    /// Whether its plan box comes within `m` of the box `lo`-`hi`.
    pub(super) fn near(&self, lo: Vec2, hi: Vec2, m: f64) -> bool {
        self.lo.x <= hi.x + m && self.hi.x >= lo.x - m && self.lo.y <= hi.y + m && self.hi.y >= lo.y - m
    }
}

/// The model's casework, plumbing fixtures, equipment and appliances whose words name one of the
/// base rules' stops (`tub shower P-3`, `PTAC-1`, a base cabinet).
pub(super) fn standing(d: &Drawing, br: &BaseRules) -> Vec<Standing> {
    if br.words.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in
        d.model.iter().filter(|e| matches!(super::super::super::wallgen::made_as(e).as_deref(), Some("casework" | "device" | "equipment" | "mep")))
    {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let ps = props::read(&e.common.xdata);
        let tags: Vec<&str> = e.common.xdata.iter().filter(|t| t.code == 1000).map(|t| t.value.as_str()).take(256).collect();
        // A plumbing fixture of the devices, the equipment of the mechanical work; any casework.
        let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
        let is = match super::super::super::wallgen::made_as(e).as_deref() {
            Some("device") => kind.eq_ignore_ascii_case("plumbing_fixture") || kind.eq_ignore_ascii_case("plumbing fixture"),
            Some("mep") => tags.iter().any(|t| t.eq_ignore_ascii_case("kind:equipment")),
            _ => true,
        };
        if !is {
            continue;
        }
        // What it is: its properties' words and its tags' (`tag:PTAC-1`, `part:equipment:ptac`).
        let mut text = [key::KIND, "type", key::TYPE_MARK, "tag", "fixture", "name", "description", "equipment"]
            .iter()
            .filter_map(|k| ps.get(k).map(Prop::text))
            .collect::<Vec<_>>()
            .join(" ");
        for t in tags.iter().filter(|t| ["tag:", "part:", "title:", "type:"].iter().any(|p| t.starts_with(p))) {
            text.push(' ');
            text.push_str(t);
        }
        let text = text.replace(['_', ':'], " ");
        let p = accessories::padded(&text);
        if !br.words.iter().any(|w| {
            let w = accessories::padded(w);
            !w.trim().is_empty() && p.contains(&w)
        }) {
            continue;
        }
        let pts: Vec<Vec3> = m.vertices.iter().take(MAX_HULL_POINTS).copied().filter(|v| v.is_finite()).collect();
        let (z0, z1) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(v.z), a.1.max(v.z)));
        let hull = hull(pts.iter().map(|v| v.xy()).collect());
        if hull.len() < 3 || !(z0.is_finite() && z1 > z0) {
            continue;
        }
        let (lo, hi) = hull.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |a, p| {
            (Vec2::new(a.0.x.min(p.x), a.0.y.min(p.y)), Vec2::new(a.1.x.max(p.x), a.1.y.max(p.y)))
        });
        let what = ["type", key::TYPE_MARK, key::KIND]
            .iter()
            .find_map(|k| ps.get(k).map(Prop::text).filter(|t| !t.trim().is_empty()))
            .or_else(|| tags.iter().find_map(|t| t.strip_prefix("tag:")).map(str::to_string))
            .unwrap_or_default();
        let level = super::super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase();
        out.push(Standing { level, hull, lo, hi, z0, z1, what: what.trim().chars().take(60).collect() });
        if out.len() >= MAX_STANDING {
            break;
        }
    }
    out
}

/// A plan point set's convex hull, counter-clockwise (monotone chain).
fn hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
    if pts.len() < 3 {
        return pts;
    }
    // Whether the last two of a chain and `p` turn clockwise (or run straight on).
    let bends = |chain: &[Vec2], p: Vec2| matches!(chain, [.., o, a] if (*a - *o).cross(p - *o) <= 0.0);
    let mut lower: Vec<Vec2> = Vec::new();
    for p in &pts {
        while bends(&lower, *p) {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for p in pts.iter().rev() {
        while bends(&upper, *p) {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// A room's floor in plan: its body's triangles (and the box round each).
pub(super) struct Region {
    tris: Vec<([Vec2; 3], Vec2, Vec2)>,
}

/// Most triangles of one room's floor looked at.
const MAX_TRIANGLES: usize = 20_000;

impl Region {
    /// The floor of a room's body (its faces at its lowest level, each fanned into triangles).
    pub(super) fn of(m: &Mesh) -> Option<Region> {
        let z = m.vertices.iter().map(|v| v.z).filter(|z| z.is_finite()).reduce(f64::min)?;
        let mut tris = Vec::new();
        for f in m.faces.iter().take(MAX_TRIANGLES) {
            let pts: Vec<Vec3> = f.v.iter().take(256).filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
            if pts.len() < 3 || pts.iter().any(|p| !p.is_finite() || (p.z - z).abs() > 1e-6) {
                continue;
            }
            let Some(o) = pts.first().map(|p| p.xy()) else { continue };
            for w in pts.windows(2).skip(1) {
                let [b, c] = match w {
                    [b, c] => [b.xy(), c.xy()],
                    _ => continue,
                };
                let lo = Vec2::new(o.x.min(b.x).min(c.x), o.y.min(b.y).min(c.y));
                let hi = Vec2::new(o.x.max(b.x).max(c.x), o.y.max(b.y).max(c.y));
                tris.push(([o, b, c], lo, hi));
            }
            if tris.len() >= MAX_TRIANGLES {
                break;
            }
        }
        (!tris.is_empty()).then_some(Region { tris })
    }

    pub(super) fn holds(&self, p: Vec2) -> bool {
        self.tris.iter().any(|([a, b, c], lo, hi)| {
            if p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y {
                return false;
            }
            let (d1, d2, d3) = ((*b - *a).cross(p - *a), (*c - *b).cross(p - *b), (*a - *c).cross(p - *c));
            !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
        })
    }
}

/// A wall face in plan as base is laid on it: from `a` along `u` for `len`, of wall `wall`,
/// standing from `z0` to `z1`.
#[derive(Clone, Copy, Debug)]
pub(super) struct FaceLine {
    pub a: Vec2,
    pub u: Vec2,
    pub len: f64,
    pub wall: Handle,
    pub z0: f64,
    pub z1: f64,
}

/// One run of base: from `a` to `b` on the wall face (its back), `n` into the room, the walls it
/// is on and what stops it at each end.
#[derive(Clone, Debug)]
pub(super) struct Run {
    pub a: Vec2,
    pub b: Vec2,
    pub n: Vec2,
    pub walls: Vec<Handle>,
    pub ends: [String; 2],
}

/// The base round one room: its runs, and its perimeter less them by why (plan units).
#[derive(Clone, Debug, Default)]
pub(super) struct Laid {
    pub runs: Vec<Run>,
    pub perimeter: f64,
    pub doors: f64,
    /// What stands against its walls, and how much of its outline each takes.
    pub behind: Vec<(String, f64)>,
    pub open: f64,
    /// Runs too short to lay (a sliver between a door's jamb and a corner).
    pub short: f64,
    /// Taken off runs that butt into another at an inside corner (its thickness).
    pub butt: f64,
    /// Where the outline has no wall face of the room's (the first [`MAX_OPEN_AT`] stretches).
    pub open_at: Vec<(Vec2, Vec2)>,
}

/// Most stretches with no wall face kept for the record.
const MAX_OPEN_AT: usize = 1_000;

impl Laid {
    pub(super) fn length(&self) -> f64 {
        self.runs.iter().map(|r| r.a.dist(r.b)).sum()
    }
    pub(super) fn behind_total(&self) -> f64 {
        self.behind.iter().map(|b| b.1).sum()
    }
}

/// What one step of a room's outline is, for its base.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// Base, on a face this far into the room from the outline, of this wall.
    Base(f64, Option<Handle>),
    Door,
    Open,
    Behind(usize),
}

/// What stops a run at a step that is no base.
fn stop_name(s: Option<Step>, standing: &[&Standing]) -> String {
    match s {
        None => "corner".into(),
        Some(Step::Base(..)) => "face".into(),
        Some(Step::Door) => "door".into(),
        Some(Step::Open) => "no wall face".into(),
        Some(Step::Behind(i)) => standing.get(i).map(|x| x.what.clone()).unwrap_or_default(),
    }
}

/// The base round a room's `outline` at floor `z`: the doors of its level, the wall faces near
/// it (none: the outline is its faces), what stands on its floor and its floor's region (`upf`:
/// units per foot). A side of the outline whose room side is not the room's floor (an outline
/// traced round a wall standing in the room and back) and a stretch of face laid once already
/// (the same face traced twice) get no base.
#[allow(clippy::too_many_arguments)]
pub(super) fn lay(
    outline: &[Vec2],
    doors: &[&DoorZone],
    faces: &[FaceLine],
    standing: &[&Standing],
    region: Option<&Region>,
    z: f64,
    br: &BaseRules,
    upf: f64,
) -> Laid {
    let inch = upf / 12.0;
    let n = outline.len();
    let sides: Vec<(Vec2, Vec2)> = (0..n).filter_map(|i| Some((*outline.get(i)?, *outline.get((i + 1) % n)?))).collect();
    let mut out = Laid { perimeter: sides.iter().map(|(a, b)| a.dist(*b)).filter(|l| l.is_finite()).sum(), ..Laid::default() };
    if !(out.perimeter > 0.0 && inch.is_finite() && inch > 0.0) {
        return out;
    }
    // Into the room: left of each side of a counter-clockwise outline.
    let into = if cadaddy_geom::shoelace(outline) >= 0.0 { 1.0 } else { -1.0 };
    let zones = DoorZones::new(outline, doors, upf);
    // Faces standing at the floor (not a header's face over an opening).
    let faces: Vec<&FaceLine> = faces.iter().filter(|f| f.z0 <= z + br.floor_reach_in * inch && f.z1 >= z + br.height_in * inch).collect();
    let walled = !faces.is_empty();
    // What stands with its bottom under the base's top (no room for the base under it).
    let standing: Vec<&Standing> =
        standing.iter().copied().filter(|s| s.z0 < z + (br.height_in + br.clear_in) * inch && s.z1 >= z + br.height_in * inch).collect();
    let step = (BASE_STEP_IN * inch).max(out.perimeter / MAX_BASE_STEPS as f64);
    let reach = br.face_reach_in * inch;
    let slack = FACE_END_SLACK_IN * inch;
    let gap = br.gap_in * inch;
    let mut behind: BTreeMap<usize, f64> = BTreeMap::new();
    for (si, (a, b)) in sides.iter().copied().enumerate() {
        let l = a.dist(b);
        if !(l.is_finite() && l > 1e-12) {
            continue;
        }
        let u = (b - a) * (1.0 / l);
        let nn = u.perp() * into;
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
        let near_faces: Vec<&FaceLine> = faces
            .iter()
            .copied()
            .filter(|f| f.u.dot(u).abs() >= PARALLEL_COS)
            .filter(|f| {
                let e = f.a + f.u * f.len;
                f.a.x.min(e.x) <= hi.x + reach && f.a.x.max(e.x) >= lo.x - reach && f.a.y.min(e.y) <= hi.y + reach && f.a.y.max(e.y) >= lo.y - reach
            })
            .collect();
        let near_standing: Vec<usize> = standing.iter().enumerate().filter(|(_, s)| s.near(lo, hi, reach + gap)).map(|(i, _)| i).collect();
        let k = (l / step).ceil().clamp(1.0, MAX_BASE_STEPS as f64) as usize;
        let piece = l / k as f64;
        let steps: Vec<Step> = (0..k)
            .map(|i| {
                let p = a.lerp(b, (i as f64 + 0.5) / k as f64);
                if zones.holds(si, p, (a, b), upf) {
                    return Step::Door;
                }
                // The face along it: the nearest within reach, along it there.
                let face = if walled {
                    near_faces
                        .iter()
                        .filter_map(|f| {
                            let s = (p - f.a).dot(f.u);
                            let off = (f.a - p).dot(nn);
                            (s >= -slack && s <= f.len + slack && off.abs() <= reach).then_some((off, f.wall))
                        })
                        .min_by(|x, y| x.0.abs().total_cmp(&y.0.abs()))
                } else {
                    Some((0.0, Handle(0)))
                };
                let Some((off, wall)) = face else { return Step::Open };
                // The room's own floor on its room side, and not laid already.
                if region.is_some_and(|r| !r.holds(p + nn * (0.5 * inch))) {
                    return Step::Open;
                }
                let at = p + nn * off;
                if out.runs.iter().any(|r| r.n.dot(nn) > 0.99 && seg_dist(at, r.a, r.b) < 0.1 * inch) {
                    return Step::Open;
                }
                // Something standing against the face there, its gap or less out from it.
                let probes = [0.25 * inch, gap / 2.0, gap];
                if let Some(j) =
                    near_standing.iter().copied().find(|j| standing.get(*j).is_some_and(|s| probes.iter().any(|g| s.holds(at + nn * *g))))
                {
                    return Step::Behind(j);
                }
                Step::Base(off, walled.then_some(wall))
            })
            .collect();
        // The steps as runs: base steps on one face in a row.
        let mut i = 0;
        while i < k {
            match steps.get(i).copied() {
                Some(Step::Door) => out.doors += piece,
                Some(Step::Open) => {
                    out.open += piece;
                    let (s0, s1) = (a + u * (i as f64 * piece), a + u * ((i + 1) as f64 * piece));
                    let n_open = out.open_at.len();
                    match out.open_at.last_mut() {
                        Some(last) if last.1.dist(s0) < 1e-9 && (last.1 - last.0).cross(u).abs() < 1e-9 * l.max(1.0) => last.1 = s1,
                        _ if n_open < MAX_OPEN_AT => out.open_at.push((s0, s1)),
                        _ => {}
                    }
                }
                Some(Step::Behind(j)) => *behind.entry(j).or_default() += piece,
                _ => {}
            }
            let Some(Step::Base(off0, _)) = steps.get(i).copied() else {
                i += 1;
                continue;
            };
            let start = i;
            let (mut offs, mut walls) = (0.0, Vec::new());
            let mut last = off0;
            while let Some(Step::Base(off, wall)) = steps.get(i).copied() {
                if (off - last).abs() > SAME_FACE_IN * inch {
                    break;
                }
                offs += off;
                last = off;
                if let Some(w) = wall.filter(|w| !walls.contains(w)) {
                    walls.push(w);
                }
                i += 1;
            }
            let len = (i - start) as f64 * piece;
            if len < br.min_run_in * inch {
                out.short += len;
                continue;
            }
            let off = offs / (i - start) as f64;
            let before = if start == 0 { None } else { steps.get(start - 1).copied() };
            let after = steps.get(i).copied();
            out.runs.push(Run {
                a: a + u * (start as f64 * piece) + nn * off,
                b: a + u * (i as f64 * piece) + nn * off,
                n: nn,
                walls,
                ends: [stop_name(before, &standing), stop_name(after, &standing)],
            });
        }
    }
    out.behind = behind.into_iter().filter_map(|(j, l)| Some((standing.get(j)?.what.clone(), l))).collect();
    // At an inside corner the later run butts into the one laid first (they never overlap).
    let t = br.thick_in * inch;
    for i in 0..out.runs.len() {
        let Some(r) = out.runs.get(i).cloned() else { continue };
        let l = r.a.dist(r.b);
        if !(l.is_finite() && l > 2.0 * t) {
            continue;
        }
        let u = (r.b - r.a) * (1.0 / l);
        let taken = |p: Vec2| {
            out.runs.iter().take(i).any(|q| {
                let lq = q.a.dist(q.b);
                if !(lq.is_finite() && lq > 1e-12) {
                    return false;
                }
                let uq = (q.b - q.a) * (1.0 / lq);
                let (s, d) = ((p - q.a).dot(uq), (p - q.a).dot(q.n));
                s > 0.0 && s < lq && d > 0.0 && d < t
            })
        };
        let mid = r.n * (t / 2.0);
        let (cut_a, cut_b) = (taken(r.a + u * (t / 2.0) + mid), taken(r.b - u * (t / 2.0) + mid));
        if let Some(r) = out.runs.get_mut(i) {
            if cut_a {
                r.a += u * t;
                out.butt += t;
            }
            if cut_b {
                r.b -= u * t;
                out.butt += t;
            }
        }
    }
    // A run the butt joints left shorter than the shortest laid is not laid.
    let min = br.min_run_in * inch;
    let (keep, drop): (Vec<Run>, Vec<Run>) = std::mem::take(&mut out.runs).into_iter().partition(|r| r.a.dist(r.b) >= min);
    out.short += drop.iter().map(|r| r.a.dist(r.b)).sum::<f64>();
    out.runs = keep;
    out
}

/// A room's doors as its base meets them: the recorded zones near it, and the doors with no
/// recorded zone by the side of it nearest each (its width taken out of that side there).
pub(super) struct DoorZones<'a> {
    zones: Vec<&'a DoorZone>,
    /// By side: the middle along it and the half width of each unrecorded door by it.
    boxed: BTreeMap<usize, Vec<(f64, f64)>>,
}

impl<'a> DoorZones<'a> {
    pub(super) fn new(outline: &[Vec2], doors: &[&'a DoorZone], upf: f64) -> DoorZones<'a> {
        let n = outline.len();
        let sides: Vec<(Vec2, Vec2)> = (0..n).filter_map(|i| Some((*outline.get(i)?, *outline.get((i + 1) % n)?))).collect();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in outline {
            (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
        }
        let zones = doors
            .iter()
            .copied()
            .filter(|z| z.recorded())
            .filter(|z| {
                let e = z.extent(upf);
                e[0] <= x1 && e[2] >= x0 && e[1] <= y1 && e[3] >= y0
            })
            .collect();
        let mut boxed: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
        for z in doors.iter().filter(|z| !z.recorded()) {
            let (c, w) = z.boxed;
            let nearest = sides
                .iter()
                .enumerate()
                .map(|(i, (a, b))| (i, seg_dist(c, *a, *b)))
                .filter(|(_, d)| d.is_finite() && *d < upf)
                .min_by(|x, y| x.1.total_cmp(&y.1));
            if let Some((i, _)) = nearest
                && let Some((a, b)) = sides.get(i)
                && a.dist(*b) > 1e-12
            {
                let u = (*b - *a) * (1.0 / a.dist(*b));
                boxed.entry(i).or_default().push(((c - *a).dot(u), w / 2.0));
            }
        }
        DoorZones { zones, boxed }
    }

    /// Whether a point of side `si` (`a`-`b`) of the outline is a door's, not a wall face's.
    pub(super) fn holds(&self, si: usize, p: Vec2, (a, b): (Vec2, Vec2), upf: f64) -> bool {
        if self.boxed.get(&si).is_some_and(|ds| {
            let l = a.dist(b);
            let s = if l > 1e-12 { (p - a).dot((b - a) * (1.0 / l)) } else { 0.0 };
            ds.iter().any(|(m, half)| (s - m).abs() <= *half)
        }) {
            return true;
        }
        let (sx0, sy0, sx1, sy1) = (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        self.zones.iter().any(|z| {
            let e = z.extent(upf);
            e[0] <= sx1 && e[2] >= sx0 && e[1] <= sy1 && e[3] >= sy0 && z.holds(p, (a, b), upf)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> BaseRules {
        BaseRules {
            height_in: 4.0,
            thick_in: 0.125,
            face_reach_in: 3.0,
            min_run_in: 3.0,
            gap_in: 2.5,
            floor_reach_in: 2.0,
            clear_in: 0.5,
            words: vec!["TUB".into(), "BASE CABINET".into()],
            why: "test".into(),
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn face(a: [f64; 2], b: [f64; 2], h: u64) -> FaceLine {
        let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        FaceLine { a, u: (b - a) * (1.0 / a.dist(b)), len: a.dist(b), wall: Handle(h), z0: 0.0, z1: 96.0 }
    }

    fn standing(lo: [f64; 2], hi: [f64; 2], z1: f64, what: &str) -> Standing {
        let (lo, hi) = (Vec2::new(lo[0], lo[1]), Vec2::new(hi[0], hi[1]));
        Standing { level: "l1".into(), hull: rect(lo.x, lo.y, hi.x, hi.y), lo, hi, z0: 0.0, z1, what: what.into() }
    }

    /// A 10' x 8' room (inches) on its four walls' faces; a 3' door in the south wall, a 60" tub
    /// in the north-east corner against the north and east walls, a cabinet standing 1" off the
    /// west wall, a chair-height box 6" off it (not against it) and a 2" floor drain box against
    /// the south wall.
    #[test]
    fn base_runs_on_the_faces_stopping_at_doors_and_what_stands_against_the_walls() {
        let upf = 12.0;
        let outline = rect(0.0, 0.0, 120.0, 96.0);
        let faces = [
            face([0.0, 0.0], [120.0, 0.0], 1),
            face([120.0, 0.0], [120.0, 96.0], 2),
            face([0.0, 96.0], [120.0, 96.0], 3),
            face([0.0, 0.0], [0.0, 96.0], 4),
        ];
        let door =
            DoorZone { opening: Some((Vec2::new(30.0, 0.0), Vec2::new(1.0, 0.0), 36.0, 2.5)), swing: None, boxed: (Vec2::new(30.0, 0.0), 36.0) };
        let tub = standing([60.0, 66.0], [120.0, 96.0], 16.0, "tub shower");
        let cab = standing([1.0, 20.0], [25.0, 50.0], 34.5, "base cabinet");
        let loose = standing([6.0, 60.0], [30.0, 80.0], 30.0, "base cabinet");
        let drain = standing([80.0, 0.0], [90.0, 6.0], 2.0, "tub");
        let laid = lay(&outline, &[&door], &faces, &[&tub, &cab, &loose, &drain], None, 0.0, &rules(), upf);
        let near = |a: f64, b: f64, what: &str| assert!((a - b).abs() < 0.3, "{what}: {a} vs {b}");
        near(laid.perimeter, 432.0, "perimeter");
        // (the opening's width and its jambs' slack)
        near(laid.doors, 37.0, "the door's opening");
        // The tub's back (60") and its end (30"), the cabinet's back (30").
        near(laid.behind_total(), 120.0, "behind the tub and the cabinet");
        near(laid.open, 0.0, "every side has its wall face");
        // (three inside corners: a run butts into the one laid first, 1/8" short)
        near(laid.butt, 0.375, "the butt joints");
        near(laid.length(), 432.0 - 37.0 - 120.0 - 0.375, "the runs");
        near(laid.length() + laid.doors + laid.behind_total() + laid.open + laid.short + laid.butt, laid.perimeter, "the runs add up");
        // South: 11 1/2" and 71 1/2" either side of the door; east: 66" up to the tub; north: 60"
        // past it; west: 20" below the cabinet and 46" above it.
        let mut lens: Vec<f64> = laid.runs.iter().map(|r| r.a.dist(r.b)).collect();
        lens.sort_by(f64::total_cmp);
        let want = [11.5, 19.875, 45.875, 60.0, 65.875, 71.5];
        assert!(lens.len() == want.len() && lens.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{lens:?}: {:?}", laid.runs);
        // No two runs overlap.
        for (i, a) in laid.runs.iter().enumerate() {
            for b in laid.runs.iter().skip(i + 1) {
                let body = |r: &Run| {
                    let (p, q) = (r.a, r.b + r.n * 0.125);
                    (Vec2::new(p.x.min(q.x), p.y.min(q.y)), Vec2::new(p.x.max(q.x), p.y.max(q.y)))
                };
                let ((alo, ahi), (blo, bhi)) = (body(a), body(b));
                let ov = (ahi.x.min(bhi.x) - alo.x.max(blo.x)).min(ahi.y.min(bhi.y) - alo.y.max(blo.y));
                assert!(ov <= 1e-9, "{a:?} {b:?}");
            }
        }
        // Every run on a wall face, into the room, its walls named.
        for r in &laid.runs {
            assert_eq!(r.walls.len(), 1, "{r:?}");
            let on_face = faces.iter().any(|f| (r.a - f.a).cross(f.u).abs() < 1e-6 && (r.b - f.a).cross(f.u).abs() < 1e-6);
            assert!(on_face, "{r:?}");
            assert!(point_in(&outline, r.a.lerp(r.b, 0.5) + r.n * 1.0), "{r:?}");
        }
        assert!(laid.runs.iter().any(|r| r.ends.contains(&"door".to_string())));
        assert!(laid.runs.iter().any(|r| r.ends.contains(&"tub shower".to_string())));
    }

    /// A through-wall unit on its sleeve 4" up stands over the base's top: no base under it; one
    /// hung a foot up (a wall cabinet, a heater) keeps the base under it.
    #[test]
    fn base_stops_under_what_stands_on_its_sleeve() {
        let upf = 12.0;
        let outline = rect(0.0, 0.0, 120.0, 96.0);
        let mut unit = standing([40.0, 0.0], [82.0, 14.0], 20.0, "PTAC-1");
        unit.z0 = 4.0;
        let mut hung = standing([90.0, 0.0], [110.0, 12.0], 42.0, "BASE CABINET");
        hung.z0 = 12.0;
        let mut r = rules();
        r.words.push("PTAC".into());
        let laid = lay(&outline, &[], &[], &[&unit, &hung], None, 0.0, &r, upf);
        assert_eq!(laid.behind.len(), 1, "{laid:?}");
        assert!((laid.behind_total() - 42.0).abs() < 0.3, "{laid:?}");
    }

    fn point_in(poly: &[Vec2], p: Vec2) -> bool {
        cadaddy_geom::point_in_polygon(poly, p)
    }

    /// A side with no wall face along it (open to the next space) gets no base; the outline traced
    /// half a wall off its faces lays the runs on the faces; a level with no walls has the outline
    /// for its faces; a clockwise outline lays the same runs.
    #[test]
    fn base_lies_on_the_faces_and_not_across_an_open_side() {
        let upf = 12.0;
        let outline = rect(0.0, 0.0, 120.0, 96.0);
        // No east wall; the others 2 1/2" outside the outline (traced on the walls' lines).
        let faces = [face([0.0, -2.5], [120.0, -2.5], 1), face([0.0, 98.5], [120.0, 98.5], 3), face([-2.5, 0.0], [-2.5, 96.0], 4)];
        let laid = lay(&outline, &[], &faces, &[], None, 0.0, &rules(), upf);
        assert!((laid.open - 96.0).abs() < 0.3, "{laid:?}");
        assert!((laid.length() + laid.butt - 336.0).abs() < 0.3, "{laid:?}");
        for r in &laid.runs {
            assert!(faces.iter().any(|f| (r.a - f.a).cross(f.u).abs() < 1e-6), "the run on its face: {r:?}");
        }
        // A wall face over a door's head (not down to the floor) is no face for base.
        let mut header = face([120.0, 0.0], [120.0, 96.0], 2);
        header.z0 = 84.0;
        let laid = lay(&outline, &[], &[faces[0], faces[1], faces[2], header], &[], None, 0.0, &rules(), upf);
        assert!((laid.open - 96.0).abs() < 0.3, "{laid:?}");
        // No walls built: the outline is the faces.
        let laid = lay(&outline, &[], &[], &[], None, 0.0, &rules(), upf);
        assert!((laid.length() - (432.0 - 4.0 * 0.125)).abs() < 1e-6 && laid.runs.len() == 4, "{laid:?}");
        let mut cw = outline.clone();
        cw.reverse();
        let laid_cw = lay(&cw, &[], &[], &[], None, 0.0, &rules(), upf);
        assert_eq!(laid_cw.runs.len(), 4);
        for r in &laid_cw.runs {
            assert!(point_in(&outline, r.a.lerp(r.b, 0.5) + r.n * 1.0), "into the room: {r:?}");
        }
        // A sliver shorter than the shortest run is not laid; it is said.
        let tub = standing([2.0, 0.0], [120.0, 30.0], 16.0, "tub");
        let laid = lay(&outline, &[], &[], &[&tub], None, 0.0, &rules(), upf);
        assert!((laid.short - 2.0).abs() < 0.3, "{laid:?}");
        let sum = laid.length() + laid.doors + laid.behind_total() + laid.open + laid.short + laid.butt;
        assert!((sum - laid.perimeter).abs() < 1e-6, "{laid:?}");
    }

    /// A room traced round a wall that stands into it from its outside wall, the wall's faces
    /// walked twice (as a merged room's body is): base once on each face of the room's floor,
    /// none along the wall's foot inside it.
    #[test]
    fn an_outline_walked_twice_lays_each_face_once() {
        let upf = 12.0;
        let p = |x: f64, y: f64| Vec2::new(x, y);
        let ring = [
            (0.0, 0.0),
            (58.0, 0.0),
            (58.0, 40.0),
            (62.0, 40.0),
            (62.0, 0.0),
            (58.0, 0.0),
            (58.0, 40.0),
            (62.0, 40.0),
            (62.0, 0.0),
            (120.0, 0.0),
            (120.0, 96.0),
            (0.0, 96.0),
        ];
        let ring: Vec<Vec2> = ring.iter().map(|(x, y)| p(*x, *y)).collect();
        // The floor: the room less the wall, as triangles.
        let mut m = super::super::super::super::wallgen::empty_mesh();
        for (x0, y0, x1, y1) in [(0.0, 0.0, 58.0, 96.0), (58.0, 40.0, 62.0, 96.0), (62.0, 0.0, 120.0, 96.0)] {
            let i = u32::try_from(m.vertices.len()).unwrap();
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                m.vertices.push(Vec3::new(x, y, 0.0));
            }
            m.faces.push(cadaddy_doc::MeshFace { v: vec![i, i + 1, i + 2], hidden: 0 });
            m.faces.push(cadaddy_doc::MeshFace { v: vec![i, i + 2, i + 3], hidden: 0 });
        }
        let region = Region::of(&m).unwrap();
        assert!(region.holds(p(10.0, 10.0)) && !region.holds(p(60.0, 10.0)) && region.holds(p(60.0, 50.0)));
        let laid = lay(&ring, &[], &[], &[], Some(&region), 0.0, &rules(), upf);
        assert!((laid.length() + laid.butt - 512.0).abs() < 1e-6 && laid.butt > 0.0, "{laid:?}");
        for (i, a) in laid.runs.iter().enumerate() {
            for b in laid.runs.iter().skip(i + 1) {
                let overlap = a.n.dot(b.n) > 0.99 && seg_dist(a.a.lerp(a.b, 0.5), b.a, b.b) < 0.01;
                assert!(!overlap, "{a:?} {b:?}");
            }
        }
        let sum = laid.length() + laid.doors + laid.behind_total() + laid.open + laid.short + laid.butt;
        assert!((sum - laid.perimeter).abs() < 1e-6, "{laid:?}");
    }

    #[test]
    fn hostile_rooms_lay_no_base() {
        let upf = 12.0;
        for outline in [vec![], vec![Vec2::new(0.0, 0.0)], vec![Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, 1.0), Vec2::new(2.0, 0.0)]] {
            let laid = lay(&outline, &[], &[], &[], None, 0.0, &rules(), upf);
            assert!(laid.runs.iter().all(|r| r.a.is_finite() && r.b.is_finite()), "{laid:?}");
        }
        let laid = lay(&rect(0.0, 0.0, 10.0, 10.0), &[], &[], &[], None, 0.0, &rules(), f64::NAN);
        assert!(laid.runs.is_empty());
        assert!(hull(vec![]).is_empty());
        assert_eq!(hull(vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.5, 0.5), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)]).len(), 4);
    }
}
