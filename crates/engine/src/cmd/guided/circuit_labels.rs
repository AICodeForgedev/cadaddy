//! The circuit labels of a plan and the devices they name (Q6884).
//!
//! A plan prints each device's circuit as a label by it: one piece of lettering (`A-22`,
//! `P1-22`, `A/22`), or the panel's name over the circuit's number (`A` over `22`; a multi-pole
//! circuit's numbers as a list, `A` over `1,3`). The label sits by its device, or clear of it on a
//! leader drawn from the label to the device. The rule is the drafting convention, not a set's:
//!
//! 1. a label belongs to the device a leader drawn from it ends on (an arrowhead or the line's end
//!    within the device's reach; a plain level or plumb line is a leader only when it ends on the
//!    device's own symbol, as many sets draw them); a leader always outranks distance;
//! 2. without a leader, to the nearest device within the label's reach;
//! 3. a stacked pair names a circuit only when its panel is one of the set's panel schedules and
//!    each number a row of that panel (a letter over a number is also a room's tag, a keynote's
//!    callout, a grid's bubble). A set whose schedules were not read leaves the pair as printed.
//!
//! No sheet, panel or job value is in it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;

/// Texts of a sheet looked through for circuit labels, at most.
pub(crate) const MAX_LABEL_TEXTS: usize = 50_000;
/// Panel schedules, and rows of one, looked at, at most.
const MAX_PANELS: usize = 500;
const MAX_ROWS: usize = 500;
/// Numbers of one multi-pole circuit printed under its panel's name, at most (`1,3,5`).
const MAX_POLES: usize = 3;
/// The number of a stacked label is under its panel's name by more than this many lettering
/// heights and at most this many, about centred on it (within this many heights across).
const STACK_BELOW_MIN_H: f64 = 0.5;
const STACK_BELOW_MAX_H: f64 = 2.0;
const STACK_ACROSS_H: f64 = 1.0;
/// A label's letters are about this share of its height wide, to its middle.
const HALF_CHAR_W_H: f64 = 0.3;
/// A plain line's tip (level or plumb, no arrowhead) within this many label heights of a
/// device's middle, or within its symbol's reach, ends on it.
const PLAIN_TIP_H: f64 = 1.5;
/// A label names a device within this many of its lettering heights without a leader (Q6884: set
/// a foot or three off its device on paper at the usual scales, clear of the wall and the symbol).
pub(crate) const LABEL_REACH_H: f64 = 12.0;
/// Devices of one sheet looked at for labels, and label-device pairs weighed, at most.
const MAX_SPOTS: usize = 200_000;
const MAX_PAIRS: usize = 2_000_000;
/// Two lines of lettering of one label are printed at one angle (radians).
const SAME_ANGLE: f64 = 1e-3;

/// A circuit label printed on a plan.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Label {
    /// Its lettering: the label's text, or the panel's name and the number under it (indices into
    /// the sheet's texts).
    pub texts: Vec<usize>,
    /// The circuit it names, as `panel-number` (`A-22`, `A-1,3`).
    pub circuit: String,
    /// Its middle (the panel's name's middle when stacked), and its lettering's height.
    pub at: Vec2,
    pub h: f64,
    /// Printed as the panel's name over the number.
    pub stacked: bool,
}

/// The set's panel schedules as a stacked label is checked by: each panel and the circuit numbers
/// its rows take (a multi-pole row each of its poles' numbers).
#[derive(Clone, Debug, Default)]
pub(crate) struct PanelRows {
    panels: BTreeMap<String, BTreeSet<u32>>,
}

impl PanelRows {
    pub(crate) fn of(schedules: &[cadaddy_walk3d::PanelSchedule]) -> PanelRows {
        let mut panels: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        for p in schedules.iter().take(MAX_PANELS) {
            let name = p.panel.trim().to_ascii_uppercase();
            if name.is_empty() {
                continue;
            }
            let rows = panels.entry(name).or_default();
            for c in p.circuits.iter().take(MAX_ROWS) {
                let numbers = numbers_in(&c.number);
                let poles = c.poles.clamp(1, MAX_POLES as u32);
                for n in &numbers {
                    rows.insert(*n);
                }
                // A multi-pole row printed by its first pole's number takes the next ones on its side.
                if let (Some(first), 1) = (numbers.first(), numbers.len()) {
                    for k in 1..poles {
                        rows.insert(first.saturating_add(2 * k));
                    }
                }
            }
        }
        PanelRows { panels }
    }

