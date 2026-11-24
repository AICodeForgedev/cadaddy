//! Wall- and duct-mounted air terminals (Q6849; trade practice `M-TERMINAL-SIDEWALL` in
//! `tradepractice.json`).
//!
//! An air terminal's geometry follows its mounting. A ceiling diffuser, register or grille (lay-in
//! or surface) is a horizontal face in the ceiling ([`super::ceilingseat`]). One its air device
//! schedule row mounts on a wall or a duct (its `MOUNTING` column: `WALL`, `SIDEWALL`, `DUCT`;
//! else its type or kind naming a sidewall device) is a vertical face: its first size (W) along
//! the wall, its second (H) up it, a few inches deep, flush on the room face of the wall or soffit
//! it is tagged at (the face nearest the tag, so on the room's side), throwing away from it. Where
//! a duct-mounted one has no wall or soffit near it, it is on the side (or the end) of the duct it
//! is tagged at, on the duct's centreline. Its height: the schedule's mounting height (`6" AFF`,
//! `TO TOP`, `CENTERLINE`), else the rule's (a supply's or an exhaust's top under the ceiling where
//! it is, a return's bottom low over the floor; a row saying `HIGH` or `LOW` decides). In a soffit
//! it stays inside the soffit's drop.
//!
//! The words and numbers are rule data; nothing here names a job. Nothing here panics; every scan
//! is capped.

use std::collections::BTreeSet;

use cadaddy_doc::{Drawing, Handle};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{AirDeviceType, BuildingSpec, MepKind, MepTerminal};
use serde::Deserialize;

/// The trade practice rule this module follows.
pub(crate) const RULE: &str = "M-TERMINAL-SIDEWALL";
/// Most schedule rows, columns and duct runs looked at (hostile specs).
const MAX_ROWS: usize = 5_000;
const MAX_COLUMNS: usize = 64;
const MAX_RUNS: usize = 200_000;
/// Longest text compared, characters.
const MAX_TEXT: usize = 400;

/// How an air terminal is mounted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mount {
    /// In the ceiling: a horizontal face.
    Ceiling,
    /// On (in) a wall or a soffit's side: a vertical face.
    Wall,
    /// On a duct's side or end (a sidewall register on its duct): a vertical face.
    Duct,
}

impl Mount {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Mount::Ceiling => "ceiling",
            Mount::Wall => "wall",
            Mount::Duct => "duct",
        }
    }
}

/// The numbers and words of [`RULE`].
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rule {
    /// Words in a schedule column's heading that make it the mounting column.
    pub mount_columns: Vec<String>,
    /// Words in the mounting column for a duct mounting.
    pub duct_words: Vec<String>,
    /// Words in the mounting column for a wall mounting.
    pub wall_words: Vec<String>,
    /// Words in a terminal's kind, or anywhere in its schedule row, naming a sidewall device.
    pub kind_words: Vec<String>,
    /// Words in its row that set it low or high on its wall.
    pub low_words: Vec<String>,
    pub high_words: Vec<String>,
    /// Words of its duty (its kind or row) that set a wall terminal low when nothing says.
    pub low_duties: Vec<String>,
    /// Words with a schedule's mounting height measuring it to the face's top or centreline (else
    /// its bottom), and words of one measured down from the ceiling (no height over the floor).
    pub top_words: Vec<String>,
    pub centre_words: Vec<String>,
    pub from_ceiling_words: Vec<String>,
    /// Its depth out from the face (inches).
    pub depth_in: f64,
    /// A high one's top under the ceiling (inches).
    pub top_under_ceiling_in: f64,
    /// A low one's bottom over the floor (inches).
    pub low_bottom_in: f64,
    /// How far from its tag (feet) its wall, soffit or duct is looked for.
    pub reach_ft: f64,
    pub basis: String,
}

/// Upper-case whole words of `s`.
fn words_of(s: &str) -> Vec<String> {
    s.chars()
        .take(MAX_TEXT)
        .collect::<String>()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// Whether one of `phrases` (each one or more words, in order) is among `words`.
fn has_any(words: &[String], phrases: &[String]) -> bool {
    phrases.iter().any(|p| {
        let parts: Vec<String> = words_of(p);
        !parts.is_empty() && words.windows(parts.len()).any(|w| w.iter().zip(&parts).all(|(a, b)| a == b))
    })
}

/// A finite positive number, else `or`.
fn positive(v: f64, or: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { or }
}

/// Where a mounting height is measured to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    Bottom,
    Top,
    Centre,
}

