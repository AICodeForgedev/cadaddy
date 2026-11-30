//! What stands in an elevator's hoistway (Q6863): its entrances, guide rails, counterweight,
//! buffers, pit ladder, hall stations and hoist beam, built from the elevator's documents.
//!
//! The shaft, pit and overrun ([`super::hoistway`]) are a box; the elevator the field installs
//! fills it. The shop drawings say what it is (rules as data in `hoistway.json` `equipment`):
//! the entrance's clear opening (`3'-6" CLEAR OPENING`, `ENTRANCE 3'-6" x 7'-0"`) and its label
//! (`2 HOUR`), the car's and the counterweight's DBG (distance between guide rails' blades), a
//! side or rear counterweight, the strike side, the car's buffers. A value no document gives is
//! the rules' trade practice, said as such on the element.
//!
//! Each stack (one elevator's shafts on the storeys it serves) gets:
//! - an **entrance at every landing**, on the shaft wall the plan's landing door shows (else the
//!   wall facing the floor): the sill at the landing floor, the header and door track over the
//!   opening (both running the panel's travel beside it), the sliding panel, the frame's two
//!   jambs and head. The wall is opened for it; a swing door the plan drew there goes, the
//!   entrance keeping it as the design value beside the corrected one with the reason and rule.
//! - the car's two **guide rails** at the car's centreline, the blades the DBG apart, and the
//!   counterweight's two, each the hoistway's full height (pit floor to its ceiling: pit depth
//!   plus travel plus overhead);
//! - the **counterweight** between its rails (on the side with the room, or the rear);
//! - the **buffers** on the pit floor under the car and the counterweight, the **pit ladder** on
//!   the strike side of the lowest entrance, a **hall station** beside each entrance at 42 in,
//!   the **hoist beam** across the top of the hoistway over the car.
//!
//! The hoistway-wide parts stand on the lowest landing's plan (as the pit does); an entrance and
//! its hall station on its own landing's.

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, EntityKind, Handle, Mesh, MeshFace, RawTag, Space};
use cadaddy_geom::{Bounds2, Vec2};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, ElevatorData, Made};
use serde::Deserialize;
use serde_json::{Value, json};

use super::hoistway::{self as hw, Len, Reading, Shaft};
use super::wallgen;

/// Notes kept.
const MAX_NOTES: usize = 40;
/// Values kept per list read.
const MAX_READ: usize = 64;

/// The parts made.
pub(crate) const SILL: &str = "elevator-sill";
pub(crate) const HEADER: &str = "elevator-header";
pub(crate) const PANEL: &str = "elevator-door-panel";
pub(crate) const JAMB: &str = "elevator-frame-jamb";
pub(crate) const HEAD: &str = "elevator-frame-head";
pub(crate) const RAIL: &str = "elevator-rail";
pub(crate) const COUNTERWEIGHT: &str = "elevator-counterweight";
pub(crate) const BUFFER: &str = "elevator-buffer";
pub(crate) const LADDER: &str = "pit-ladder";
pub(crate) const HALL_STATION: &str = "elevator-hall-station";
pub(crate) const HOIST_BEAM: &str = "hoist-beam";

/// The rules as data (`hoistway.json` `hoistway.equipment`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub entrance_words: Vec<String>,
    pub entrance_width_words: Vec<String>,
    pub entrance_height_words: Vec<String>,
    pub not_entrance_words: Vec<String>,
    pub entrance_width_range_ft: [f64; 2],
    pub entrance_height_range_ft: [f64; 2],
    pub car_dbg_words: Vec<String>,
    pub cwt_dbg_words: Vec<String>,
    pub dbg_range_ft: [f64; 2],
    pub rating_context_words: Vec<String>,
    pub rating_hour_words: Vec<String>,
    pub rating_minute_words: Vec<String>,
    pub rating_range_hr: [f64; 2],
    pub cwt_side_words: Vec<String>,
    pub cwt_rear_words: Vec<String>,
    pub strike_left_words: Vec<String>,
    pub strike_right_words: Vec<String>,
    pub car_buffer_words: Vec<String>,
    pub max_car_buffers: u32,
    pub default_entrance_width_ft: f64,
    pub default_entrance_height_ft: f64,
    pub default_entrance_basis: String,
    pub default_rating: String,
    pub default_rating_basis: String,
    pub track_factor: f64,
    pub track_extend_in: f64,
    pub sill_depth_in: f64,
    pub sill_thick_in: f64,
    pub header_height_in: f64,
    pub header_depth_in: f64,
    pub panel_thick_in: f64,
    pub panel_overlap_in: f64,
    pub frame_face_in: f64,
    pub entrance_basis: String,
    pub car_rail_base_in: f64,
    pub car_rail_height_in: f64,
    pub cwt_rail_base_in: f64,
    pub cwt_rail_height_in: f64,
    pub bracket_in: f64,
    pub rail_basis: String,
    pub cwt_zone_in: f64,
    pub cwt_thick_in: f64,
    pub default_cwt_dbg_ft: f64,
    pub cwt_height_ft: f64,
    pub cwt_basis: String,
    pub default_car_buffers: u32,
    pub buffer_size_in: f64,
    pub buffer_height_ft: f64,
    pub buffer_basis: String,
    pub ladder_width_in: f64,
    pub ladder_standoff_in: f64,
    pub ladder_above_sill_ft: f64,
    pub ladder_basis: String,
    pub hall_station_height_in: f64,
    pub hall_station_size_in: [f64; 2],
    pub hall_station_depth_in: f64,
    pub hall_station_from_jamb_in: f64,
    pub hall_station_basis: String,
    pub hoist_beam_in: f64,
    pub hoist_beam_below_ceiling_in: f64,
    pub hoist_beam_basis: String,
    pub default_strike: String,
    pub strike_basis: String,
    pub front_basis: String,
    pub door_reason: String,
    pub rule: String,
}

fn in_range(v: f64, r: [f64; 2]) -> bool {
    v.is_finite() && v >= r[0] && v <= r[1]
}

// ─── Reading ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fam {
    Entrance,
    Width,
    Height,
    CarDbg,
    CwtDbg,
}

fn has(up: &[char], words: &[String]) -> bool {
    words.iter().any(|w| !hw::find_word(up, w).is_empty())
}