    /// No schedule read: nothing to check a label by.
    pub(crate) fn is_empty(&self) -> bool {
        self.panels.is_empty()
    }

    /// Whether `panel` with `numbers` names a circuit of the schedules: the panel is a
    /// schedule's and each number a row of it (a schedule read with no rows takes any number).
    /// With no schedule read, any pair does.
    pub(crate) fn names(&self, panel: &str, numbers: &[u32]) -> bool {
        if self.panels.is_empty() {
            return true;
        }
        match self.panels.get(&panel.trim().to_ascii_uppercase()) {
            Some(rows) => rows.is_empty() || numbers.iter().all(|n| rows.contains(n)),
            None => false,
        }
    }
}

/// The numbers in a schedule's circuit cell or a label's number line (`1`, `1,3`, `2-4-6`).
fn numbers_in(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty() && s.len() <= 3).filter_map(|s| s.parse().ok()).take(MAX_POLES).collect()
}

/// A panel's name as a stacked label prints it: one to four capitals and digits, a capital first,
/// not a sheet's number.
fn panel_name(v: &str, sheet_numbers: &BTreeSet<String>) -> bool {
    let v = v.trim();
    (1..=4).contains(&v.len())
        && v.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && v.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && !sheet_numbers.contains(v)
}

/// A circuit's number line under its panel's name: a number, or a multi-pole circuit's list
/// (`1,3`); each one to three digits, none starting with 0. Its numbers.
fn number_line(v: &str) -> Option<Vec<u32>> {
    let parts: Vec<&str> = v.trim().split(',').map(str::trim).collect();
    if parts.is_empty() || parts.len() > MAX_POLES {
        return None;
    }
    let ok = parts.iter().all(|p| (1..=3).contains(&p.len()) && !p.starts_with('0') && p.chars().all(|c| c.is_ascii_digit()));
    ok.then(|| parts.iter().filter_map(|p| p.parse().ok()).collect())
}

/// Its lettering's middle, along its angle.
fn middle(t: &TextItem) -> Vec2 {
    let r = if t.rotation.is_finite() { t.rotation } else { 0.0 };
    let n = t.value.trim().chars().count().min(64) as f64;
    t.at + Vec2::from_angle(r) * (HALF_CHAR_W_H * t.height * n) + Vec2::from_angle(r + std::f64::consts::FRAC_PI_2) * (0.5 * t.height)
}

fn usable(t: &TextItem) -> bool {
    t.height.is_finite() && t.height > 0.0 && t.at.is_finite() && t.rotation.is_finite()
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(std::f64::consts::TAU);
    d <= SAME_ANGLE || std::f64::consts::TAU - d <= SAME_ANGLE
}

