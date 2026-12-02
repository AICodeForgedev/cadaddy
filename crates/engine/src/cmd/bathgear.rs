//! Overcurrent devices out of bathrooms (Q6277, NEC 240.24(E)): no panel or load center in the
//! bathroom of a dwelling unit, a dormitory, or a guest room or suite of a hotel or motel.
//!
//! A space is a bathroom by what is drawn in it (NEC Article 100): a basin with a toilet, a urinal,
//! a tub or a shower. The fixtures are the model's plumbing fixtures on the fixtures the
//! architectural plans draw ([`super::fixturefit`]: `position_provenance` drawn), never where
//! their tags were set (a tag balloon sits 2 to 5 ft off its fixture, often across a wall). A
//! fixture still at its tag (`inferred`: nothing drawn near it) only makes a space unsure.
//!
//! Which space a panel is in is where someone stands to work on it: the point out from its face
//! (`front_in`). The fixtures of that space are those within `reach_ft` of it that no wall or door
//! stands between (a wall's piece over a door shuts the space as its door does). Which families
//! are basins and which the others, how far, and the code's words are rules data
//! (`coderules.json` E-OCPD-BATH); so are the rooms the code covers (a typical unit's rooms, or a
//! room whose name says it is a guest room or dwelling). Validate's E-GEAR-BATH fails a panel
//! whose front is in such a bathroom ([`super::validate_gear::check`]); the build's placer
//! ([`super::validate_gear::clear_face`]) never takes such a face for a panel only lettered or
//! laid out by CADaddy, and moves one whose place is such a face.

use cadaddy_mepfix::key;
use std::collections::BTreeSet;

use cadaddy_walk3d::BuildingSpec;

use super::coderules::{Bathroom, CodeRule};

/// The code rule's id in `coderules.json`.
pub(crate) const CODE_ID: &str = "E-OCPD-BATH";
/// Fixtures looked at, at most.
const MAX_FIXTURES: usize = 50_000;
/// Walls and doors weighed between two points, at most.
const MAX_BARRIERS: usize = 200_000;
/// A sight line this close to a wall's line (feet) is taken as through it (joints drawn apart).
const JOINT_FT: f64 = 1.0 / 12.0;

/// The code rule (`coderules.json` E-OCPD-BATH); a default (covering nothing) when missing.
pub(crate) fn code() -> CodeRule {
    super::coderules::rules().into_iter().find(|r| r.id == CODE_ID).unwrap_or_default()
}

/// Whether gear of `kind` holds the overcurrent devices the rule covers (a panelboard, a load
/// center; not a transformer or a switch).
pub(crate) fn covers(code: &CodeRule, kind: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    code.bathroom.is_some() && code.kinds.iter().any(|c| c.eq_ignore_ascii_case(&k))
}

/// Why a room is one the code covers (a typical unit's room, or its name), else `None`.
pub(crate) fn covered_room(code: &CodeRule, sp: &BuildingSpec, number: Option<&str>, name: Option<&str>) -> Option<String> {
    let number = number.map(str::trim).filter(|n| !n.is_empty());
    if code.rooms.unit_rooms
        && let Some(n) = number
        && let Some(t) = sp.unit_instances.as_array().into_iter().flatten().find_map(|i| {
            let num = i.get("number").and_then(serde_json::Value::as_str)?;
            num.trim().eq_ignore_ascii_case(n).then(|| i.get("type").and_then(serde_json::Value::as_str).unwrap_or_default().to_string())
        })
    {
        return Some(format!("room {n} is a guest or dwelling unit (unit type {t})"));
    }
    let name = name.map(|s| s.to_ascii_uppercase()).unwrap_or_default();
    let words: BTreeSet<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    code.rooms
        .name_words
        .iter()
        .find(|w| words.contains(w.trim().to_ascii_uppercase().as_str()))
        .map(|w| format!("room {} ({}) is a guest room or dwelling ({w})", number.unwrap_or("?"), name.trim()))
}

/// Whether a room's name says it is a bathroom (the rule's `room_words`).
pub(crate) fn names_bath(b: &Bathroom, name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| !w.is_empty() && b.room_words.iter().any(|r| r.trim().eq_ignore_ascii_case(w)))
}

/// How far a point is from a closed outline (0 inside).
pub(crate) fn off_outline(poly: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return f64::INFINITY;
    }
    let mut inside = false;
    let mut best = f64::INFINITY;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        best = best.min(seg_point(p, *a, *b));
    }
    if inside { 0.0 } else { best }
}

/// What a fixture is to a bathroom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Basin,
    Other,
}

/// A plumbing fixture of a bathroom's families: its tag, level, place (the caller's units), family
/// and role, and whether it sits on a drawn fixture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wet {
    pub id: String,
    pub level: String,
    pub at: [f64; 2],
    pub family: String,
    pub role: Role,
    pub drawn: bool,
}

impl Wet {
    fn words(&self) -> String {
        format!("{} {} ({})", self.family, self.id, if self.drawn { "on the fixture the plans draw" } else { "at its tag: no drawn fixture near" })
    }
}