/// A rating written before an hour or minute word (`2 HOUR`, `1-1/2 HR`, `1 1/2 HOURS`, `90
/// MINUTE`): its hours, or none.
fn rating_hours(up: &[char], r: &Rules) -> Option<(f64, String)> {
    let before = |a: usize| -> Option<f64> {
        // The figure just before `a`: digits, `.`, `/`, `-` and single spaces.
        let mut s = a;
        while s > 0 && up.get(s - 1) == Some(&' ') {
            s -= 1;
        }
        let end = s;
        while s > 0 && end - s < 8 && up.get(s - 1).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '/' | '-' | ' ')) {
            s -= 1;
        }
        let fig: String = up.get(s..end)?.iter().collect();
        let fig = fig.trim().trim_start_matches('-').trim();
        let part = |x: &str| -> Option<f64> {
            match x.split_once('/') {
                Some((n, d)) => {
                    let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
                    (d > 0.0 && n < d).then_some(n / d)
                }
                None => x.trim().parse::<f64>().ok(),
            }
        };
        let mut words = fig.split(['-', ' ']).filter(|w| !w.is_empty());
        let first = words.next()?;
        match words.next() {
            Some(frac) if frac.contains('/') => Some(part(first)? + part(frac)?),
            Some(_) => None,
            None => part(first),
        }
    };
    for (words, per) in [(&r.rating_hour_words, 1.0), (&r.rating_minute_words, 60.0)] {
        for w in words {
            for (a, _) in hw::find_word(up, w) {
                if let Some(v) = before(a).map(|v| v / per).filter(|v| in_range(*v, r.rating_range_hr)) {
                    let text = if per > 1.0 {
                        format!("{:.0} min", v * 60.0)
                    } else if (v - v.round()).abs() < 1e-6 {
                        format!("{:.0} hr", v)
                    } else {
                        let whole = v.floor();
                        let frac = v - whole;
                        let f = [(0.25, "1/4"), (0.5, "1/2"), (0.75, "3/4"), (1.0 / 3.0, "1/3")]
                            .iter()
                            .find(|(x, _)| (frac - x).abs() < 0.01)
                            .map_or_else(|| format!("{frac:.2}"), |(_, s)| (*s).to_string());
                        if whole > 0.0 { format!("{whole:.0}-{f} hr") } else { format!("{f} hr") }
                    };
                    return Some((v, text));
                }
            }
        }
    }
    None
}

/// The whole number just after `b` (past spaces, `:`, `-`, `=`), when it is one.
fn count_after(up: &[char], b: usize) -> Option<u32> {
    let mut i = b;
    while up.get(i).is_some_and(|c| matches!(c, ' ' | ':' | '-' | '=')) {
        i += 1;
    }
    let s = i;
    while up.get(i).is_some_and(char::is_ascii_digit) && i - s < 3 {
        i += 1;
    }
    if i == s || up.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '\'' | '"' | '/' | '.')) {
        return None;
    }
    up.get(s..i)?.iter().collect::<String>().parse().ok()
}

/// Read one segment of a submittal's line (upper case, its lengths found) for what stands in the
/// shaft; into `out`, each value with where it was read.
pub(super) fn read_segment(up: &[char], lens: &[Len], at: &str, r: &Rules, out: &mut Reading) {
    let push_s = |list: &mut Vec<(String, String)>, v: &str| {
        if list.len() < MAX_READ {
            list.push((v.to_string(), at.to_string()));
        }
    };
    let push = |list: &mut Vec<(f64, String)>, v: f64| {
        if list.len() < MAX_READ {
            list.push((v, at.to_string()));
        }
    };
    if has(up, &r.cwt_side_words) {
        push_s(&mut out.cwt_positions, "side");
    } else if has(up, &r.cwt_rear_words) {
        push_s(&mut out.cwt_positions, "rear");
    }
    if has(up, &r.strike_left_words) {
        push_s(&mut out.strikes, "left");
    } else if has(up, &r.strike_right_words) {
        push_s(&mut out.strikes, "right");
    }
    if has(up, &r.rating_context_words)
        && let Some((_, text)) = rating_hours(up, r)
    {
        push_s(&mut out.ratings, &text);
    }
    for w in &r.car_buffer_words {
        for (_, b) in hw::find_word(up, w) {
            if let Some(n) = count_after(up, b).filter(|n| *n >= 1 && *n <= r.max_car_buffers.max(1)) {
                push(&mut out.car_buffers, f64::from(n));
            }
        }
    }
    if lens.is_empty() {
        return;
    }
    // The keywords, longest first, each place taken once (`CWT DBG` is the counterweight's).
    let mut words: Vec<(&str, Fam)> = Vec::new();
    for (ws, f) in [
        (&r.entrance_words, Fam::Entrance),
        (&r.entrance_width_words, Fam::Width),
        (&r.entrance_height_words, Fam::Height),
        (&r.car_dbg_words, Fam::CarDbg),
        (&r.cwt_dbg_words, Fam::CwtDbg),
    ] {
        words.extend(ws.iter().map(|w| (w.as_str(), f)));
    }
    words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    let mut taken = vec![false; up.len()];
    let mut keys: Vec<(usize, usize, Fam)> = Vec::new();
    for (w, f) in words {
        for (a, b) in hw::find_word(up, w) {
            if taken.get(a..b).is_some_and(|x| x.iter().any(|t| *t)) {
                continue;
            }
            for t in taken.iter_mut().take(b).skip(a) {
                *t = true;
            }
            keys.push((a, b, f));
        }
    }
    if keys.is_empty() {
        return;
    }
    keys.sort_by_key(|k| k.0);
    let entrance_ok = !has(up, &r.not_entrance_words);
    // The lengths that belong to the keyword at `k`: after it up to the next keyword, else before
    // it back to the one before.
    let near = |k: &(usize, usize, Fam)| -> Vec<Len> {
        let next = keys.iter().filter(|o| o.0 >= k.1).map(|o| o.0).min().unwrap_or(up.len());
        let prev = keys.iter().filter(|o| o.1 <= k.0).map(|o| o.1).max().unwrap_or(0);
        let after: Vec<Len> = lens.iter().copied().filter(|l| l.start >= k.1 && l.end <= next).collect();
        if !after.is_empty() {
            return after;
        }
        lens.iter().copied().filter(|l| l.end <= k.0 && l.start >= prev).collect()
    };
    for k in &keys {
        let mine = near(k);
        match k.2 {
            Fam::Entrance if entrance_ok => {
                // A size: the clear width by the height, joined by an X.
                for w in mine.windows(2) {
                    let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
                    let between: String = up.get(a.end..b.start).unwrap_or_default().iter().collect();
                    if matches!(between.trim(), "X" | "\u{D7}" | "*")
                        && in_range(a.ft, r.entrance_width_range_ft)
                        && in_range(b.ft, r.entrance_height_range_ft)
                    {
                        push(&mut out.entrance_widths, a.ft);
                        push(&mut out.entrance_heights, b.ft);
                        break;
                    }
                }
            }
            Fam::Width if entrance_ok => {
                if let Some(l) = mine.first().filter(|l| in_range(l.ft, r.entrance_width_range_ft)) {
                    push(&mut out.entrance_widths, l.ft);
                }
            }
            Fam::Height if entrance_ok => {
                if let Some(l) = mine.first().filter(|l| in_range(l.ft, r.entrance_height_range_ft)) {
                    push(&mut out.entrance_heights, l.ft);
                }
            }
            Fam::CarDbg | Fam::CwtDbg => {
                if let Some(l) = mine.first().filter(|l| in_range(l.ft, r.dbg_range_ft)) {
                    push(if k.2 == Fam::CarDbg { &mut out.car_dbgs } else { &mut out.cwt_dbgs }, l.ft);
                }
            }
            _ => {}
        }
    }
}

/// Whether anything of the shaft's equipment was read.
pub(super) fn read_any(x: &Reading) -> bool {
    !(x.entrance_widths.is_empty()
        && x.entrance_heights.is_empty()
        && x.ratings.is_empty()
        && x.car_dbgs.is_empty()
        && x.cwt_dbgs.is_empty()
        && x.cwt_positions.is_empty()
        && x.strikes.is_empty()
        && x.car_buffers.is_empty())
}

