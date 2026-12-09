//! Which drawn swings are doors (Q6699).
//!
//! A plan draws a swing for every leaf that opens: a door's, but also a cabinet's, an
//! equipment's door, an access panel's and each toilet stall's. A swing in a wall gap is only a
//! door when it is a door's width: the narrowest door people pass through (rule data, else the
//! narrowest door the set's door schedule lists, when narrower), so a cabinet's or an access
//! panel's 13"–20" leaf is no door. A row of swings hung on one thin line, too thin to frame a
//! door in (a toilet partition's panel), none of them tagged from the door schedule, is the
//! stalls' doors: part of the toilet partitions, not doors of the building. A swing the door
//! schedule tags is always a door (its row sizes it). In a set with a door schedule (Q6903), a
//! swing it lists nowhere is a door only in a wall a door frame is set in: a lone stall's door hung
//! off a partition panel is the partition's.
//!
//! The numbers are the trade practice rule [`RULE_ID`] (`tradepractice.json`); with no such rule
//! every swing stays a door, as before.

use cadaddy_geom::Vec2;
use cadaddy_walk3d::{FamilyKind, ScheduleRow};
use serde_json::Value;

/// The trade practice rule (`tradepractice.json`) these limits come from.
pub(crate) const RULE_ID: &str = "A-SWING-IS-A-DOOR";

/// Most swings compared for rows (hostile plans): pairs are looked at only among this many.
const MAX_ROW_SWINGS: usize = 5_000;

/// The rule's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SwingRule {
    /// The narrowest door people pass through (inches).
    pub min_door_width_in: f64,
    /// How much narrower than that a drawn swing may print and still be one (inches: a leaf
    /// drawn to the stop, a print's rounding).
    pub width_slack_in: f64,
    /// The thinnest wall a door frame is set in (inches): a line thinner than this holding a
    /// swing is a partition panel (a toilet stall's), not a framed wall.
    pub min_framed_wall_in: f64,
    /// How far apart along their line the swings of one row of stalls hang, at most (feet).
    pub stall_row_ft: f64,
    /// How close the arcs of a pair's two leaves meet, at most (inches): one door, no row.
    pub pair_meet_in: f64,
    /// The fewest swings a row of stalls has (two doors side by side are two rooms' doors).
    pub stall_row_min: usize,
}

impl SwingRule {
    /// The rule as its data has it; none when the data has no such rule (every swing stays).
    pub(crate) fn load() -> Option<Self> {
        Self::from_value(&super::super::provenance::rule_data(RULE_ID))
    }

    pub(crate) fn from_value(v: &Value) -> Option<Self> {
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0);
        Some(Self {
            min_door_width_in: num("min_door_width_in")?,
            width_slack_in: num("width_slack_in").unwrap_or(0.0),
            min_framed_wall_in: num("min_framed_wall_in")?,
            stall_row_ft: num("stall_row_ft")?,
            pair_meet_in: num("pair_meet_in").unwrap_or(1.0),
            stall_row_min: num("stall_row_min").map_or(3, |n| n.round().clamp(2.0, 100.0) as usize),
        })
    }

    /// The narrowest swing taken for a door (inches): the rule's narrowest door, or the
    /// narrowest door the schedule lists when that is narrower, less the slack.
    pub(crate) fn narrowest_in(&self, rows: &[ScheduleRow]) -> f64 {
        let scheduled = rows
            .iter()
            .filter(|r| r.kind == FamilyKind::Door)
            .filter_map(|r| r.width_in)
            .filter(|w| w.is_finite() && *w > 0.0)
            .fold(f64::INFINITY, f64::min);
        (self.min_door_width_in.min(scheduled) - self.width_slack_in).max(0.0)
    }
}

/// Whether the schedule rows list any door: a set with a door schedule, whose doors are its rows.
pub(crate) fn lists_doors(rows: &[ScheduleRow]) -> bool {
    rows.iter().any(|r| r.kind == FamilyKind::Door)
}

/// A swing hung on a thin line: its hinge, its arc's ends, and the line's ends and thickness
/// (sheet units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThinSwing {
    pub hinge: Vec2,
    pub ends: [Vec2; 2],
    pub a: Vec2,
    pub b: Vec2,
    pub thickness: f64,
}

