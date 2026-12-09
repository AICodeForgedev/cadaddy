//! One plumbing fixture its plans tag more than once (Q6927).
//!
//! The plumbing plans of a floor each tag its fixtures: the sanitary plan and the water plan both
//! put `HS-1` by the hand sink, an enlarged plan of the restrooms and the floor's plan both tag the
//! water closet. Laid onto the floor, the copies of one fixture land a little apart: each sheet's
//! registration is right to a foot or so, and each plan sets its tag balloon a fixture's width off
//! the fixture on its own side. They are one fixture, built once.
//!
//! The rule, for the copies of one tag on one level:
//! - Two tags one plan view draws are two fixtures (the plan itself draws two), however near
//!   (a sanitary plan's two floor sinks a foot and a half apart), unless they are one spot (one
//!   tag read twice, its block's attribute and its loose lettering).
//! - Copies from two plans are one fixture when they are near ([`Reach::near`]), or from two
//!   sheets a little apart ([`Reach::across`]), or from two sheets in one room; or from two sheets
//!   within the wider reach of two plans' balloons ([`Reach::wide`]) when no other copy of the tag
//!   is in that reach of either (nothing else they could be).
//! - Nearest pairs first, one copy per plan in each fixture: two plans that each draw two give
//!   two fixtures, and no fixture is lost below the count one plan draws.
//! - The copy kept is the one its trade's own floor plan tags (a plumbing sheet's plan, not an
//!   enlarged plan or another trade's sheet tagging it again: Q6984), at that plan's place; else
//!   the first. Where the copies are in two rooms, the one in a room with no other fixture of its
//!   tag (the neighbour's water closet across the wall they share is not this room's second).

use std::collections::{BTreeMap, BTreeSet};

/// One copy of a fixture to weigh: its tag, its level's number, where it is (drawing units), its
/// sheet, the plan view of its sheet it was read in (empty: not known), its room (empty: none) and
/// whether its trade's own floor plan tags it (`own`: a plumbing sheet's plan view, not an
/// enlarged plan's, Q6984).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FixtureCopy {
    pub tag: String,
    pub level: String,
    pub at: [f64; 2],
    pub sheet: String,
    pub view: String,
    pub room: String,
    pub own: bool,
}

/// How far apart (drawing units) copies of one fixture may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reach {
    /// One spot: one tag read twice off one view.
    pub same_spot: f64,
    /// Two views' copies (an enlarged plan's and the floor plan's, on one sheet or two).
    pub near: f64,
    /// Two sheets' copies (the sanitary and the water plans').
    pub across: f64,
    /// Two sheets' copies with no other copy of their tag this near either.
    pub wide: f64,
}

/// One tag read twice at one spot (feet): its block's attribute and its loose lettering.
pub(crate) const SAME_SPOT_FT: f64 = 0.5;
/// Two plans' tags of one fixture with nothing else of their tag near (feet): each plan sets its
/// balloon a fixture's width or so off the fixture (up to about 3 ft), each on its own side.
pub(crate) const WIDE_CROSS_SHEET_FIXTURE_FT: f64 = 6.0;
/// Copies of one tag on one level weighed at most (the rest are kept as they are).
const MAX_COPIES_OF_A_TAG: usize = 4000;

/// The copies that are another's copy of one fixture: each one left out, by the one kept.
/// `copies` is the devices in order, `None` for a device that is no fixture to weigh.
pub(crate) fn one_per_fixture(copies: &[Option<FixtureCopy>], reach: Reach) -> BTreeMap<usize, usize> {
    let mut groups: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, c) in copies.iter().enumerate() {
        if let Some(c) = c {
            let g = groups.entry((c.tag.as_str(), c.level.as_str())).or_default();
            if g.len() < MAX_COPIES_OF_A_TAG {
                g.push(i);
            }
        }
    }
    let mut gone = BTreeMap::new();
    for members in groups.values() {
        let at = |i: usize| copies.get(i).and_then(Option::as_ref);
        let pairs = pairs_of(members, &at, reach);
        gone.extend(clusters(members, &pairs, &at));
    }
    gone
}

/// Whether two copies are tags one plan view draws.
fn one_view(a: &FixtureCopy, b: &FixtureCopy) -> bool {
    !a.view.is_empty() && a.view == b.view
}