/// The model's plumbing fixtures of a bathroom's families, each placed by `to(level, point)` (its
/// spec point in drawing units, into the caller's units).
pub(crate) fn fixtures(sp: &BuildingSpec, b: &Bathroom, to: &dyn Fn(&str, [f64; 2]) -> [f64; 2]) -> Vec<Wet> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rules = super::fixturefit::rules();
    let field = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| t.fields.get(k).map(|f| f.value.trim().to_string()).filter(|v| !v.is_empty());
    let named = |list: &[String], family: &str| list.iter().any(|w| w.trim().eq_ignore_ascii_case(family));
    let mut out = Vec::new();
    for t in sp.tags.iter().filter(|t| t.id.starts_with("device:") && t.kind == "plumbing_fixture").take(MAX_FIXTURES) {
        let Some(name) = ["fixture", "description", key::DEVICE_TYPE, "type", "name"].iter().find_map(|k| field(t, k)) else { continue };
        let Some((_, family)) = super::fixturefit::family_of(rules, &name) else { continue };
        let role = if named(&b.basin, &family.fixture) {
            Role::Basin
        } else if named(&b.with, &family.fixture) {
            Role::Other
        } else {
            continue;
        };
        let at = to(&t.level, [t.at_ft[0] * upf, t.at_ft[1] * upf]);
        if !at.iter().all(|v| v.is_finite()) {
            continue;
        }
        out.push(Wet {
            id: t.id.clone(),
            level: t.level.clone(),
            at,
            family: family.fixture.clone(),
            role,
            drawn: field(t, "position_provenance").is_some_and(|p| p.eq_ignore_ascii_case("drawn")),
        });
    }
    out
}

/// What the placer needs to keep a panel's front out of a bathroom: the rule, the fixtures near
/// (drawing units) and why its room is one the code covers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Near {
    pub rule: Bathroom,
    pub fixtures: Vec<Wet>,
    pub why_room: String,
}

/// The bathroom a panel's front is in: `sure` when a basin and one of the others both sit on
/// fixtures the plans draw; the fixtures that make it one and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub sure: bool,
    pub basin: Option<Wet>,
    pub with: Option<Wet>,
    pub why: String,
}

impl Found {
    /// The fixtures as evidence.
    pub(crate) fn evidence(&self) -> serde_json::Value {
        let one = |w: &Wet| serde_json::json!({"fixture": w.id, "family": w.family, "drawn": w.drawn, "at": [w.at[0], w.at[1]]});
        serde_json::json!({"basin": self.basin.as_ref().map(one), "with": self.with.as_ref().map(one)})
    }
}

/// Whether the space at `front` (on `level`; `upf` the units per foot of the points) is a
/// bathroom: the fixtures within the rule's reach of it that `blocked` (a wall or door between two
/// points) doesn't hide, nearest first. A basin and one of the others: a bathroom, `sure` when
/// both are on drawn fixtures; one of the others alone: unsure when the rule says a split bath is.
pub(crate) fn bathroom_at(
    front: [f64; 2],
    level: &str,
    wet: &[Wet],
    b: &Bathroom,
    upf: f64,
    same_level: &dyn Fn(&str, &str) -> bool,
    blocked: &dyn Fn([f64; 2], [f64; 2]) -> bool,
) -> Option<Found> {
    if !(upf.is_finite() && upf > 0.0 && b.reach_ft > 0.0 && front.iter().all(|v| v.is_finite())) {
        return None;
    }
    let reach = b.reach_ft * upf;
    let mut seen: Vec<(f64, &Wet)> = wet
        .iter()
        .filter(|w| same_level(&w.level, level))
        .map(|w| ((w.at[0] - front[0]).hypot(w.at[1] - front[1]), w))
        .filter(|(d, _)| *d <= reach)
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    let seen: Vec<&Wet> = seen.into_iter().filter(|(_, w)| !blocked(front, w.at)).map(|(_, w)| w).collect();
    let pick = |role: Role| seen.iter().find(|w| w.role == role && w.drawn).or_else(|| seen.iter().find(|w| w.role == role)).map(|w| (*w).clone());
    let (basin, with) = (pick(Role::Basin), pick(Role::Other));
    match (basin, with) {
        (Some(bs), Some(o)) => {
            let sure = bs.drawn && o.drawn;
            let why = if sure {
                format!("a bathroom: {} and {} in the space in front of it", bs.words(), o.words())
            } else {
                format!("maybe a bathroom: {} and {} in the space in front of it, one only where its tag was set", bs.words(), o.words())
            };
            Some(Found { sure, basin: Some(bs), with: Some(o), why })
        }
        (None, Some(o)) if b.split_unsure => Some(Found {
            sure: false,
            why: format!(
                "maybe a bathroom: {} in the space in front of it with no basin (a split bath: whether the compartment is a bathroom is the authority's call)",
                o.words()
            ),
            basin: None,
            with: Some(o),
        }),
        _ => None,
    }
}

/// A barrier between spaces: a wall's line with half its thickness (the caller's units).
pub(crate) type Barrier = ([f64; 2], [f64; 2], f64);