impl Rule {
    /// The rule as its data has it (an empty rule, naming no mounting, when the data has none).
    pub(crate) fn load() -> Self {
        serde_json::from_value(super::provenance::rule_data(RULE)).unwrap_or_default()
    }

    fn depth_in(&self) -> f64 {
        positive(self.depth_in, 3.0).min(12.0)
    }

    pub(crate) fn reach(&self, upf: f64) -> f64 {
        positive(self.reach_ft, super::propfill::HOST_SNAP_FT).min(20.0) * upf
    }

    /// The schedule row of `t`, by its mark.
    pub(crate) fn row<'a>(schedule: &'a [AirDeviceType], t: &MepTerminal) -> Option<&'a AirDeviceType> {
        let key = cadaddy_mepfix::duct_reader::mark_key(&t.tag);
        if key.is_empty() {
            return None;
        }
        schedule.iter().take(MAX_ROWS).find(|r| cadaddy_mepfix::duct_reader::mark_key(&r.tag) == key)
    }

    /// How `t` is mounted: its schedule row's mounting column, else a sidewall device by its row
    /// or its kind; else in the ceiling. A sprinkler head is none of these (a ceiling one here).
    pub(crate) fn mount(&self, schedule: &[AirDeviceType], t: &MepTerminal) -> Mount {
        if t.terminal_kind.to_ascii_lowercase().starts_with("sprinkler") {
            return Mount::Ceiling;
        }
        let row = Self::row(schedule, t);
        if let Some(r) = row {
            for (k, v) in r.properties.iter().take(MAX_COLUMNS) {
                if !has_any(&words_of(k), &self.mount_columns) {
                    continue;
                }
                let w = words_of(v);
                if has_any(&w, &self.duct_words) {
                    return Mount::Duct;
                }
                if has_any(&w, &self.wall_words) {
                    return Mount::Wall;
                }
            }
        }
        let row_says = row.is_some_and(|r| r.properties.values().take(MAX_COLUMNS).any(|v| has_any(&words_of(v), &self.kind_words)));
        if row_says || has_any(&words_of(&t.terminal_kind), &self.kind_words) { Mount::Wall } else { Mount::Ceiling }
    }

    /// Whether `t` is wall- or duct-mounted.
    pub(crate) fn on_a_side(&self, schedule: &[AirDeviceType], t: &MepTerminal) -> bool {
        self.mount(schedule, t) != Mount::Ceiling
    }

    /// The mounting height its schedule row gives (inches over the floor) and what it is measured
    /// to: a height with a word that makes it one (`AFF`, `MOUNT`, `TO TOP`), never one measured
    /// down from the ceiling (`from_ceiling_words`).
    fn scheduled(&self, row: &AirDeviceType) -> Option<(f64, To)> {
        for (k, v) in row.properties.iter().take(MAX_COLUMNS) {
            let text = format!("{v} {k}");
            let w = words_of(&text);
            if has_any(&w, &self.from_ceiling_words) {
                continue;
            }
            let Some(z) = super::propfill::mount_height_in(&text) else { continue };
            let to = if has_any(&w, &self.top_words) {
                To::Top
            } else if has_any(&w, &self.centre_words) {
                To::Centre
            } else {
                To::Bottom
            };
            return Some((z, to));
        }
        None
    }

    /// The face's height (feet): its second size, a round one's diameter.
    pub(crate) fn face_height_ft(t: &MepTerminal) -> f64 {
        let h = if t.size_in[1].is_finite() && t.size_in[1] > 0.0 { t.size_in[1] } else { t.size_in[0] };
        positive(h, 12.0).min(120.0) / 12.0
    }

    /// The bottom (feet over the floor) of a wall- or duct-mounted `t` with the ceiling at
    /// `ceiling_ft` where it is, and what set it: the schedule's mounting height, else the rule's
    /// (high under the ceiling, or low over the floor). None when it is high and no ceiling is
    /// known.
    pub(crate) fn bottom_ft(&self, schedule: &[AirDeviceType], t: &MepTerminal, ceiling_ft: Option<f64>) -> Option<(f64, &'static str)> {
        let h = Self::face_height_ft(t);
        let row = Self::row(schedule, t);
        if let Some((z, to)) = row.and_then(|r| self.scheduled(r)) {
            let z = z / 12.0;
            let b = match to {
                To::Bottom => z,
                To::Top => z - h,
                To::Centre => z - h / 2.0,
            };
            return Some((b.max(0.0), "the air device schedule's mounting height"));
        }
        let mut w = words_of(&t.terminal_kind);
        if let Some(r) = row {
            for v in r.properties.values().take(MAX_COLUMNS) {
                w.extend(words_of(v));
            }
        }
        let low = if has_any(&w, &self.low_words) {
            true
        } else if has_any(&w, &self.high_words) {
            false
        } else {
            has_any(&w, &self.low_duties)
        };
        if low {
            return Some((positive(self.low_bottom_in, 6.0).min(120.0) / 12.0, "the rule's low wall terminal height"));
        }
        let c = ceiling_ft.filter(|c| c.is_finite() && *c > 0.0)?;
        let top = c - positive(self.top_under_ceiling_in, 6.0).min(60.0) / 12.0;
        Some(((top - h).max(0.0), "the rule's high wall terminal height under the ceiling"))
    }

    /// The basis a placed terminal carries: the rule and what set its place.
    pub(crate) fn basis_for(&self, what: &str) -> String {
        let basis = if self.basis.trim().is_empty() { super::provenance::rule(RULE).basis } else { self.basis.clone() };
        format!("{RULE}: {basis} ({what})").chars().take(240).collect()
    }
}