/// A sheet's circuit labels: each text that is one (`circuit` says which: [`super::circuit_text`]),
/// and each panel's name printed over a number in the label's own direction (a sheet turned on
/// its page prints it turned too) that `rows` takes. Each line of lettering is in one label at
/// most: a number under two names goes with the nearer.
pub(crate) fn sheet_labels(texts: &[TextItem], circuit: impl Fn(&str) -> bool, sheet_numbers: &BTreeSet<String>, rows: &PanelRows) -> Vec<Label> {
    let mut out: Vec<Label> = Vec::new();
    let mut numbers: Vec<(usize, Vec2, Vec<u32>)> = Vec::new();
    let mut names: Vec<usize> = Vec::new();
    let mut hs: Vec<f64> = Vec::new();
    for (i, t) in texts.iter().enumerate().take(MAX_LABEL_TEXTS) {
        if !usable(t) {
            continue;
        }
        let v = t.value.trim();
        if circuit(v) && !sheet_numbers.contains(&v.to_ascii_uppercase()) {
            out.push(Label { texts: vec![i], circuit: v.to_string(), at: middle(t), h: t.height, stacked: false });
        } else if let Some(n) = number_line(v) {
            numbers.push((i, middle(t), n));
            hs.push(t.height);
        } else if panel_name(v, sheet_numbers) {
            names.push(i);
        }
    }
    if names.is_empty() || numbers.is_empty() {
        return out;
    }
    // The numbers filed by cells a few lettering heights across.
    hs.sort_by(f64::total_cmp);
    let cell = 4.0 * hs.get(hs.len() / 2).copied().unwrap_or(1.0);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, (_, at, _)) in numbers.iter().enumerate() {
        grid.entry(key(*at)).or_default().push(k);
    }
    // Each name's number under it: (how far under, name, number).
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for &i in &names {
        let Some(p) = texts.get(i) else { continue };
        let h = p.height;
        let a = middle(p);
        let down = Vec2::from_angle(p.rotation + std::f64::consts::FRAC_PI_2);
        let along = Vec2::from_angle(p.rotation);
        let r = STACK_BELOW_MAX_H * h + STACK_ACROSS_H * h;
        let (x0, y0) = key(a - Vec2::new(r, r));
        let (x1, y1) = key(a + Vec2::new(r, r));
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 400 {
            continue;
        }
        let mut best: Option<(f64, usize)> = None;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &k in grid.get(&(x, y)).into_iter().flatten() {
                    let Some((j, b, _)) = numbers.get(k) else { continue };
                    let Some(n) = texts.get(*j) else { continue };
                    if !same_angle(p.rotation, n.rotation) {
                        continue;
                    }
                    let d = a - *b;
                    let below = d.dot(down);
                    if below > STACK_BELOW_MIN_H * h && below <= STACK_BELOW_MAX_H * h && d.dot(along).abs() <= STACK_ACROSS_H * h {
                        let gap = a.dist(*b);
                        if best.is_none_or(|(g, _)| gap < g) {
                            best = Some((gap, k));
                        }
                    }
                }
            }
        }
        if let Some((gap, k)) = best {
            pairs.push((gap, i, k));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used: BTreeSet<usize> = BTreeSet::new();
    for (_, i, k) in pairs {
        let (Some(p), Some((j, _, nums))) = (texts.get(i), numbers.get(k)) else { continue };
        if !used.insert(k) || !rows.names(&p.value, nums) {
            continue;
        }
        let list: Vec<String> = nums.iter().map(u32::to_string).collect();
        out.push(Label { texts: vec![i, *j], circuit: format!("{}-{}", p.value.trim(), list.join(",")), at: middle(p), h: p.height, stacked: true });
    }
    out
}

/// A device a circuit label may name: its middle, its symbol's reach, and the circuit it was read
/// with already (such a device takes only a label of that circuit by distance).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spot {
    pub at: Vec2,
    pub reach: f64,
    pub circuit: Option<String>,
}

/// Devices filed by cells, to find those near a point.
struct Spots<'a> {
    spots: &'a [Spot],
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl<'a> Spots<'a> {
    /// Filed by cells a few of their reaches across (or half a label's reach, `h` the usual label
    /// height), whichever is larger.
    fn new(spots: &'a [Spot], h: f64) -> Spots<'a> {
        let mut reaches: Vec<f64> = spots.iter().map(|s| s.reach).filter(|r| r.is_finite() && *r > 0.0).collect();
        reaches.sort_by(f64::total_cmp);
        let by_reach = 4.0 * reaches.get(reaches.len() / 2).copied().unwrap_or(0.0);
        let by_label = if h.is_finite() && h > 0.0 { 0.5 * LABEL_REACH_H * h } else { 0.0 };
        let cell = by_reach.max(by_label);
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, sp) in spots.iter().enumerate().take(MAX_SPOTS) {
            if sp.at.is_finite() {
                grid.entry(Self::key(sp.at, cell)).or_default().push(k);
            }
        }
        Spots { spots, cell, grid }
    }

    fn key(p: Vec2, cell: f64) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// The devices within `r` of `p` (and their distances).
    fn within(&self, p: Vec2, r: f64) -> Vec<(usize, f64)> {
        if !(p.is_finite() && r.is_finite() && r >= 0.0) {
            return Vec::new();
        }
        let (x0, y0) = Self::key(p - Vec2::new(r, r), self.cell);
        let (x1, y1) = Self::key(p + Vec2::new(r, r), self.cell);
        let mut out: Vec<(usize, f64)> = Vec::new();
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 400 {
            return out;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &k in self.grid.get(&(x, y)).into_iter().flatten() {
                    if let Some(sp) = self.spots.get(k) {
                        let d = sp.at.dist(p);
                        if d <= r {
                            out.push((k, d));
                        }
                    }
                }
            }
        }
        out
    }
}