/// The text value most read (the first read among equals), with where.
fn most(list: &[(String, String)]) -> Option<(String, String)> {
    let mut out: Vec<(String, String, usize)> = Vec::new();
    for (v, at) in list {
        match out.iter_mut().find(|o| o.0 == *v) {
            Some(o) => o.2 += 1,
            None => out.push((v.clone(), at.clone(), 1)),
        }
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.2));
    out.into_iter().next().map(|o| (o.0, o.1))
}

/// Put what was read of the shaft's equipment into `data`.
pub(super) fn fill(x: &Reading, data: &mut ElevatorData) {
    let mut src = |key: &str, at: &str| {
        data.sources.insert(key.into(), at.chars().take(200).collect());
    };
    let first = |list: &[(f64, String)]| hw::ranked(list).into_iter().next();
    let nums: Vec<(&str, Option<(f64, String, usize)>)> = vec![
        ("entrance_width", first(&x.entrance_widths)),
        ("entrance_height", first(&x.entrance_heights)),
        ("car_dbg", first(&x.car_dbgs)),
        ("cwt_dbg", first(&x.cwt_dbgs)),
        ("car_buffers", first(&x.car_buffers)),
    ];
    for (key, v) in &nums {
        if let Some((_, at, _)) = v {
            src(key, at);
        }
    }
    let texts: Vec<(&str, Option<(String, String)>)> =
        vec![("entrance_rating", most(&x.ratings)), ("cwt_position", most(&x.cwt_positions)), ("strike", most(&x.strikes))];
    for (key, v) in &texts {
        if let Some((_, at)) = v {
            src(key, at);
        }
    }
    let num = |i: usize| nums.get(i).and_then(|x| x.1.as_ref()).map(|x| x.0);
    let text = |i: usize| texts.get(i).and_then(|x| x.1.as_ref()).map(|x| x.0.clone());
    data.entrance_width_ft = num(0);
    data.entrance_height_ft = num(1);
    data.car_dbg_ft = num(2);
    data.cwt_dbg_ft = num(3);
    data.car_buffers = num(4).filter(|n| n.is_finite() && *n >= 1.0 && *n <= 16.0).map(|n| n.round() as u32);
    data.entrance_rating = text(0);
    data.cwt_position = text(1);
    data.strike = text(2);
}

// ─── Building ────────────────────────────────────────────────────────────────

/// One elevator's shafts, lowest landing first, with its pit depth and overhead (feet) and where
/// each came from (empty: the rules' trade practice).
pub(super) struct Stack {
    pub shafts: Vec<Shaft>,
    pub pit_ft: f64,
    pub pit_from: String,
    pub overhead_ft: f64,
    pub overhead_from: String,
}

/// A side of a shaft's box: the one at its least y, greatest y, least x, greatest x.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    S,
    N,
    W,
    E,
}

impl Side {
    const ALL: [Side; 4] = [Side::S, Side::N, Side::W, Side::E];

    fn name(self) -> &'static str {
        match self {
            Side::S => "south",
            Side::N => "north",
            Side::W => "west",
            Side::E => "east",
        }
    }
}

/// A shaft seen from its landing through the side `side`: `u` across it left to right, `v`
/// into it from that side's inner face (`n` the way in); `w` its width across, `dep` its depth.
#[derive(Clone, Copy, Debug)]
struct Frame {
    o: Vec2,
    u: Vec2,
    n: Vec2,
    w: f64,
    dep: f64,
}

impl Frame {
    fn of(r: &Bounds2, side: Side) -> Frame {
        let (w, h) = (r.width(), r.height());
        match side {
            Side::S => Frame { o: r.min, u: Vec2::new(1.0, 0.0), n: Vec2::new(0.0, 1.0), w, dep: h },
            Side::N => Frame { o: r.max, u: Vec2::new(-1.0, 0.0), n: Vec2::new(0.0, -1.0), w, dep: h },
            Side::W => Frame { o: Vec2::new(r.min.x, r.max.y), u: Vec2::new(0.0, -1.0), n: Vec2::new(1.0, 0.0), w: h, dep: w },
            Side::E => Frame { o: Vec2::new(r.max.x, r.min.y), u: Vec2::new(0.0, 1.0), n: Vec2::new(-1.0, 0.0), w: h, dep: w },
        }
    }

    fn at(&self, u: f64, v: f64) -> Vec2 {
        self.o + self.u * u + self.n * v
    }

    /// The plan box `u0..u1` across, `v0..v1` in.
    fn rect(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> Bounds2 {
        Bounds2::from_points([self.at(u0, v0), self.at(u1, v1)])
    }

    /// Where a plan point is: across, in.
    fn local(&self, p: Vec2) -> (f64, f64) {
        let d = p - self.o;
        (d.dot(self.u), d.dot(self.n))
    }
}

/// The side of `rect`'s walls (`t` thick, outside it) a door at `b` (its leaf and swing) stands
/// in: the side whose wall it overlaps most, how far the overlap's middle is across, and the
/// overlap's area; none when it is in none.
fn door_side(rect: &Bounds2, t: f64, b: &Bounds2, reach: f64) -> Option<(Side, f64, f64)> {
    Side::ALL
        .iter()
        .filter_map(|s| {
            let f = Frame::of(rect, *s);
            let wall = f.rect(0.0, f.w, -t - reach.min(t), reach.min(t));
            let ov = b.intersection(&wall);
            if ov.is_empty() || ov.width() <= 0.0 || ov.height() <= 0.0 {
                return None;
            }
            Some((*s, f.local(ov.center()).0, ov.width() * ov.height()))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))
}

/// The boxes of a mesh made of 8-corner, 6-face boxes: box `k` copied into `out`.
fn copy_piece(m: &Mesh, k: usize, out: &mut Mesh) {
    let (Some(vs), Some(fs)) = (m.vertices.get(8 * k..8 * k + 8), m.faces.get(6 * k..6 * k + 6)) else { return };
    let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
    let from = u32::try_from(8 * k).unwrap_or(u32::MAX);
    out.vertices.extend_from_slice(vs);
    for f in fs {
        out.faces.push(MeshFace { v: f.v.iter().map(|i| i.saturating_sub(from).saturating_add(base)).collect(), hidden: f.hidden });
    }
}

/// Open wall element `h` for an entrance: each of its boxes the hole (plan box, `z0..z1`) crosses
/// is cut into its pieces beside, above and below the hole. Whether it changed.
fn open_wall(d: &mut Drawing, h: Handle, hole: &Bounds2, z0: f64, z1: f64, tol: f64, max_t: f64) -> bool {
    let Some(EntityKind::Mesh(m)) = d.model.get(h).map(|e| e.kind.clone()) else { return false };
    let ps = hw::pieces(&m);
    if ps.iter().any(|p| p.3 == usize::MAX) {
        return false;
    }
    let mut out = wallgen::empty_mesh();
    let mut changed = false;
    for (b, z, square, k) in ps {
        let ov = b.intersection(hole);
        let crosses = square && !ov.is_empty() && ov.width() > 0.0 && ov.height() > 0.0 && z.0 < z1 - tol && z.1 > z0 + tol;
        let wall = hw::Wall { handle: h, b, wall_type: None };
        let Some((run, th)) = wall.axis(max_t).filter(|_| crosses) else {
            copy_piece(&m, k, &mut out);
            continue;
        };
        let (a0, a1) = (hw::lo(&b, run), hw::hi(&b, run));
        let (i0, i1) = (hw::lo(hole, run).max(a0), hw::hi(hole, run).min(a1));
        if i1 - i0 <= tol {
            copy_piece(&m, k, &mut out);
            continue;
        }
        changed = true;
        let mid = if run == 0 { (b.min.y + b.max.y) / 2.0 } else { (b.min.x + b.max.x) / 2.0 };
        let pt = |s: f64| if run == 0 { Vec2::new(s, mid) } else { Vec2::new(mid, s) };
        if i0 - a0 > tol {
            wallgen::add_box(&mut out, pt(a0), pt(i0), th, z.0, z.1);
        }
        if a1 - i1 > tol {
            wallgen::add_box(&mut out, pt(i1), pt(a1), th, z.0, z.1);
        }
        if z.1 - z1 > tol {
            wallgen::add_box(&mut out, pt(i0), pt(i1), th, z1.max(z.0), z.1);
        }
        if z0 - z.0 > tol {
            wallgen::add_box(&mut out, pt(i0), pt(i1), th, z.0, z0.min(z.1));
        }
    }
    if !changed {
        return false;
    }
    if out.faces.is_empty() {
        d.model.remove(h);
        return true;
    }
    d.modify_entity(h, |e| e.kind = EntityKind::Mesh(out)).is_ok()
}

/// A value and where it came from: the documents (`Some(source)`) or the rules (none).
#[derive(Clone, Debug)]
struct Known<T> {
    v: T,
    from: Option<String>,
}

impl<T> Known<T> {
    fn doc(&self) -> bool {
        self.from.is_some()
    }