fn gap(a: &FixtureCopy, b: &FixtureCopy) -> f64 {
    (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1])
}

/// The pairs of copies that can be one fixture, with their distance, nearest first.
fn pairs_of<'a>(members: &[usize], at: &impl Fn(usize) -> Option<&'a FixtureCopy>, reach: Reach) -> Vec<(f64, usize, usize)> {
    // No other copy of the tag within the wide reach of `a` but `b` (a second read of either's own
    // tag at one spot is that copy).
    let alone = |a: usize, b: usize, ca: &FixtureCopy, cb: &FixtureCopy| {
        !members.iter().any(|&o| {
            o != a
                && o != b
                && at(o).is_some_and(|co| {
                    let twin = (one_view(co, ca) && gap(co, ca) <= reach.same_spot) || (one_view(co, cb) && gap(co, cb) <= reach.same_spot);
                    !twin && (gap(co, ca) <= reach.wide || gap(co, cb) <= reach.wide)
                })
        })
    };
    let mut pairs = Vec::new();
    for (n, &a) in members.iter().enumerate() {
        let Some(ca) = at(a) else { continue };
        for &b in members.iter().skip(n + 1) {
            let Some(cb) = at(b) else { continue };
            let d = gap(ca, cb);
            if !d.is_finite() {
                continue;
            }
            let ok = if one_view(ca, cb) {
                d <= reach.same_spot
            } else {
                let sheets = ca.sheet != cb.sheet;
                d <= reach.near
                    || (sheets && d <= reach.across)
                    || (sheets && !ca.room.is_empty() && ca.room == cb.room)
                    || (sheets && d <= reach.wide && alone(a, b, ca, cb))
            };
            if ok {
                pairs.push((d, a, b));
            }
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    pairs
}

/// The fixtures the pairs make (nearest first, never two copies of one plan view in one but a
/// tag read twice at one spot), each member left out by its fixture's kept copy.
fn clusters<'a>(members: &[usize], pairs: &[(f64, usize, usize)], at: &impl Fn(usize) -> Option<&'a FixtureCopy>) -> BTreeMap<usize, usize> {
    // Each member's fixture (its first member) and each fixture's members.
    let mut of: BTreeMap<usize, usize> = members.iter().map(|&i| (i, i)).collect();
    let mut held: BTreeMap<usize, Vec<usize>> = members.iter().map(|&i| (i, vec![i])).collect();
    let views =
        |list: &[usize]| -> BTreeSet<&str> { list.iter().filter_map(|&i| at(i)).map(|c| c.view.as_str()).filter(|v| !v.is_empty()).collect() };
    for &(_, a, b) in pairs {
        let (Some(&fa), Some(&fb)) = (of.get(&a), of.get(&b)) else { continue };
        if fa == fb {
            continue;
        }
        let (ma, mb) = (held.get(&fa).cloned().unwrap_or_default(), held.get(&fb).cloned().unwrap_or_default());
        let twin = at(a).zip(at(b)).is_some_and(|(ca, cb)| one_view(ca, cb));
        if !twin && !views(&ma).is_disjoint(&views(&mb)) {
            continue;
        }
        let (keep, lose) = if fa < fb { (fa, fb) } else { (fb, fa) };
        let moved = held.remove(&lose).unwrap_or_default();
        for &m in &moved {
            of.insert(m, keep);
        }
        held.entry(keep).or_default().extend(moved);
    }
    // The kept copy: its trade's own floor plan's (Q6984), else the first; unless it shares its
    // room with another fixture of its tag and another member as much its plan's is in a room
    // with none.
    let room = |i: usize| at(i).map_or("", |c| c.room.as_str());
    let own = |i: usize| at(i).is_some_and(|c| c.own);
    let mut kept: BTreeMap<usize, usize> = held.iter().map(|(&f, list)| (f, list.iter().copied().find(|&m| own(m)).unwrap_or(f))).collect();
    let mut in_room: BTreeMap<&str, usize> = BTreeMap::new();
    for &k in kept.values() {
        *in_room.entry(room(k)).or_default() += 1;
    }
    for (f, list) in &held {
        let Some(&k) = kept.get(f) else { continue };
        let theirs = room(k);
        if in_room.get(theirs).copied().unwrap_or(0) < 2 {
            continue;
        }
        if let Some(&m) =
            list.iter().find(|&&m| own(m) == own(k) && !room(m).is_empty() && room(m) != theirs && in_room.get(room(m)).copied().unwrap_or(0) == 0)
        {
            if let Some(n) = in_room.get_mut(theirs) {
                *n = n.saturating_sub(1);
            }
            *in_room.entry(room(m)).or_default() += 1;
            kept.insert(*f, m);
        }
    }
    let mut gone = BTreeMap::new();
    for (f, list) in &held {
        let Some(&k) = kept.get(f) else { continue };
        for &m in list.iter().filter(|&&m| m != k) {
            gone.insert(m, k);
        }
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    const FT: f64 = 12.0;

    fn reach() -> Reach {
        Reach { same_spot: SAME_SPOT_FT * FT, near: 2.0 * FT, across: 2.75 * FT, wide: WIDE_CROSS_SHEET_FIXTURE_FT * FT }
    }

    fn copy(tag: &str, x_ft: f64, y_ft: f64, sheet: &str, room: &str) -> Option<FixtureCopy> {
        Some(FixtureCopy {
            tag: tag.into(),
            level: "1".into(),
            at: [x_ft * FT, y_ft * FT],
            sheet: sheet.into(),
            view: format!("{sheet} FLOOR PLAN"),
            room: room.into(),
            own: false,
        })
    }

    fn built(copies: &[Option<FixtureCopy>]) -> BTreeMap<String, usize> {
        let gone = one_per_fixture(copies, reach());
        let mut n = BTreeMap::new();
        for (i, c) in copies.iter().enumerate() {
            if let Some(c) = c.as_ref().filter(|_| !gone.contains_key(&i)) {
                *n.entry(c.tag.clone()).or_default() += 1;
            }
        }
        n
    }

    /// Q6927: a sanitary plan and a water plan of one floor tag its fixtures. Their tags of one
    /// hand sink, one mop sink and one floor drain land 3.2 to 3.5 ft apart (past the 2.75 ft
    /// two sheets' tags of one fixture usually are), with no other copy of the tag in reach: one
    /// fixture each. The second hand sink and floor drain, 0.5 ft apart, were one already.
    #[test]
    fn two_plans_tags_a_few_feet_apart_with_nothing_else_near_are_one_fixture() {
        let copies = vec![
            copy("HS-1", 10.0, 20.8, "P-1", ""),
            copy("HS-1", 10.8, 17.7, "P-2", ""),
            copy("HS-1", 19.3, 32.7, "P-1", ""),
            copy("HS-1", 18.8, 32.6, "P-2", ""),
            copy("MS-1", 17.2, 21.2, "P-1", ""),
            copy("MS-1", 13.7, 21.8, "P-2", ""),
            copy("FD-1", 18.5, 30.9, "P-1", ""),
            copy("FD-1", 15.0, 30.8, "P-2", ""),
            copy("FD-1", 42.1, 21.5, "P-1", ""),
            copy("FD-1", 41.5, 21.5, "P-2", ""),
            None,
        ];
        let n = built(&copies);
        assert_eq!(n.get("HS-1"), Some(&2));
        assert_eq!(n.get("MS-1"), Some(&1));
        assert_eq!(n.get("FD-1"), Some(&2));
    }

    /// Q6927: one plan draws two floor sinks 1.6 ft apart, and the other plan the same two: two
    /// fixtures (a plan's own two tags are never one), each plan's copy paired with the other's
    /// nearest. Three floor sinks the plans each draw well apart stay three.
    #[test]
    fn two_tags_one_plan_draws_are_two_fixtures_however_near() {
        let copies = vec![
            copy("FS-1", 2.0, 27.5, "P-1", ""),
            copy("FS-1", 2.0, 34.5, "P-1", ""),
            copy("FS-1", 8.1, 20.5, "P-1", ""),
            copy("FS-1", 21.6, 32.3, "P-1", ""),
            copy("FS-1", 23.2, 32.3, "P-1", ""),
            copy("FS-1", 1.8, 26.8, "P-2", ""),
            copy("FS-1", 1.8, 33.5, "P-2", ""),
            copy("FS-1", 8.9, 20.9, "P-2", ""),
            copy("FS-1", 20.9, 32.2, "P-2", ""),
            copy("FS-1", 24.3, 32.2, "P-2", ""),
        ];
        assert_eq!(built(&copies).get("FS-1"), Some(&5));
        // One plan alone: its two tags 1.6 ft apart are its two fixtures.
        assert_eq!(built(&copies[3..5]).get("FS-1"), Some(&2));
        // One tag read twice at one spot (its attribute and its lettering) is one.
        let twice = vec![copy("FS-1", 2.0, 27.5, "P-1", ""), copy("FS-1", 2.1, 27.5, "P-1", "")];
        assert_eq!(built(&twice).get("FS-1"), Some(&1));
    }

    /// The wider reach is only for a pair with nothing else of their tag near: two plans' tags 4 ft
    /// apart beside a third copy are left as the plans draw them (no guess which is which), and a
    /// plan's tag 4 ft from the other plan's two of a back-to-back pair is no third.
    #[test]
    fn the_wide_reach_takes_no_pair_another_copy_of_the_tag_is_near() {
        let crowded = vec![copy("WC-1", 10.0, 10.0, "P-1", ""), copy("WC-1", 14.0, 10.0, "P-2", ""), copy("WC-1", 17.0, 10.0, "P-1", "")];
        assert_eq!(built(&crowded).get("WC-1"), Some(&3));
        // Two back-to-back water closets each plan draws: two.
        let pair = vec![
            copy("WC-1", 10.0, 10.0, "P-1", ""),
            copy("WC-1", 12.5, 10.0, "P-1", ""),
            copy("WC-1", 10.4, 10.2, "P-2", ""),
            copy("WC-1", 12.9, 10.2, "P-2", ""),
        ];
        assert_eq!(built(&pair).get("WC-1"), Some(&2));
        // Copies on one sheet with no view known keep the near rule (two views' copies of one
        // fixture: the enlarged plan's and the floor's).
        let mut unknown = vec![copy("LAV-1", 5.0, 5.0, "P-1", ""), copy("LAV-1", 6.5, 5.0, "P-1", "")];
        for c in unknown.iter_mut().flatten() {
            c.view.clear();
        }
        assert_eq!(built(&unknown).get("LAV-1"), Some(&1));
    }

    /// Q6984: two plans tag one fixture, the plumbing floor plan's tag and another copy of it (an
    /// enlarged plan's, another trade's sheet's) read first: one fixture, at the plumbing floor
    /// plan's place. With neither its trade's own plan's, the first is kept as before.
    #[test]
    fn the_copy_kept_is_its_trades_own_floor_plans() {
        let mut copies = vec![copy("LAV-1", 10.0, 10.0, "A-5", ""), copy("LAV-1", 11.5, 10.0, "P-1", "")];
        if let Some(c) = copies[1].as_mut() {
            c.own = true;
        }
        let gone = one_per_fixture(&copies, reach());
        assert_eq!(gone.into_iter().collect::<Vec<_>>(), [(0, 1)]);
        let plain = vec![copy("LAV-1", 10.0, 10.0, "A-5", ""), copy("LAV-1", 11.5, 10.0, "P-1", "")];
        assert_eq!(one_per_fixture(&plain, reach()).into_iter().collect::<Vec<_>>(), [(1, 0)]);
    }

    /// The room rule holds as before: two sheets' copies in one room are one fixture however far,
    /// and of two copies in two rooms the one in a room with none of its tag is kept.
    #[test]
    fn copies_in_one_room_are_one_and_the_room_without_one_keeps_its_copy() {
        let far = vec![copy("WC-1", 10.0, 10.0, "P-1", "101"), copy("WC-1", 30.0, 10.0, "P-2", "101")];
        assert_eq!(built(&far).get("WC-1"), Some(&1));
        // Unit 101's water closet (P-1) and unit 102's, tagged by P-2 across the shared wall
        // 1 ft away, put in 101 by its tag; P-2's copy of 102's own sits in 102.
        let copies = vec![copy("WC-1", 10.0, 10.0, "P-1", "101"), copy("WC-1", 13.0, 10.0, "P-1", "101"), copy("WC-1", 12.0, 10.0, "P-2", "102")];
        let gone = one_per_fixture(&copies, reach());
        assert_eq!(gone.len(), 1);
        // The 102 copy is kept for the fixture it shares with P-1's second tag.
        assert_eq!(gone.get(&1), Some(&2));
    }
}