/// The usual height of the labels' lettering.
fn usual_h(labels: &[Label]) -> f64 {
    let mut hs: Vec<f64> = labels.iter().map(|l| l.h).filter(|h| h.is_finite() && *h > 0.0).collect();
    hs.sort_by(f64::total_cmp);
    hs.get(hs.len() / 2).copied().unwrap_or(1.0)
}

/// The labels whose leaders end on a device (`spots`, the devices read already among them, so a
/// label drawn to one of those is no other's): for each device, the label a leader from it ends on
/// it by (the nearest tip when two do), and every label a leader of it ends on some device by. A
/// leader is a slanted or arrowed one ([`super::labelspot::Leaders::leader_ends`]), its tip by the
/// device; or a plain level or plumb line ending on the device's own symbol
/// ([`super::labelspot::Leaders::plain_ends`]).
pub(crate) fn by_leader(
    labels: &[Label],
    texts: &[TextItem],
    leaders: &super::labelspot::Leaders,
    spots: &[Spot],
) -> (BTreeMap<usize, usize>, BTreeSet<usize>) {
    let mut best: BTreeMap<usize, (f64, usize)> = BTreeMap::new();
    let mut bound: BTreeSet<usize> = BTreeSet::new();
    if spots.is_empty() {
        return (BTreeMap::new(), bound);
    }
    let grid = Spots::new(spots, usual_h(labels));
    let max_reach = spots.iter().map(|s| s.reach).filter(|r| r.is_finite()).fold(0.0, f64::max);
    // The device a tip at `p` ends on (within its reach or `snap`), the nearest.
    let on = |p: Vec2, snap: f64| {
        grid.within(p, snap.max(max_reach))
            .into_iter()
            .filter(|(k, d)| spots.get(*k).is_some_and(|sp| *d <= sp.reach.max(snap)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    for (li, l) in labels.iter().enumerate() {
        let Some(main) = l.texts.first().and_then(|i| texts.get(*i)) else { continue };
        let with: Vec<&TextItem> = l.texts.iter().skip(1).filter_map(|i| texts.get(*i)).collect();
        let snap = super::labelspot::LEADER_SNAP_H * l.h;
        let plain_snap = PLAIN_TIP_H * l.h;
        let tips: Vec<(Vec2, f64)> = leaders
            .leader_ends(main, &with)
            .into_iter()
            .map(|t| (t, snap))
            .chain(leaders.plain_ends(main, &with, &|p| on(p, plain_snap).is_some()).into_iter().map(|t| (t, plain_snap)))
            .collect();
        for (tip, r) in tips {
            if let Some((k, d)) = on(tip, r) {
                bound.insert(li);
                if best.get(&k).is_none_or(|(g, _)| d < *g) {
                    best.insert(k, (d, li));
                }
            }
        }
    }
    (best.into_iter().map(|(k, (_, li))| (k, li)).collect(), bound)
}

/// The labels no leader takes, each to the device nearest it (Q6884): every label and device
/// within the label's reach ([`LABEL_REACH_H`] of its heights, or three of the device's own
/// reaches when larger), nearest first, one label to one device, none to a device a leader names
/// (`taken`) nor a label a leader of it ties elsewhere (`bound`); a device read with a circuit
/// takes only that circuit's label. By device.
pub(crate) fn by_distance(labels: &[Label], spots: &[Spot], taken: &BTreeMap<usize, usize>, bound: &BTreeSet<usize>) -> BTreeMap<usize, usize> {
    let grid = Spots::new(spots, usual_h(labels));
    let max_reach = spots.iter().map(|s| s.reach).filter(|r| r.is_finite()).fold(0.0, f64::max);
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (li, l) in labels.iter().enumerate() {
        if bound.contains(&li) {
            continue;
        }
        let r = LABEL_REACH_H * l.h;
        for (k, d) in grid.within(l.at, r.max(3.0 * max_reach)) {
            let Some(sp) = spots.get(k) else { continue };
            if taken.contains_key(&k) || d > r.max(3.0 * sp.reach) || sp.circuit.as_ref().is_some_and(|c| !c.eq_ignore_ascii_case(&l.circuit)) {
                continue;
            }
            if pairs.len() < MAX_PAIRS {
                pairs.push((d, li, k));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let (mut used_l, mut out): (BTreeSet<usize>, BTreeMap<usize, usize>) = (BTreeSet::new(), BTreeMap::new());
    for (_, li, k) in pairs {
        if used_l.contains(&li) || out.contains_key(&k) {
            continue;
        }
        used_l.insert(li);
        out.insert(k, li);
    }
    out
}

/// A sheet's leaders as a label's are followed (lines, short open polylines, arrowheads; a symbol
/// block drawn from its insert opened, [`super::labelspot::leader_pieces`]), `h` its usual
/// lettering height.
pub(crate) fn sheet_leaders(sub: &cadaddy_doc::Drawing, texts: &[TextItem], h: f64) -> super::labelspot::Leaders {
    let drawn = super::labelspot::drawn_copies(sub);
    let mut kinds: Vec<cadaddy_doc::EntityKind> = Vec::new();
    for e in sub.model.iter() {
        if kinds.len() >= super::labelspot::MAX_LEADER_SEGS {
            break;
        }
        super::labelspot::leader_pieces(sub, e, &drawn, &mut kinds);
    }
    let h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
    let page: Vec<&TextItem> = texts.iter().take(MAX_LABEL_TEXTS).collect();
    super::labelspot::Leaders::of(kinds.iter(), 4.0 * h).with_lettering(&page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &str, x: f64, y: f64, rotation: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 1.0, rotation }
    }

    fn schedule(panel: &str, rows: &[(&str, u32)]) -> cadaddy_walk3d::PanelSchedule {
        cadaddy_walk3d::PanelSchedule {
            panel: panel.into(),
            circuits: rows.iter().map(|(n, p)| cadaddy_walk3d::PanelCircuit { number: (*n).into(), poles: *p, ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    fn hyphenated(v: &str) -> bool {
        v.split_once('-').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()))
    }

    #[test]
    fn a_panels_name_over_a_number_is_a_label_in_the_sheets_own_direction() {
        let none = BTreeSet::new();
        let rows = PanelRows::default();
        // Level: `Q` over `7`; a sheet turned a quarter on its page prints the pair turned too.
        let q = std::f64::consts::FRAC_PI_2;
        let texts = vec![
            text("Q", 0.0, 0.0, 0.0),
            text("7", 0.0, -1.4, 0.0),
            text("Q", 50.0, 0.0, q),
            text("7", 51.4, 0.0, q),
            text("Q", 100.0, 0.0, 0.0),
            text("1,3", -0.6 + 100.0, -1.4, 0.0),
            text("XY-12", 150.0, 0.0, 0.0),
        ];
        let got = sheet_labels(&texts, hyphenated, &none, &rows);
        let mut c: Vec<(String, bool)> = got.iter().map(|l| (l.circuit.clone(), l.stacked)).collect();
        c.sort();
        assert_eq!(c, [("Q-1,3".to_string(), true), ("Q-7".to_string(), true), ("Q-7".to_string(), true), ("XY-12".to_string(), false)], "{got:#?}");
        // Side by side on a level sheet is no pair; a number over a name neither.
        let side = vec![text("Q", 0.0, 0.0, 0.0), text("7", 1.4, 0.0, 0.0), text("R", 10.0, -1.4, 0.0), text("8", 10.0, 0.0, 0.0)];
        assert!(sheet_labels(&side, hyphenated, &none, &rows).is_empty());
    }

    #[test]
    fn a_stacked_pair_names_a_circuit_only_of_the_schedules() {
        let none = BTreeSet::new();
        let rows = PanelRows::of(&[schedule("Q", &[("1", 2), ("7", 1)]), schedule("R", &[])]);
        let texts = vec![
            text("Q", 0.0, 0.0, 0.0),
            text("7", 0.0, -1.4, 0.0),
            // Pole 3 of the two-pole row 1.
            text("Q", 20.0, 0.0, 0.0),
            text("1,3", 19.4, -1.4, 0.0),
            // No row 9 on Q; no panel W (a room's tag over its number).
            text("Q", 40.0, 0.0, 0.0),
            text("9", 40.0, -1.4, 0.0),
            text("W", 60.0, 0.0, 0.0),
            text("7", 60.0, -1.4, 0.0),
            // R's schedule read with no rows: any number.
            text("R", 80.0, 0.0, 0.0),
            text("31", 79.7, -1.4, 0.0),
        ];
        let mut c: Vec<String> = sheet_labels(&texts, hyphenated, &none, &rows).into_iter().map(|l| l.circuit).collect();
        c.sort();
        assert_eq!(c, ["Q-1,3", "Q-7", "R-31"]);
        assert!(PanelRows::default().names("W", &[7]) && !rows.is_empty());
    }

    #[test]
    fn a_leader_from_a_label_outranks_a_nearer_device() {
        // Two devices 6 apart; the label printed by the left one, its leader drawn to the right one.
        let texts = vec![text("Q", 0.0, 2.0, 0.0), text("7", 0.0, 0.6, 0.0)];
        let labels = sheet_labels(&texts, hyphenated, &BTreeSet::new(), &PanelRows::default());
        assert_eq!(labels.len(), 1);
        let leaders = super::super::labelspot::Leaders::new(
            vec![(Vec2::new(1.2, 1.4), Vec2::new(4.0, -1.0)), (Vec2::new(4.0, -1.0), Vec2::new(6.0, -1.0))],
            4.0,
        );
        let spot = |x: f64, y: f64| Spot { at: Vec2::new(x, y), reach: 0.5, circuit: None };
        let spots = [spot(0.3, -0.5), spot(6.3, -1.1)];
        let (to, bound) = by_leader(&labels, &texts, &leaders, &spots);
        assert_eq!(to.get(&1), Some(&0), "{to:?}");
        assert!(!to.contains_key(&0) && bound.contains(&0));
        // By distance alone the left one is nearer; tied by its leader, it is no other's.
        assert_eq!(by_distance(&labels, &spots, &BTreeMap::new(), &BTreeSet::new()).get(&0), Some(&0));
        assert!(by_distance(&labels, &spots, &to, &bound).is_empty());
        // A plain level line from the lettering to the right one's symbol is its leader too; one
        // ending short of any symbol is a cabinet's edge.
        let plain = super::super::labelspot::Leaders::new(vec![(Vec2::new(1.4, 1.0), Vec2::new(5.9, 1.0))], 4.0);
        assert_eq!(by_leader(&labels, &texts, &plain, &[spot(0.3, -0.5), spot(6.3, 1.0)]).0.get(&1), Some(&0));
        assert!(by_leader(&labels, &texts, &plain, &[spot(0.3, -0.5), spot(9.0, 1.0)]).0.is_empty());
    }

    #[test]
    fn labels_go_to_their_nearest_devices_one_to_one() {
        // Two labels, three devices: each label its nearest (one to one, nearest pair first: the
        // second label's nearest is taken, it goes to the next); a device read with a circuit
        // takes only its own; past the label's reach, none.
        let label = |c: &str, x: f64| Label { texts: vec![], circuit: c.into(), at: Vec2::new(x, 0.0), h: 1.0, stacked: true };
        let labels = [label("Q-1", 0.0), label("Q-2", 3.0)];
        let spot = |x: f64, c: Option<&str>| Spot { at: Vec2::new(x, -4.0), reach: 0.5, circuit: c.map(str::to_string) };
        let got = by_distance(&labels, &[spot(1.0, None), spot(7.0, None), spot(30.0, None)], &BTreeMap::new(), &BTreeSet::new());
        assert_eq!(got, BTreeMap::from([(0, 0), (1, 1)]));
        let read = by_distance(&labels, &[spot(1.0, Some("Q-2")), spot(7.0, None)], &BTreeMap::new(), &BTreeSet::new());
        assert_eq!(read, BTreeMap::from([(0, 1), (1, 0)]), "the read device takes its own circuit's label");
    }
}