    fn says(&self) -> String {
        self.from.clone().unwrap_or_else(|| "trade practice".into())
    }
}

/// What every part of one elevator is made with.
struct Values {
    ew: Known<f64>,
    eh: Known<f64>,
    rating: Known<String>,
    car_dbg: Option<Known<f64>>,
    cwt_dbg: Option<Known<f64>>,
    cwt_rear: Known<bool>,
    strike: Option<Known<String>>,
    buffers: Known<u32>,
}

fn values(data: &ElevatorData, r: &Rules) -> Values {
    let src = |key: &str| Some(data.sources.get(key).cloned().unwrap_or_else(|| "the elevator submittal".into()));
    let num = |v: Option<f64>, key: &str, range: [f64; 2]| v.filter(|x| in_range(*x, range)).map(|v| Known { v, from: src(key) });
    let ew = num(data.entrance_width_ft, "entrance_width", r.entrance_width_range_ft)
        .unwrap_or(Known { v: r.default_entrance_width_ft.max(2.0), from: None });
    let eh = num(data.entrance_height_ft, "entrance_height", r.entrance_height_range_ft)
        .unwrap_or(Known { v: r.default_entrance_height_ft.max(6.0), from: None });
    let rating = match data.entrance_rating.as_ref().filter(|x| !x.trim().is_empty()) {
        Some(x) => Known { v: x.trim().chars().take(40).collect(), from: src("entrance_rating") },
        None => Known { v: r.default_rating.clone(), from: None },
    };
    let cwt_rear = match data.cwt_position.as_deref().map(str::trim) {
        Some(p) if p.eq_ignore_ascii_case("rear") => Known { v: true, from: src("cwt_position") },
        Some(p) if p.eq_ignore_ascii_case("side") => Known { v: false, from: src("cwt_position") },
        _ => Known { v: false, from: None },
    };
    let strike = data
        .strike
        .as_deref()
        .map(str::trim)
        .filter(|s| s.eq_ignore_ascii_case("left") || s.eq_ignore_ascii_case("right"))
        .map(|s| Known { v: s.to_ascii_lowercase(), from: src("strike") });
    let buffers = match data.car_buffers.filter(|n| *n >= 1 && *n <= r.max_car_buffers.max(1)) {
        Some(n) => Known { v: n, from: src("car_buffers") },
        None => Known { v: r.default_car_buffers.clamp(1, 4), from: None },
    };
    Values {
        ew,
        eh,
        rating,
        car_dbg: num(data.car_dbg_ft, "car_dbg", r.dbg_range_ft),
        cwt_dbg: num(data.cwt_dbg_ft, "cwt_dbg", r.dbg_range_ft),
        cwt_rear,
        strike,
        buffers,
    }
}

/// Adds the elements of one elevator, counting them by part.
struct Maker {
    name: String,
    added: std::collections::BTreeMap<&'static str, usize>,
}

impl Maker {
    /// Add a box part on `level`: plan box `rect`, `z0..z1` (drawing units), how it is known, its
    /// basis, its numbers (feet) and texts, each with its source.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        d: &mut Drawing,
        part: &'static str,
        level: &str,
        rect: &Bounds2,
        z: (f64, f64),
        made: Made,
        basis: &str,
        nums: &[(&str, f64, &str, SourceKind)],
        texts: &[(&str, &str, &str, SourceKind)],
    ) -> Option<Handle> {
        if !(rect.width() > 0.0
            && rect.height() > 0.0
            && z.1 > z.0
            && rect.min.is_finite()
            && rect.max.is_finite()
            && z.0.is_finite()
            && z.1.is_finite())
        {
            return None;
        }
        let mut m = wallgen::empty_mesh();
        hw::slab(&mut m, rect, z.0, z.1);
        let mut x = hw::tags(part, level, &self.name, made, basis);
        x.push(RawTag { code: 1000, value: format!("hoistway:{}", self.name.chars().take(200).collect::<String>()) });
        let mut ps = Props::default();
        for (k, v, src, kind) in nums {
            if v.is_finite() {
                let mut p = Prop::new((v * 100.0).round() / 100.0, Source::from_doc(*kind, src));
                p.unit = Some("ft".into());
                let _ = ps.set(k, p);
            }
        }
        for (k, v, src, kind) in texts {
            if !v.trim().is_empty() {
                let _ = ps.set(k, Prop::new(v.to_string(), Source::from_doc(*kind, src)));
            }
        }
        let x = props::write(&x, &ps);
        let h = d.add(&Space::Model, Common { layer: hw::LAYER.into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).ok()?;
        *self.added.entry(part).or_default() += 1;
        Some(h)
    }
}

fn kind(doc: bool) -> SourceKind {
    if doc { SourceKind::Submittal } else { SourceKind::Rule }
}

fn status(doc: bool) -> Made {
    if doc { Made::Derived } else { Made::Inferred }
}

/// Build every elevator's shaft equipment (see the module doc); the report.
pub(super) fn build(d: &mut Drawing, sp: &BuildingSpec, hr: &hw::Rules, data: &ElevatorData, stacks: &[Stack], upf: f64) -> Value {
    let r = &hr.equipment;
    if stacks.is_empty() || r.entrance_basis.is_empty() {
        return json!({"elevators": 0});
    }
    let inch = upf / 12.0;
    let tol = hr.tolerance_in.max(0.5) * inch;
    let max_t = 2.0 * upf;
    let vals = values(data, r);
    let mut notes: Vec<String> = Vec::new();
    let mut report: Vec<Value> = Vec::new();
    let mut total: std::collections::BTreeMap<&'static str, usize> = std::collections::BTreeMap::new();
    let (mut doors_replaced, mut walls_opened) = (0usize, 0usize);
    let elev = |l: &str| sp.level(l).map(|x| x.elevation_ft);
    for st in stacks {
        let shafts: Vec<&Shaft> = st.shafts.iter().filter(|s| elev(&s.level).is_some()).collect();
        let (Some(low), Some(top)) = (shafts.first().copied(), shafts.last().copied()) else { continue };
        let (low_ft, top_ft) = (elev(&low.level).unwrap_or(0.0), elev(&top.level).unwrap_or(0.0));
        let pit_floor = (low_ft - st.pit_ft) * upf;
        let ceiling = (top_ft + st.overhead_ft) * upf;
        if !ceiling.is_finite() || !pit_floor.is_finite() || ceiling <= pit_floor {
            continue;
        }
        // Each landing's entrance side: the wall its door is drawn in, else the one most of the
        // landings' doors are in, else the shaft's longer side toward the floor's middle.
        let reach = upf;
        let door_of = |s: &Shaft| -> Option<(Side, f64, Handle)> {
            s.doors
                .iter()
                .filter_map(|(h, b)| door_side(&s.rect, s.t, b, reach).map(|(side, u, area)| (side, u, *h, area)))
                .max_by(|a, b| a.3.total_cmp(&b.3))
                .map(|(side, u, h, _)| (side, u, h))
        };
        let drawn: Vec<Option<(Side, f64, Handle)>> = shafts.iter().map(|s| door_of(s)).collect();
        let mut votes: Vec<(Side, usize)> = Vec::new();
        for (side, _, _) in drawn.iter().flatten() {
            match votes.iter_mut().find(|v| v.0 == *side) {
                Some(v) => v.1 += 1,
                None => votes.push((*side, 1)),
            }
        }
        let voted = votes.iter().max_by_key(|v| v.1).map(|v| v.0);
        let fallback = || {
            let walls = hw::level_walls(d, &low.level);
            let mid = Bounds2::from_points(walls.iter().flat_map(|w| [w.b.min, w.b.max])).center();
            let c = low.rect.center();
            let long: [Side; 2] = if low.rect.width() >= low.rect.height() { [Side::S, Side::N] } else { [Side::W, Side::E] };
            long.into_iter().max_by(|a, b| {
                let out = |s: Side| -(Frame::of(&low.rect, s).n).dot(mid - c);
                out(*a).total_cmp(&out(*b))
            })
        };
        let Some(front) = voted.or_else(fallback) else { continue };
        if voted.is_none() && notes.len() < MAX_NOTES {
            notes.push(format!(
                "Elevator {}: no landing door is drawn at the shaft; its entrances face the floor ({} side).",
                low.name,
                front.name()
            ));
        }
        let mut m = Maker { name: low.name.clone(), added: std::collections::BTreeMap::new() };
        // The hoistway-wide frame: the lowest landing's shaft seen from its entrance.
        let f = Frame::of(&low.rect, front);
        let ew = vals.ew.v * upf;
        let eh = vals.eh.v * upf;
        let face = r.frame_face_in.max(0.5) * inch;
        let fit_e = |u: f64, w: f64| if w > ew + 2.0 * face { u.clamp(ew / 2.0 + face, w - ew / 2.0 - face) } else { w / 2.0 };
        let low_door = drawn.first().copied().flatten().filter(|x| x.0 == front);
        // The counterweight: at the rear, or on the side with the room.
        let zone = r.cwt_zone_in.max(4.0) * inch;
        let rear = vals.cwt_rear.v && f.dep > 2.0 * zone;
        let cwt_left = match low_door {
            Some((_, u, _)) => u > f.w / 2.0,
            None => vals.strike.as_ref().is_none_or(|s| s.v == "right"),
        };
        let (car_u, car_dep) = if rear {
            ((0.0, f.w), f.dep - zone)
        } else if cwt_left {
            ((zone.min(f.w / 2.0), f.w), f.dep)
        } else {
            ((0.0, (f.w - zone).max(f.w / 2.0)), f.dep)
        };
        let uc = (car_u.0 + car_u.1) / 2.0;
        let vc = car_dep / 2.0;
        let ue0 = low_door.map_or(uc, |x| fit_e(x.1, f.w));
        // The strike: the side away from the counterweight (the panels stack toward it).
        let strike_right = match &vals.strike {
            Some(s) => s.v == "right",
            None if rear => r.default_strike.trim().eq_ignore_ascii_case("right"),
            None => cwt_left,
        };
        let s = if strike_right { 1.0 } else { -1.0 };
        let strike_from = vals.strike.as_ref().map_or_else(|| r.strike_basis.clone(), Known::says);
        // ── The entrances, one at each landing.
        let mut entrances = 0usize;
        let mut sides: Vec<&'static str> = Vec::new();
        let rating_src = vals.rating.from.clone().unwrap_or_else(|| r.default_rating_basis.clone());
        let size_src = |k: &Known<f64>| k.from.clone().unwrap_or_else(|| r.default_entrance_basis.clone());
        for (i, sh) in shafts.iter().enumerate() {
            let own = drawn.get(i).copied().flatten();
            let side = own.map_or(front, |x| x.0);
            let fl = Frame::of(&sh.rect, side);
            let ue = match own {
                Some((_, u, _)) => fit_e(u, fl.w),
                None if side == front => fit_e(ue0, fl.w),
                None => fl.w / 2.0,
            };
            let floor = elev(&sh.level).unwrap_or(0.0) * upf;
            let t = sh.t.max(inch);
            let doc = vals.ew.doc() && own.is_some();
            let basis = format!(
                "elevator {} entrance at {} ({} side): {:.2} x {:.2} ft clear ({} wide, {} high), label {} ({}); {}{}",
                sh.name,
                sh.level,
                side.name(),
                vals.ew.v,
                vals.eh.v,
                vals.ew.says(),
                vals.eh.says(),
                vals.rating.v,
                vals.rating.says(),
                r.entrance_basis,
                if own.is_some() { "" } else { "; no landing door is drawn here: the entrance stands on the side the others do" }
            );
            let made = status(doc);
            let (o0, o1) = (ue - ew / 2.0, ue + ew / 2.0);
            let ext = r.track_extend_in.max(0.0) * inch;
            let travel = (r.track_factor.max(1.0) - 1.0) * ew;
            let (ta, tb) = (ue + s * (ew / 2.0 + ext), ue - s * (ew / 2.0 + travel + ext));
            let track = (ta.min(tb).max(0.0), ta.max(tb).min(fl.w));
            let ew_src = size_src(&vals.ew);
            let eh_src = size_src(&vals.eh);
            let nums =
                [("clear_width", vals.ew.v, ew_src.as_str(), kind(vals.ew.doc())), ("clear_height", vals.eh.v, eh_src.as_str(), kind(vals.eh.doc()))];
            let texts = [("fire_rating", vals.rating.v.as_str(), rating_src.as_str(), kind(vals.rating.doc()))];
            let sill_d = r.sill_depth_in.max(0.5) * inch;
            let lvl = sh.level.as_str();
            let mut n = 0usize;
            n += usize::from(
                m.add(
                    d,
                    SILL,
                    lvl,
                    &fl.rect(track.0, track.1, 0.0, sill_d),
                    (floor - r.sill_thick_in.max(0.25) * inch, floor),
                    made,
                    &basis,
                    &nums,
                    &[],
                )
                .is_some(),
            );
            let hh = r.header_height_in.max(1.0) * inch;
            n += usize::from(
                m.add(
                    d,
                    HEADER,
                    lvl,
                    &fl.rect(track.0, track.1, 0.0, r.header_depth_in.max(1.0) * inch),
                    (floor + eh, floor + eh + hh),
                    made,
                    &basis,
                    &nums,
                    &[],
                )
                .is_some(),
            );
            let ov = r.panel_overlap_in.max(0.0) * inch;
            let panel = m.add(
                d,
                PANEL,
                lvl,
                &fl.rect(o0 - ov, o1 + ov, 0.0, r.panel_thick_in.max(0.25) * inch),
                (floor, floor + eh),
                made,
                &basis,
                &nums,
                &texts,
            );
            n += usize::from(panel.is_some());
            for (a, b) in [(o0 - face, o0), (o1, o1 + face)] {
                n += usize::from(m.add(d, JAMB, lvl, &fl.rect(a, b, -t, 0.0), (floor, floor + eh), made, &basis, &nums, &texts).is_some());
            }
            n += usize::from(
                m.add(d, HEAD, lvl, &fl.rect(o0 - face, o1 + face, -t, 0.0), (floor + eh, floor + eh + face), made, &basis, &nums, &texts).is_some(),
            );
            if n > 0 {
                entrances += 1;
                sides.push(side.name());
            } else if notes.len() < MAX_NOTES {
                notes.push(format!("Elevator {}: no entrance could be built at {}.", sh.name, sh.level));
            }
            // The wall opened for it.
            let hole = fl.rect(o0 - face, o1 + face, -t - tol, tol);
            let mut hs: Vec<Handle> = hw::level_walls(d, &sh.level).into_iter().filter(|w| w.b.intersects(&hole)).map(|w| w.handle).collect();
            hs.sort_by_key(|h| h.0);
            hs.dedup();
            hs.retain(|h| d.model.get(*h).is_some_and(|e| !super::overrides::hand_made(e)));
            for h in hs {
                if open_wall(d, h, &hole, floor, floor + eh + face, tol, max_t) {
                    walls_opened += 1;
                }
            }
            // A swing door drawn at the landing is the entrance: it goes, kept as the design.
            if let Some((_, _, dh)) = own.filter(|x| x.0 == side)
                && let Some(door) = d.model.get(dh).filter(|e| !super::overrides::hand_made(e)).map(|e| (**e).clone())
            {
                let what = super::bimlook::made_tag(&door, "type")
                    .map(|t| format!("swing door, type {t}"))
                    .or_else(|| super::bimlook::made_name(&door).map(|n| format!("swing door {n}")))
                    .unwrap_or_else(|| "swing door".into());
                let c = super::provenance::Correction {
                    key: "landing_door".into(),
                    design: what,
                    corrected: format!("elevator hoistway entrance {:.2} x {:.2} ft, sliding", vals.ew.v, vals.eh.v),
                    reason: r.door_reason.clone(),
                    rule: r.rule.clone(),
                };
                if let Some(ph) = panel {
                    let _ = super::provenance::correct_element(d, ph, &c);
                }
                d.model.remove(dh);
                doors_replaced += 1;
            }
            // The hall station beside it, on the landing side of the strike jamb.
            let hs = r.hall_station_size_in;
            let (sw, sht) = (hs[0].max(1.0) * inch, hs[1].max(1.0) * inch);
            let cu = ue + s * (ew / 2.0 + face + r.hall_station_from_jamb_in.max(0.0) * inch);
            let cz = floor + r.hall_station_height_in.max(12.0) * inch;
            let buttons = if shafts.len() < 2 {
                "call"
            } else if i == 0 {
                "up"
            } else if i + 1 == shafts.len() {
                "down"
            } else {
                "up, down"
            };
            let hbasis = format!("elevator {} hall station at {}: {}", sh.name, sh.level, r.hall_station_basis);
            m.add(
                d,
                HALL_STATION,
                lvl,
                &fl.rect(cu - sw / 2.0, cu + sw / 2.0, -t - r.hall_station_depth_in.max(0.25) * inch, -t),
                (cz - sht / 2.0, cz + sht / 2.0),
                Made::Inferred,
                &hbasis,
                &[(key::MOUNT_HEIGHT, r.hall_station_height_in / 12.0, r.hall_station_basis.as_str(), SourceKind::Rule)],
                &[("buttons", buttons, "the landings the elevator serves", SourceKind::Computed)],
            );
        }
        // ── The guide rails, full height.
        let rail_len_ft = (ceiling - pit_floor) / upf;
        let travel_ft = top_ft - low_ft;
        let len_src = format!(
            "pit {:.2} ft ({}) + travel {:.2} ft + overhead {:.2} ft ({})",
            st.pit_ft,
            if st.pit_from.is_empty() { "trade practice" } else { st.pit_from.as_str() },
            travel_ft,
            st.overhead_ft,
            if st.overhead_from.is_empty() { "trade practice" } else { st.overhead_from.as_str() }
        );
        let bracket = r.bracket_in.max(0.0) * inch;
        let (crb, crh) = (r.car_rail_base_in.max(1.0) * inch, r.car_rail_height_in.max(1.0) * inch);
        let zone_w = car_u.1 - car_u.0;
        let car_dbg = vals.car_dbg.as_ref().map_or(zone_w - 2.0 * (crh + bracket), |k| k.v * upf);
        let dbg_doc = vals.car_dbg.as_ref().is_some_and(Known::doc);
        if car_dbg + 2.0 * crh > f.w + tol && notes.len() < MAX_NOTES {
            notes.push(format!(
                "Elevator {}: the car's DBG ({:.2} ft) and its rails don't fit the shaft's {:.2} ft: check the shop drawing against the shaft.",
                low.name,
                car_dbg / upf,
                f.w / upf
            ));
        }
        let rbasis = format!(
            "elevator {}: car DBG {:.2} ft ({}); {:.2} ft long ({len_src}); {}",
            low.name,
            car_dbg / upf,
            vals.car_dbg.as_ref().map_or_else(|| "trade practice: the car's room less its rails and brackets".to_string(), Known::says),
            rail_len_ft,
            r.rail_basis
        );
        let lvl = low.level.as_str();
        let z = (pit_floor, ceiling);
        let len_kind = if st.pit_from.is_empty() || st.overhead_from.is_empty() { SourceKind::Rule } else { SourceKind::Computed };
        for (a, b) in [(uc - car_dbg / 2.0 - crh, uc - car_dbg / 2.0), (uc + car_dbg / 2.0, uc + car_dbg / 2.0 + crh)] {
            m.add(
                d,
                RAIL,
                lvl,
                &f.rect(a, b, vc - crb / 2.0, vc + crb / 2.0),
                z,
                status(dbg_doc),
                &rbasis,
                &[("length", rail_len_ft, len_src.as_str(), len_kind), ("dbg", car_dbg / upf, "the car's DBG", kind(dbg_doc))],
                &[("rail_of", "car", "the elevator's guide rails", SourceKind::Rule)],
            );
        }
        let (wrb, wrh) = (r.cwt_rail_base_in.max(1.0) * inch, r.cwt_rail_height_in.max(1.0) * inch);
        let th = r.cwt_thick_in.max(1.0) * inch;
        let room = if rear { f.w } else { f.dep };
        let cwt_dbg = vals.cwt_dbg.as_ref().map_or_else(|| (r.default_cwt_dbg_ft * upf).min(room - 2.0 * (wrh + bracket)).max(upf), |k| k.v * upf);
        let cwt_doc = vals.cwt_dbg.as_ref().is_some_and(Known::doc);
        let cwbasis = format!(
            "elevator {}: counterweight DBG {:.2} ft ({}); {} ({}); {}",
            low.name,
            cwt_dbg / upf,
            vals.cwt_dbg.as_ref().map_or_else(|| "trade practice".to_string(), Known::says),
            if rear { "at the rear".to_string() } else { format!("on the {} side", if cwt_left { "left" } else { "right" }) },
            if vals.cwt_rear.doc() { vals.cwt_rear.says() } else { r.cwt_basis.clone() },
            r.rail_basis
        );
        // Its rails and the weight between them (plan boxes), and its middle.
        let (cw_rails, cw_box, cw_mid) = if rear {
            let vw = f.dep - zone / 2.0;
            (
                [
                    f.rect(uc - cwt_dbg / 2.0 - wrh, uc - cwt_dbg / 2.0, vw - wrb / 2.0, vw + wrb / 2.0),
                    f.rect(uc + cwt_dbg / 2.0, uc + cwt_dbg / 2.0 + wrh, vw - wrb / 2.0, vw + wrb / 2.0),
                ],
                f.rect(uc - cwt_dbg / 2.0, uc + cwt_dbg / 2.0, vw - th / 2.0, vw + th / 2.0),
                (uc, vw),
            )
        } else {
            let uw = if cwt_left { zone / 2.0 } else { f.w - zone / 2.0 };
            (
                [
                    f.rect(uw - wrb / 2.0, uw + wrb / 2.0, vc - cwt_dbg / 2.0 - wrh, vc - cwt_dbg / 2.0),
                    f.rect(uw - wrb / 2.0, uw + wrb / 2.0, vc + cwt_dbg / 2.0, vc + cwt_dbg / 2.0 + wrh),
                ],
                f.rect(uw - th / 2.0, uw + th / 2.0, vc - cwt_dbg / 2.0, vc + cwt_dbg / 2.0),
                (uw, vc),
            )
        };
        for rect in &cw_rails {
            m.add(
                d,
                RAIL,
                lvl,
                rect,
                z,
                status(cwt_doc),
                &cwbasis,
                &[("length", rail_len_ft, len_src.as_str(), len_kind), ("dbg", cwt_dbg / upf, "the counterweight's DBG", kind(cwt_doc))],
                &[("rail_of", "counterweight", "the elevator's guide rails", SourceKind::Rule)],
            );
        }
        // The counterweight at the top of its travel (the car at the lowest landing).
        let ch = r.cwt_height_ft.max(1.0) * upf;
        let top_z = (ceiling - upf / 2.0).min(top_ft * upf + ch).max(pit_floor + ch);
        let cwt_made = if vals.cwt_rear.doc() { Made::Derived } else { Made::Inferred };
        m.add(
            d,
            COUNTERWEIGHT,
            lvl,
            &cw_box,
            (top_z - ch, top_z),
            cwt_made,
            &cwbasis,
            &[("height", ch / upf, r.cwt_basis.as_str(), SourceKind::Rule)],
            &[("position", if rear { "rear" } else { "side" }, &vals.cwt_rear.says(), kind(vals.cwt_rear.doc()))],
        );
        // ── The buffers on the pit floor.
        let bs = r.buffer_size_in.max(2.0) * inch;
        let bh = r.buffer_height_ft.max(0.25) * upf;
        let nb = vals.buffers.v.max(1);
        let bbasis = format!("elevator {}: {} car buffer(s) ({}) and the counterweight's; {}", low.name, nb, vals.buffers.says(), r.buffer_basis);
        let spread = car_dbg.max(bs);
        for k in 0..nb {
            let u = uc - spread / 2.0 + spread * f64::from(k + 1) / f64::from(nb + 1);
            m.add(
                d,
                BUFFER,
                lvl,
                &f.rect(u - bs / 2.0, u + bs / 2.0, vc - bs / 2.0, vc + bs / 2.0),
                (pit_floor, pit_floor + bh),
                status(vals.buffers.doc()),
                &bbasis,
                &[],
                &[("buffer_of", "car", "the elevator's buffers", SourceKind::Rule)],
            );
        }
        m.add(
            d,
            BUFFER,
            lvl,
            &f.rect(cw_mid.0 - bs / 2.0, cw_mid.0 + bs / 2.0, cw_mid.1 - bs / 2.0, cw_mid.1 + bs / 2.0),
            (pit_floor, pit_floor + bh),
            Made::Inferred,
            &bbasis,
            &[],
            &[("buffer_of", "counterweight", "the elevator's buffers", SourceKind::Rule)],
        );
        // ── The pit ladder on the strike side of the lowest entrance.
        let lw = r.ladder_width_in.max(12.0) * inch;
        let lu = (ue0 + s * (ew / 2.0 + face + lw / 2.0 + 2.0 * inch)).clamp(lw / 2.0, (f.w - lw / 2.0).max(lw / 2.0));
        let ltop = low_ft * upf + r.ladder_above_sill_ft.max(0.0) * upf;
        m.add(
            d,
            LADDER,
            lvl,
            &f.rect(lu - lw / 2.0, lu + lw / 2.0, 0.0, r.ladder_standoff_in.max(1.0) * inch),
            (pit_floor, ltop),
            Made::Inferred,
            &format!("elevator {}: {} (strike side: {strike_from})", low.name, r.ladder_basis),
            &[("height", (ltop - pit_floor) / upf, "pit depth + the rise above the sill", SourceKind::Computed)],
            &[],
        );
        // ── The hoist beam across the top.
        let hb = r.hoist_beam_in.max(2.0) * inch;
        let hz = ceiling - r.hoist_beam_below_ceiling_in.max(0.0) * inch;
        m.add(
            d,
            HOIST_BEAM,
            lvl,
            &f.rect(-low.t, f.w + low.t, vc - hb / 2.0, vc + hb / 2.0),
            (hz - hb, hz),
            Made::Inferred,
            &format!("elevator {}: {}", low.name, r.hoist_beam_basis),
            &[("length", (f.w + 2.0 * low.t) / upf, "the shaft's width and its bearing in the walls", SourceKind::Computed)],
            &[],
        );
        if entrances < shafts.len() && notes.len() < MAX_NOTES {
            notes.push(format!("Elevator {}: {} landings, {} entrances built.", low.name, shafts.len(), entrances));
        }
        let count = |p: &str| m.added.get(p).copied().unwrap_or(0);
        report.push(json!({
            "name": low.name, "landings": shafts.len(), "entrances": entrances, "entrance_sides": sides,
            "entrance_ft": [vals.ew.v, vals.eh.v], "entrance_from": [vals.ew.says(), vals.eh.says()],
            "fire_rating": vals.rating.v, "rating_from": vals.rating.says(),
            "rails": count(RAIL), "rail_length_ft": (rail_len_ft * 100.0).round() / 100.0,
            "car_dbg_ft": (car_dbg / upf * 100.0).round() / 100.0, "cwt_dbg_ft": (cwt_dbg / upf * 100.0).round() / 100.0,
            "counterweight": if rear { "rear" } else if cwt_left { "left" } else { "right" },
            "strike": if strike_right { "right" } else { "left" },
            "buffers": count(BUFFER), "ladders": count(LADDER), "hall_stations": count(HALL_STATION), "hoist_beams": count(HOIST_BEAM),
            "parts": m.added.values().sum::<usize>(),
        }));
        for (p, n) in &m.added {
            *total.entry(p).or_default() += n;
        }
    }
    json!({
        "elevators": report.len(), "parts": total.values().sum::<usize>(), "by_part": total,
        "doorsReplaced": doors_replaced, "wallsOpened": walls_opened, "elevator": report, "notes": notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(t: &str) -> ElevatorData {
        let r = hw::rules();
        let mut x = Reading::default();
        hw::read_text(t, "doc", &r, &mut x);
        x.data().unwrap_or_default()
    }

    #[test]
    fn reads_the_entrance_its_label_and_the_rails() {
        let d = read(
            "3'-4\" CLEAR OPENING\nENTRANCE 3'-4\" X 7'-2\"\nLABELS - 1-1/2 HOUR U.L.\nCWT DBG 2'-7\"\nCAR DBG 5'-11\"\nSIDE COUNTERWEIGHT\nRIGHT STRIKE\nCAR BUFFER QTY 1\n",
        );
        assert_eq!(d.entrance_width_ft, Some(40.0 / 12.0), "{d:?}");
        assert_eq!(d.entrance_height_ft, Some(86.0 / 12.0), "{d:?}");
        assert_eq!(d.entrance_rating.as_deref(), Some("1-1/2 hr"), "{d:?}");
        assert_eq!(d.car_dbg_ft, Some(71.0 / 12.0), "{d:?}");
        assert_eq!(d.cwt_dbg_ft, Some(31.0 / 12.0), "{d:?}");
        assert_eq!(d.cwt_position.as_deref(), Some("side"));
        assert_eq!(d.strike.as_deref(), Some("right"));
        assert_eq!(d.car_buffers, Some(1));
        assert!(d.sources.get("car_dbg").is_some_and(|s| s.starts_with("doc")), "{d:?}");
    }

    #[test]
    fn a_rough_opening_or_a_minimum_is_no_entrance_and_minutes_rate_too() {
        let d = read("ROUGH OPENING WIDTH 4'-10\"\nFRAME LABEL 90 MINUTE\nMIN 3'-0\" CLEAR OPENING\n");
        assert_eq!(d.entrance_width_ft, None, "{d:?}");
        assert_eq!(d.entrance_rating.as_deref(), Some("90 min"), "{d:?}");
        // A rating with no door, frame or label word near it is not the entrance's.
        let d = read("2 HOUR SHAFT\n");
        assert_eq!(d.entrance_rating, None);
        // A count written as a length is no count.
        let d = read("CAR BUFFER QTY 2'\n");
        assert_eq!(d.car_buffers, None);
    }

    #[test]
    fn a_frame_sees_the_shaft_from_each_side() {
        let r = Bounds2::new(Vec2::new(0.0, 0.0), Vec2::new(100.0, 60.0));
        for (side, w, dep, left) in [
            (Side::S, 100.0, 60.0, (0.0, 0.0)),
            (Side::N, 100.0, 60.0, (100.0, 60.0)),
            (Side::W, 60.0, 100.0, (0.0, 60.0)),
            (Side::E, 60.0, 100.0, (100.0, 0.0)),
        ] {
            let f = Frame::of(&r, side);
            assert_eq!((f.w, f.dep), (w, dep), "{side:?}");
            let o = f.at(0.0, 0.0);
            assert_eq!((o.x, o.y), left, "{side:?}");
            // The far corner across and in is the box's opposite corner.
            let p = f.at(f.w, f.dep);
            assert!(r.expand(1e-9).contains(p), "{side:?}");
            let (u, v) = f.local(f.at(10.0, 20.0));
            assert!((u - 10.0).abs() < 1e-9 && (v - 20.0).abs() < 1e-9);
        }
        // A door in the south wall (8 thick, outside the box).
        // A door in the south wall (8 thick, outside the box), its leaf swung out 36.
        let door = Bounds2::new(Vec2::new(40.0, -44.0), Vec2::new(76.0, 0.75));
        let (side, u, _) = door_side(&r, 8.0, &door, 12.0).unwrap_or((Side::N, 0.0, 0.0));
        assert_eq!(side, Side::S);
        assert!((u - 58.0).abs() < 1e-9);
        // A door far from the shaft is in none of its walls.
        assert!(door_side(&r, 8.0, &Bounds2::new(Vec2::new(300.0, 300.0), Vec2::new(336.0, 308.0)), 12.0).is_none());
    }

    #[test]
    fn an_entrance_opens_its_wall_beside_and_under_the_head() {
        let mut d = Drawing::default();
        let mut m = wallgen::empty_mesh();
        // A wall along x, 8 thick, 0..120 high, from 0 to 200.
        wallgen::add_box(&mut m, Vec2::new(0.0, 4.0), Vec2::new(200.0, 4.0), 8.0, 0.0, 120.0);
        let Ok(h) = d.add(&Space::Model, Common::default(), EntityKind::Mesh(m)) else { return };
        let hole = Bounds2::new(Vec2::new(80.0, -1.0), Vec2::new(124.0, 9.0));
        assert!(open_wall(&mut d, h, &hole, 0.0, 86.0, 0.25, 24.0));
        let Some(EntityKind::Mesh(m)) = d.model.get(h).map(|e| e.kind.clone()) else { return };
        let ps = hw::pieces(&m);
        // Beside it both ways, and over the head; nothing in the hole.
        assert_eq!(ps.len(), 3, "{ps:?}");
        let hole_mid = Vec2::new(102.0, 4.0);
        assert!(ps.iter().all(|(b, z, _, _)| !b.contains(hole_mid) || z.0 >= 86.0 - 1e-9), "{ps:?}");
        // A hole the wall doesn't cross leaves it.
        let away = Bounds2::new(Vec2::new(80.0, 40.0), Vec2::new(124.0, 50.0));
        assert!(!open_wall(&mut d, h, &away, 0.0, 86.0, 0.25, 24.0));
    }
}