/// What a wall- or duct-mounted terminal can sit on: the built walls and soffits (their plan
/// footprints where the plans draw them, with their heights), and which of them are soffits.
pub(crate) struct Hosts {
    pub pieces: Vec<super::propfill::WallPiece>,
    pub soffits: BTreeSet<Handle>,
}

impl Hosts {
    pub(crate) fn none() -> Hosts {
        Hosts { pieces: Vec::new(), soffits: BTreeSet::new() }
    }

    /// The walls and soffits built in `d`.
    pub(crate) fn of(d: &Drawing) -> Hosts {
        let mut pieces = super::propfill::wall_footprints_on_plans(d);
        let soffit = super::propfill::footprints_on_plans_made_as(d, "soffit");
        let soffits = soffit.iter().map(|p| p.1).collect();
        pieces.extend(soffit);
        Hosts { pieces, soffits }
    }
}

/// What it was set on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Host {
    Wall(Handle),
    Soffit(Handle),
    Duct,
}

impl Host {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Host::Wall(_) => "wall",
            Host::Soffit(_) => "soffit",
            Host::Duct => "duct",
        }
    }
}

/// A wall- or duct-mounted terminal as built: its plan box (middle line `a`–`b`, `depth` across
/// it), its heights (drawing units), the face direction it throws to, and its host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub a: Vec2,
    pub b: Vec2,
    pub depth: f64,
    pub z0: f64,
    pub z1: f64,
    pub out: Vec2,
    pub host: Option<Host>,
}

/// A face: the point on it, its direction along and out (toward the terminal).
struct Face {
    at: Vec2,
    along: Vec2,
    out: Vec2,
}

/// The side or end of the duct nearest `p` on `level` within `reach` (drawing units), and its
/// centreline height (feet over its floor).
fn duct_face(sp: &BuildingSpec, level: &str, p: Vec2, reach: f64) -> Option<(Face, f64)> {
    let ducts: Vec<&str> = sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.as_str()).collect();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut best: Option<(f64, Face, f64)> = None;
    for r in sp.mep.runs.iter().take(MAX_RUNS).filter(|r| r.level.eq_ignore_ascii_case(level) && ducts.contains(&r.system.as_str())) {
        if r.top_ft.is_some() {
            continue;
        }
        let w = positive(r.size_in[0], 0.0) / 12.0 * upf;
        let depth = if r.size_in[1].is_finite() && r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] };
        let depth = positive(depth, 0.0) / 12.0;
        let n = r.points.len();
        for (i, s) in r.points.windows(2).enumerate().take(MAX_RUNS) {
            let (a, b) = (Vec2::new(s[0][0], s[0][1]), Vec2::new(s[1][0], s[1][1]));
            let len = a.dist(b);
            if !(len.is_finite() && len > 1e-9) {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            let t = (p - a).dot(u);
            let bottom = r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(f64::NAN);
            if !bottom.is_finite() {
                continue;
            }
            let centre = bottom + depth / 2.0;
            // Past the run's open end: on its end face.
            let first_end = i == 0 && t < 0.0;
            let last_end = i + 2 == n && t > len;
            let face = if first_end || last_end {
                let (end, out) = if first_end { (a, u * -1.0) } else { (b, u) };
                let across = (p - end).dot(u.perp());
                Face { at: end + u.perp() * across.clamp(-w / 2.0, w / 2.0), along: u.perp(), out }
            } else {
                let q = a + u * t.clamp(0.0, len);
                let side = if (p - q).dot(u.perp()) >= 0.0 { u.perp() } else { u.perp() * -1.0 };
                Face { at: q + side * (w / 2.0), along: u, out: side }
            };
            let dd = face.at.dist(p);
            if dd <= reach && best.as_ref().is_none_or(|(bd, _, _)| dd < *bd) {
                best = Some((dd, face, centre));
            }
        }
    }
    best.map(|(_, f, c)| (f, c))
}