fn seg_point(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-12 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The least distance between two segments.
fn seg_seg(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> f64 {
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return 0.0;
    }
    seg_point(a, c, d).min(seg_point(b, c, d)).min(seg_point(c, a, b)).min(seg_point(d, a, b))
}

/// Whether the line from `a` to `b` passes through a barrier (within its half thickness and a
/// joint's width, `upf` the units per foot).
pub(crate) fn through(a: [f64; 2], b: [f64; 2], barriers: &[Barrier], upf: f64) -> bool {
    let joint = JOINT_FT * upf;
    barriers.iter().take(MAX_BARRIERS).any(|(p, q, half)| seg_seg(a, b, *p, *q) <= half.max(0.0) + joint)
}

/// A box's four sides as barriers.
pub(crate) fn box_sides(lo: [f64; 2], hi: [f64; 2]) -> [Barrier; 4] {
    let c = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
    [(c[0], c[1], 0.0), (c[1], c[2], 0.0), (c[2], c[3], 0.0), (c[3], c[0], 0.0)]
}

/// A closed outline's sides as barriers.
pub(crate) fn outline_sides(poly: &[[f64; 2]]) -> Vec<Barrier> {
    let n = poly.len();
    (0..n).filter_map(|i| Some((*poly.get(i)?, *poly.get((i + 1) % n)?, 0.0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wet(id: &str, family: &str, role: Role, at: [f64; 2], drawn: bool) -> Wet {
        Wet { id: id.into(), level: "L1".into(), at, family: family.into(), role, drawn }
    }

    fn rule() -> Bathroom {
        code().bathroom.expect("E-OCPD-BATH has its bathroom data")
    }

    #[test]
    fn the_code_rule_is_data() {
        let c = code();
        assert_eq!(c.cite, "NEC 240.24(E)");
        assert!(covers(&c, "load_center") && covers(&c, "Panel") && !covers(&c, "transformer") && !covers(&c, "disconnect"));
        let b = rule();
        assert!(b.basin.iter().any(|f| f == "lavatory") && b.with.iter().any(|f| f == "water closet") && b.with.iter().any(|f| f == "tub"));
        assert!(b.front_in > 0.0 && b.reach_ft > 0.0 && b.definition.contains("Article 100"));
    }

    #[test]
    fn a_basin_and_a_toilet_seen_from_the_front_make_a_bathroom() {
        // A 6' x 8' bath (0..6 x 0..8) beside a bedroom past the wall at x 6.
        let walls: Vec<Barrier> = vec![([6.0, 0.0], [6.0, 12.0], 0.25)];
        let fx = vec![wet("device:P-1", "lavatory", Role::Basin, [1.0, 6.5], true), wet("device:P-2", "water closet", Role::Other, [1.2, 2.0], true)];
        let b = rule();
        let same = |a: &str, z: &str| a.eq_ignore_ascii_case(z);
        let blocked = |p: [f64; 2], q: [f64; 2]| through(p, q, &walls, 1.0);
        let f = bathroom_at([4.0, 4.0], "L1", &fx, &b, 1.0, &same, &blocked).expect("in the bath");
        assert!(f.sure, "{f:?}");
        assert_eq!(f.basin.as_ref().map(|w| w.id.as_str()), Some("device:P-1"));
        // From the bedroom side of the wall: the same fixtures, behind it.
        assert_eq!(bathroom_at([8.0, 4.0], "L1", &fx, &b, 1.0, &same, &blocked), None);
        // At their tags only: unsure.
        let tags: Vec<Wet> = fx.iter().map(|w| Wet { drawn: false, ..w.clone() }).collect();
        assert!(bathroom_at([4.0, 4.0], "L1", &tags, &b, 1.0, &same, &blocked).is_some_and(|f| !f.sure));
        // A basin alone (a vanity outside the bath door) is no bathroom.
        assert_eq!(bathroom_at([4.0, 4.0], "L1", &fx[..1], &b, 1.0, &same, &blocked), None);
        // A toilet with no basin: a split bath, unsure.
        assert!(bathroom_at([4.0, 4.0], "L1", &fx[1..], &b, 1.0, &same, &blocked).is_some_and(|f| !f.sure && f.basin.is_none()));
        // Another level's fixtures are not here.
        assert_eq!(bathroom_at([4.0, 4.0], "L2", &fx, &b, 1.0, &same, &blocked), None);
    }

    #[test]
    fn sight_lines_stop_at_walls_and_their_joints() {
        let walls: Vec<Barrier> = vec![([0.0, 0.0], [0.0, 10.0], 0.25)];
        assert!(through([-2.0, 5.0], [2.0, 5.0], &walls, 1.0));
        assert!(!through([1.0, 5.0], [2.0, 5.0], &walls, 1.0));
        // Past the wall's end by less than its half thickness and a joint: still the wall.
        assert!(through([-2.0, 10.3], [2.0, 10.3], &walls, 1.0));
        assert!(!through([-2.0, 11.0], [2.0, 11.0], &walls, 1.0));
        assert!(through([-1.0, 1.0], [1.0, 1.0], &box_sides([-0.5, 0.0], [0.5, 3.0]), 1.0));
    }
}