/// For each swing on a thin line, whether it stands in a row of stalls: at least `min` swings,
/// each hanging beside the next within `reach` (sheet units), their hinges lined up along its
/// line or across it (the stalls' front, or the dividers the stalls hang from). The two leaves of
/// a pair (their arcs meeting within `meet`) are one door; a lone swing, or two side by side
/// (two rooms' doors), are left doors.
pub(crate) fn in_rows(swings: &[ThinSwing], reach: f64, meet: f64, min: usize) -> Vec<bool> {
    let n = swings.len().min(MAX_ROW_SWINGS);
    let beside = |i: usize, j: usize| -> bool {
        let (Some(s), Some(o)) = (swings.get(i), swings.get(j)) else { return false };
        let (len, lo) = (s.a.dist(s.b), o.a.dist(o.b));
        if i == j || len <= 1e-9 || lo <= 1e-9 {
            return false;
        }
        let u = (s.b - s.a) * (1.0 / len);
        // The other's line runs the same way (or square to it), the hinges lined up along this
        // line or across it, within reach.
        let c = ((o.b - o.a) * (1.0 / lo)).cross(u).abs();
        let square = c <= 0.1 || c >= 0.995;
        let d = o.hinge - s.hinge;
        let lined = u.dot(d).abs().min(u.perp().dot(d).abs()) <= s.thickness.max(o.thickness);
        let pair = s.ends.iter().any(|e| o.ends.iter().any(|f| e.dist(*f) <= meet));
        square && lined && !pair && d.len() <= reach
    };
    // The rows: swings joined by standing beside one another.
    let mut row_of: Vec<Option<usize>> = vec![None; n];
    let mut sizes: Vec<usize> = Vec::new();
    for start in 0..n {
        if row_of.get(start).copied().flatten().is_some() {
            continue;
        }
        let id = sizes.len();
        let mut stack = vec![start];
        let mut size = 0usize;
        if let Some(r) = row_of.get_mut(start) {
            *r = Some(id);
        }
        while let Some(i) = stack.pop() {
            size += 1;
            for j in 0..n {
                if row_of.get(j).copied().flatten().is_none() && (beside(i, j) || beside(j, i)) {
                    if let Some(r) = row_of.get_mut(j) {
                        *r = Some(id);
                    }
                    stack.push(j);
                }
            }
        }
        sizes.push(size);
    }
    (0..swings.len()).map(|i| row_of.get(i).copied().flatten().and_then(|id| sizes.get(id)).is_some_and(|s| *s >= min.max(2))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> SwingRule {
        SwingRule::load().expect("the rule is in the trade practice data")
    }

    fn door_row(mark: &str, width_in: f64) -> ScheduleRow {
        ScheduleRow {
            kind: FamilyKind::Door,
            mark: mark.into(),
            width_in: Some(width_in),
            height_in: Some(84.0),
            sill_ft: None,
            head_ft: None,
            kind_type: None,
            frame: None,
            fire_rating: None,
            hardware: None,
            qty: None,
        }
    }

    #[test]
    fn a_door_is_a_door_width_unless_the_schedule_lists_a_narrower_one() {
        let r = rule();
        let none = r.narrowest_in(&[]);
        assert!((22.0..24.0).contains(&none), "{none}");
        // A schedule of 3'-0" doors keeps the rule's narrowest door.
        assert!((r.narrowest_in(&[door_row("1", 36.0)]) - none).abs() < 1e-9);
        // An 18" access door the schedule lists is a door.
        assert!(r.narrowest_in(&[door_row("1", 36.0), door_row("2", 18.0)]) < 18.0);
        // A window row is no door.
        let mut w = door_row("W1", 12.0);
        w.kind = FamilyKind::Window;
        assert!((r.narrowest_in(&[w]) - none).abs() < 1e-9);
        // Q6903: whether a set has a door schedule.
        assert!(lists_doors(&[door_row("1", 36.0)]) && !lists_doors(&[]));
    }

    #[test]
    fn swings_side_by_side_on_one_thin_line_are_a_row_of_stalls_and_a_lone_one_is_not() {
        let line = |x0: f64, x1: f64, y: f64| (Vec2::new(x0, y), Vec2::new(x1, y));
        let sw = |x: f64, (a, b): (Vec2, Vec2)| ThinSwing {
            hinge: Vec2::new(x, b.y),
            ends: [Vec2::new(x + 30.0, b.y), Vec2::new(x, b.y + 30.0)],
            a,
            b,
            thickness: 1.0,
        };
        // Four stalls along one partition line (pieces between them), a lone thin wall's door
        // across the room, and one on a line at right angles.
        let swings = vec![
            sw(10.0, line(8.0, 12.0, 0.0)),
            sw(48.0, line(46.0, 50.0, 0.0)),
            sw(86.0, line(84.0, 88.0, 0.0)),
            sw(124.0, line(122.0, 126.0, 0.0)),
            sw(10.0, line(0.0, 40.0, 300.0)),
            ThinSwing {
                hinge: Vec2::new(200.0, 210.0),
                ends: [Vec2::new(200.0, 240.0), Vec2::new(230.0, 210.0)],
                a: Vec2::new(200.0, 200.0),
                b: Vec2::new(200.0, 240.0),
                thickness: 1.0,
            },
        ];
        assert_eq!(in_rows(&swings, 96.0, 1.0, 3), vec![true, true, true, true, false, false]);
        // Stalls hung from their dividers (lines square to the row) are a row too.
        let divider = |x: f64| ThinSwing {
            hinge: Vec2::new(x, 0.0),
            ends: [Vec2::new(x + 30.0, 0.0), Vec2::new(x, -30.0)],
            a: Vec2::new(x, 0.0),
            b: Vec2::new(x, 60.0),
            thickness: 1.0,
        };
        assert_eq!(in_rows(&[divider(0.0), divider(37.0), divider(74.0)], 96.0, 1.0, 3), vec![true, true, true]);
        // Two doors side by side on a thin line are two rooms' doors, no row.
        assert_eq!(in_rows(&[divider(0.0), divider(50.0)], 96.0, 1.0, 3), vec![false, false]);
        // The two leaves of a pair on a thin storefront line, their arcs meeting: one door.
        let leaf = |x: f64, to: f64| ThinSwing {
            hinge: Vec2::new(x, 0.0),
            ends: [Vec2::new(to, 0.0), Vec2::new(x, 36.0)],
            a: Vec2::new(-100.0, 0.0),
            b: Vec2::new(200.0, 0.0),
            thickness: 2.0,
        };
        assert_eq!(in_rows(&[leaf(0.0, 36.0), leaf(72.0, 36.0), leaf(110.0, 146.0)], 96.0, 1.0, 3), vec![false, false, false]);
    }

    #[test]
    fn no_rule_data_leaves_every_swing() {
        assert!(SwingRule::from_value(&Value::Null).is_none());
    }
}