/// Where a wall- or duct-mounted `t` on `level` (floor at `floor_z`, drawing units) is built, its
/// bottom `bottom_ft` over the floor as seated: on the face of the nearest wall or soffit at its
/// height (a soffit's drop holds it), else a duct-mounted one on its duct's side or end; with
/// none near, upright where it was read, facing as its plan's x axis (its host none).
pub(crate) fn place(rule: &Rule, hosts: &Hosts, sp: &BuildingSpec, t: &MepTerminal, mount: Mount, floor_z: f64, upf: f64) -> Placed {
    let p = Vec2::new(t.at[0], t.at[1]);
    let inch = upf / 12.0;
    let w = positive(t.size_in[0], 12.0).min(240.0) * inch;
    let h = Rule::face_height_ft(t) * upf;
    let depth = rule.depth_in() * inch;
    let reach = rule.reach(upf);
    let bottom = if t.bottom_ft.is_finite() { t.bottom_ft } else { 0.0 };
    let mut z0 = floor_z + bottom * upf;
    let on_face = |f: Face, z0: f64, host: Option<Host>| {
        let mid = f.at + f.out * (depth / 2.0);
        let half = f.along * (w / 2.0);
        Placed { a: mid - half, b: mid + half, depth, z0, z1: z0 + h, out: f.out, host }
    };
    let mid_z = z0 + h / 2.0;
    let wall = super::propfill::wall_face(&hosts.pieces, &t.level, p, reach, Some(mid_z))
        .or_else(|| super::propfill::wall_face(&hosts.pieces, &t.level, p, reach, None));
    if let Some(f) = wall {
        let soffit = hosts.soffits.contains(&f.wall);
        if soffit {
            // Inside the soffit's drop: its piece's heights.
            let band = hosts
                .pieces
                .iter()
                .filter(|x| x.1 == f.wall)
                .map(|x| x.3)
                .fold([f64::INFINITY, f64::NEG_INFINITY], |a, z| [a[0].min(z[0]), a[1].max(z[1])]);
            if band[0].is_finite() && band[1].is_finite() && band[1] > band[0] {
                z0 = if band[1] - band[0] >= h { z0.clamp(band[0], band[1] - h) } else { band[0] };
            }
        }
        let host = if soffit { Host::Soffit(f.wall) } else { Host::Wall(f.wall) };
        return on_face(Face { at: f.at, along: f.along, out: f.out }, z0, Some(host));
    }
    if mount == Mount::Duct
        && let Some((f, centre)) = duct_face(sp, &t.level, p, reach)
    {
        return on_face(f, floor_z + centre * upf - h / 2.0, Some(Host::Duct));
    }
    let along = Vec2::new(1.0, 0.0);
    let out = Vec2::new(0.0, -1.0);
    Placed { a: p - along * (w / 2.0), b: p + along * (w / 2.0), depth, z0, z1: z0 + h, out, host: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn row(tag: &str, cols: &[(&str, &str)]) -> AirDeviceType {
        AirDeviceType {
            tag: tag.into(),
            properties: cols.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>(),
            source: "schedule".into(),
        }
    }

    fn term(tag: &str, kind: &str, size: [f64; 2]) -> MepTerminal {
        serde_json::from_value(
            serde_json::json!({"system": "SA", "level": "L1", "at": [0, 0], "size_in": size, "bottom_ft": 8.5, "terminal_kind": kind, "tag": tag}),
        )
        .unwrap_or_else(|e| panic!("terminal: {e}"))
    }

    /// The mounting comes from the schedule's mounting column under any heading the data names,
    /// then a sidewall type or kind; a lay-in or unmarked one is a ceiling one.
    #[test]
    fn a_terminals_mounting_is_its_schedule_rows_whatever_the_columns_heading() {
        let r = Rule::load();
        let sched = vec![
            row("A-1", &[("MOUNTING", "DUCT")]),
            row("B2", &[("MTG.", "Side Wall")]),
            row("C-3", &[("MOUNTING TYPE", "WALL / SURFACE")]),
            row("D-4", &[("DESCRIPTION", "SIDEWALL SUPPLY REGISTER"), ("MOUNTING", "SURFACE")]),
            row("E-5", &[("MOUNTING", "LAY-IN"), ("NOTES", "DRYWALL CEILING FRAME")]),
            row("F-6", &[("TYPE", "SUPPLY DIFFUSER")]),
        ];
        let got: Vec<Mount> =
            ["A1", "B-2", "C-3", "D-4", "E-5", "F-6", "G-7"].iter().map(|m| r.mount(&sched, &term(m, "supply_diffuser", [12.0, 8.0]))).collect();
        assert_eq!(got, vec![Mount::Duct, Mount::Wall, Mount::Wall, Mount::Wall, Mount::Ceiling, Mount::Ceiling, Mount::Ceiling]);
        // A kind naming a sidewall device, with no row.
        assert_eq!(r.mount(&[], &term("", "sidewall_register", [12.0, 8.0])), Mount::Wall);
        // A sprinkler is never an air terminal on a wall here.
        assert_eq!(r.mount(&sched, &term("A-1", "sprinkler_sidewall", [1.0, 0.0])), Mount::Ceiling);
    }

    /// Its height: the schedule's (to its bottom, top or centreline), else high under the ceiling
    /// for a supply and low for a return; a row's HIGH or LOW decides; one measured down from the
    /// ceiling is no mounting height over the floor.
    #[test]
    fn a_wall_terminals_height_is_the_schedules_else_the_rules_by_its_duty() {
        let r = Rule::load();
        let sched = vec![
            row("S-1", &[("MOUNTING", "WALL"), ("REMARKS", "6\" AFF")]),
            row("S-2", &[("MOUNTING", "WALL"), ("MOUNTING HEIGHT", "7'-0\" TO TOP")]),
            row("S-3", &[("MOUNTING", "WALL"), ("NOTES", "MOUNT AT 48\" CENTERLINE")]),
            row("S-4", &[("MOUNTING", "WALL"), ("TYPE", "SUPPLY REGISTER")]),
            row("R-5", &[("MOUNTING", "WALL"), ("TYPE", "RETURN GRILLE")]),
            row("R-6", &[("MOUNTING", "WALL"), ("TYPE", "RETURN GRILLE, HIGH")]),
            row("S-7", &[("MOUNTING", "WALL"), ("NOTES", "TOP 8\" BELOW CEILING")]),
        ];
        let b = |m: &str, kind: &str| r.bottom_ft(&sched, &term(m, kind, [24.0, 12.0]), Some(9.0)).map(|(b, _)| (b * 12.0 * 1000.0).round() / 1000.0);
        assert_eq!(b("S-1", "supply_diffuser"), Some(6.0));
        assert_eq!(b("S-2", "supply_diffuser"), Some(84.0 - 12.0));
        assert_eq!(b("S-3", "supply_diffuser"), Some(48.0 - 6.0));
        assert_eq!(b("S-4", "supply_diffuser"), Some(108.0 - 6.0 - 12.0));
        assert_eq!(b("R-5", "return_grille"), Some(6.0));
        assert_eq!(b("R-6", "return_grille"), Some(108.0 - 6.0 - 12.0));
        assert_eq!(b("S-7", "supply_diffuser"), Some(108.0 - 6.0 - 12.0));
        // High with no ceiling known: nothing to set it by.
        assert_eq!(r.bottom_ft(&sched, &term("S-4", "supply_diffuser", [24.0, 12.0]), None), None);
    }
}
