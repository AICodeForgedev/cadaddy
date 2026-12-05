//! Doors, windows and firestopping as pieces.
//!
//! - Each door: its frame (hollow metal in a steel stud or masonry wall, wood in a wood wall,
//!   unless the hardware schedule names it) and its hardware set (the schedule's set for its
//!   size, its items per door listed), the door's and each window's size and area on the
//!   element (doors and windows are counted as themselves).
//! - Firestopping: a system at each place a pipe, duct, conduit or cable piece passes through a
//!   fire-rated wall (the wall type's rating), and where a riser passes through a floor.

use super::*;
use cadaddy_mepfix::key;

/// Most doors, windows, penetrants and rated walls looked at.
const MAX_OPENINGS: usize = 100_000;
pub(super) const MAX_PENETRANTS: usize = 1_000_000;

/// A door's or window's opening from its mesh: centre, width (its longer plan side), height,
/// bottom, the direction along its wall.
fn opening_of(e: &cadaddy_doc::Entity) -> Option<(Vec2, f64, f64, f64, Vec2)> {
    let (lo, hi) = super::super::fieldview::mesh_box(e)?;
    let (dx, dy) = (hi[0] - lo[0], hi[1] - lo[1]);
    let c = Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    let along = if dx >= dy { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
    Some((c, dx.max(dy), hi[2] - lo[2], lo[2], along))
}

/// How much longer than deep an opening's plan box is before its long side is taken as the line
/// of its wall (a window's frame; a door's box with its leaf standing open is about square).
const LINED_RATIO: f64 = 1.5;
/// The least cosine between an opening's line and a wall's for the wall to run along it (25°).
const PARALLEL_COS: f64 = 0.9;

/// Where an opening stands, to find its wall by: its middle, its line and width (a door's jambs,
/// else its box's long side), and whether that line is known (`lined`).
struct Host {
    at: Vec2,
    along: Vec2,
    width: f64,
    lined: bool,
}

/// An opening's wall (Q6827): the wall whose line it sits on, the nearest across of those, never
/// the first one near it. When the opening's line is known, the wall runs along it and its
/// length reaches the opening: a wall meeting the outside wall at a window's jamb (built through
/// to the outside face, its span over the window's middle) is not the window's wall, so the
/// window is never measured across it (its width the wall's thickness). Otherwise (a door's box
/// with its leaf open), the nearest wall whose length passes its middle within its width.
fn host_wall<'a>(walls: &'a [super::walls::Wall], level: &str, h: &Host) -> Option<&'a super::walls::Wall> {
    walls
        .iter()
        .filter(|w| w.level.eq_ignore_ascii_case(level))
        .filter_map(|w| {
            let s = (h.at - w.o).dot(w.u);
            let across = (h.at - w.o).dot(w.n).abs();
            let fits = if h.lined {
                w.u.dot(h.along).abs() >= PARALLEL_COS && s + h.width / 2.0 >= w.s0 - 1e-6 && s - h.width / 2.0 <= w.s1 + 1e-6 && across <= w.t
            } else {
                s >= w.s0 - 1e-6 && s <= w.s1 + 1e-6 && across < w.t.max(h.width)
            };
            (fits && across.is_finite()).then_some((w, across))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(w, _)| w)
}

/// A size as a door schedule writes it: `3-0 X 7-0`.
fn ft_in(v_ft: f64) -> String {
    let total = (v_ft * 12.0).round() as i64;
    format!("{}-{}", total / 12, total % 12)
}

/// A hardware set's door size (`3-0 X 7-0 X 1 3/4`): width and height, feet.
fn set_size(text: &str) -> Option<(f64, f64)> {
    let u = text.to_ascii_uppercase();
    let mut it = u.split('X').map(str::trim);
    let parse = |s: &str| {
        let (f, i) = s.split_once('-')?;
        Some(f.trim().parse::<f64>().ok()? + i.split_whitespace().next()?.parse::<f64>().ok()? / 12.0)
    };
    Some((parse(it.next()?)?, parse(it.next()?)?))
}

/// The kinds a door hardware piece can be: the rules' `openings.hardware_kinds` name them by
/// these; a name not here is a `hardware_item`.
const HW_KINDS: &[&str] = &[
    "continuous_hinge",
    "pivot",
    "hinge",
    "exit_trim",
    "exit_device",
    "flush_bolt",
    "deadbolt",
    "electric_strike",
    "strike",
    "card_reader",
    "lockset",
    "coordinator",
    "closer",
    "holder",
    "stop",
    "viewer",
    "door_bottom",
    "gasketing",
    "guard",
    "threshold",
    "silencer",
    "kick_plate",
    "push_pull",
    "astragal",
    "hardware_item",
];

/// A leaf's thickness, inches (where a piece sits on a face).
const LEAF_IN: f64 = 1.75;

/// A kind of door hardware the rules know, and where trade practice puts it on the door.
#[derive(Clone, Debug)]
pub(super) struct HwKind {
    pub kind: &'static str,
    /// How it is placed (`hinges`, `latch`, `head`, `behind_swing`, …).
    pub place: String,
    /// Its centre's height above the floor, inches.
    pub z_in: Option<f64>,
    /// From the leaf's latch edge, inches.
    pub backset_in: f64,
    /// Along the leaf, across it, high, inches (0: the opening's).
    pub size_in: [f64; 3],
    /// The words a mounting-height list's entry uses for it (`KNOBS/LEVERS` for a lever):
    /// that entry's height is its height.
    pub note_words: Vec<String>,
}

/// The kind of a hardware schedule item: the first of the rules' kinds whose words its item type
/// names (else the whole row's words).
pub(super) fn hardware_kind(r: &Rules, ty: &str, row: &str) -> Option<HwKind> {
    let kinds = r.list("openings.hardware_kinds");
    for text in [ty, row] {
        let u = text.to_ascii_uppercase();
        if u.trim().is_empty() {
            continue;
        }
        for k in kinds.iter().take(64) {
            let words = k.get("words").and_then(Value::as_array).cloned().unwrap_or_default();
            let hit = words.iter().filter_map(Value::as_str).take(64).any(|w| !w.trim().is_empty() && u.contains(&w.to_ascii_uppercase()));
            if !hit {
                continue;
            }
            let name = k.get(key::KIND).and_then(Value::as_str).unwrap_or_default();
            let kind = HW_KINDS.iter().copied().find(|x| x.eq_ignore_ascii_case(name.trim())).unwrap_or("hardware_item");
            let num = |key: &str| k.get(key).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0 && *v <= 240.0);
            let size: Vec<f64> = k
                .get("size_in")
                .and_then(Value::as_array)
                .map(|a| a.iter().take(3).map(|v| v.as_f64().filter(|x| x.is_finite() && *x >= 0.0 && *x <= 240.0).unwrap_or(0.0)).collect())
                .unwrap_or_default();
            return Some(HwKind {
                kind,
                place: k.get("place").and_then(Value::as_str).unwrap_or("latch").to_string(),
                z_in: num("z_in"),
                backset_in: num("backset_in").unwrap_or(2.75),
                size_in: [size.first().copied().unwrap_or(0.0), size.get(1).copied().unwrap_or(0.0), size.get(2).copied().unwrap_or(0.0)],
                note_words: k
                    .get("note_words")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().take(32).filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
            });
        }
    }
    None
}

/// The mounting height the set's notes give an item of kind `hk` (`item`: its type and model):
/// its centre's height above the floor, inches, and what says so. The entry is a door hardware
/// list's (`DOOR HARDWARE: KNOBS/ LEVERS`, `mountlist`) naming one of the kind's note words; of
/// several (`PUSH PLATES`, `PULL HANDLES` for a push/pull), the one whose word the item's own
/// words use (a door pull: `PULL`). A height measured to the item's top or bottom is moved to its
/// centre by its height. None when no note names it.
fn noted_height(hk: &HwKind, item: &str, notes: &[cadaddy_walk3d::MountNote]) -> Option<(f64, String)> {
    use super::super::mountlist::{Datum, names_words, topics};
    if hk.note_words.is_empty() {
        return None;
    }
    let own = |n: &cadaddy_walk3d::MountNote| n.subject.split_once(':').map_or(n.subject.clone(), |(_, b)| b.to_string());
    let named: Vec<&cadaddy_walk3d::MountNote> = notes
        .iter()
        .take(super::super::mountlist::MAX_ENTRIES)
        .filter(|n| n.inches.or(n.ada_inches).is_some_and(|h| h.is_finite() && h > 0.0 && h <= 120.0))
        .filter(|n| topics(&n.subject).contains("door_hardware") && names_words(&own(n), &hk.note_words))
        .collect();
    let n = named.iter().find(|n| hk.note_words.iter().any(|w| names_words(&own(n), &[w]) && names_words(item, &[w]))).or(named.first())?;
    let h = n.inches.or(n.ada_inches)?;
    let datum = Datum::parse(&n.datum);
    let half = hk.size_in[2].max(0.0) / 2.0;
    let centre = match datum {
        Datum::Top => h - half,
        Datum::Bottom => h + half,
        Datum::Centre => h,
    };
    let said = format!("{} in to its {} (sheet {}: {})", num_text(h), datum.name(), n.sheet, n.text.chars().take(120).collect::<String>());
    Some((centre.max(0.0), said))
}

/// A door's leaf as hardware is placed on it: the hinge end and the latch end of the shut leaf on
/// the wall line, the way it swings, its bottom and height, the wall's thickness (sheet units).
struct Leaf {
    hinge: Vec2,
    latch: Vec2,
    /// From the hinge end toward the latch end.
    inward: Vec2,
    /// The side it swings to.
    swing: Vec2,
    width: f64,
    bottom: f64,
    height: f64,
    t: f64,
    /// Sheet units per inch.
    k: f64,
}

/// The boxes of the `n` pieces of one item of kind `hk` on the leaf (`n` past one stacks or
/// spreads them the way the kind's place does).
fn hardware_blocks(lf: &Leaf, hk: &HwKind, r: &Rules, n: usize) -> Vec<Vec<Block>> {
    let k = lf.k;
    let [sa, sx, sz] = hk.size_in;
    let top = lf.bottom + lf.height;
    let at_z = |z_in: f64| lf.bottom + z_in * k;
    // Proud of a face: on the swing side (`1.0`) or the other (`-1.0`).
    let face = |side: f64, across: f64| lf.swing * (side * (LEAF_IN / 2.0 + across / 2.0) * k);
    let mut out = Vec::new();
    for i in 0..n {
        let fi = i as f64;
        let b = match hk.place.as_str() {
            "hinges" => {
                let hs = r.num("openings.hinge_size_in", 4.5).clamp(1.0, 12.0) * k;
                let hi = top - r.num("openings.hinge_top_in", 5.0).clamp(0.0, 48.0) * k - hs / 2.0;
                let lo = lf.bottom + r.num("openings.hinge_bottom_in", 10.0).clamp(0.0, 48.0) * k + hs / 2.0;
                let zc = if n <= 1 || hi <= lo { hi } else { hi - (hi - lo) * fi / (n - 1) as f64 };
                vec![Block::new(lf.hinge, lf.hinge + lf.inward * k, 2.0 * k, zc - hs / 2.0, zc + hs / 2.0)]
            }
            "hinge_edge" => vec![Block::new(lf.hinge, lf.hinge + lf.inward * k, 2.0 * k, lf.bottom + 0.5 * k, top - 0.5 * k)],
            "across" => {
                let z = at_z(hk.z_in.unwrap_or(38.0)) + fi * (sz + 1.0) * k;
                let o = face(-1.0, sx);
                vec![Block::new(
                    lf.hinge + lf.inward * (3.0 * k) + o,
                    lf.latch - lf.inward * (2.0 * k) + o,
                    sx.max(0.5) * k,
                    z - sz * k / 2.0,
                    z + sz * k / 2.0,
                )]
            }
            "head" => {
                let o = face(1.0, sx);
                let a = lf.hinge + lf.inward * (2.0 * k) + o;
                let len = if sa > 0.0 { (sa * k).min(lf.width - 3.0 * k) } else { lf.width - 3.0 * k };
                let z1 = top - (1.0 + fi * (sz + 0.5)) * k;
                vec![Block::new(a, a + lf.inward * len.max(k), sx.max(0.5) * k, z1 - sz.max(0.5) * k, z1)]
            }
            "behind_swing" => {
                let p = lf.hinge + lf.swing * (lf.width - 2.0 * k) + lf.inward * (fi * (sa + 1.0) * k);
                let z0 = at_z((hk.z_in.unwrap_or(2.0) - sz / 2.0).max(0.0));
                vec![Block::new(
                    p - lf.inward * (sa.max(0.5) * k / 2.0),
                    p + lf.inward * (sa.max(0.5) * k / 2.0),
                    sx.max(0.5) * k,
                    z0,
                    z0 + sz.max(0.5) * k,
                )]
            }
            "leaf" => {
                let p = lf.hinge + lf.inward * (lf.width / 2.0);
                let z = at_z(hk.z_in.unwrap_or(58.0)) - fi * (sz + 1.0) * k;
                vec![Block::new(
                    p - lf.inward * (sa.max(0.5) * k / 2.0),
                    p + lf.inward * (sa.max(0.5) * k / 2.0),
                    sx.max(0.5) * k,
                    z - sz.max(0.5) * k / 2.0,
                    z + sz.max(0.5) * k / 2.0,
                )]
            }
            "perimeter" => {
                let s = (0.5 + fi * 0.25) * k;
                vec![
                    Block::new(lf.hinge, lf.hinge + lf.inward * s, LEAF_IN * k, lf.bottom, top),
                    Block::new(lf.latch - lf.inward * s, lf.latch, LEAF_IN * k, lf.bottom, top),
                    Block::new(lf.hinge, lf.latch, LEAF_IN * k, top - s, top),
                ]
            }
            "bottom" => {
                let z0 = at_z(hk.z_in.unwrap_or(0.0)) + fi * sz.max(0.5) * k;
                let o = if hk.z_in.is_some() { face(-1.0, sx) } else { Vec2::new(0.0, 0.0) };
                vec![Block::new(lf.hinge + lf.inward * k + o, lf.latch - lf.inward * k + o, sx.max(0.25) * k, z0, z0 + sz.max(0.25) * k)]
            }
            "threshold" => vec![Block::new(lf.hinge, lf.latch, lf.t.max(sx * k), lf.bottom, lf.bottom + sz.max(0.25) * k)],
            "frame_latch" => {
                let p = lf.latch + lf.inward * (0.5 * k);
                let z = match hk.z_in {
                    Some(z) if n <= 1 => at_z(z),
                    _ => lf.bottom + lf.height * (fi + 1.0) / (n as f64 + 1.0),
                };
                let h = sz.max(0.5) * k;
                vec![Block::new(
                    p - lf.inward * (sa.max(0.5) * k / 2.0),
                    p + lf.inward * (sa.max(0.5) * k / 2.0),
                    sx.max(0.5) * k,
                    z - h / 2.0,
                    z + h / 2.0,
                )]
            }
            "meeting_edge" => {
                let (z0, z1) = if sz <= 0.0 {
                    (lf.bottom, top)
                } else if i % 2 == 0 {
                    (top - sz * k, top)
                } else {
                    (lf.bottom, lf.bottom + sz * k)
                };
                vec![Block::new(lf.latch - lf.inward * (sa.max(0.5) * k), lf.latch, sx.max(0.5) * k, z0, z1)]
            }
            "wall_latch" => {
                let p = lf.latch + lf.inward * ((6.0 + sa / 2.0) * k) - lf.swing * (lf.t / 2.0 + sx * k / 2.0);
                let z = at_z(hk.z_in.unwrap_or(42.0)) + fi * (sz + 1.0) * k;
                vec![Block::new(
                    p - lf.inward * (sa.max(0.5) * k / 2.0),
                    p + lf.inward * (sa.max(0.5) * k / 2.0),
                    sx.max(0.5) * k,
                    z - sz.max(0.5) * k / 2.0,
                    z + sz.max(0.5) * k / 2.0,
                )]
            }
            // `latch` and any other: on the leaf by its latch edge.
            _ => {
                let p = lf.latch - lf.inward * (hk.backset_in * k);
                let z = at_z(hk.z_in.unwrap_or(38.0)) + fi * (sz.max(0.5) + 1.0) * k;
                vec![Block::new(
                    p - lf.inward * (sa.max(0.5) * k / 2.0),
                    p + lf.inward * (sa.max(0.5) * k / 2.0),
                    sx.max(0.5) * k,
                    z - sz.max(0.5) * k / 2.0,
                    z + sz.max(0.5) * k / 2.0,
                )]
            }
        };
        out.push(b);
    }
    out
}

/// A door's hand (`LH`/`RH`) from its swing: seen from the side it swings away from, hinges on
/// the left are left-handed.
fn hand_of(lf: &Leaf) -> &'static str {
    let right = Vec2::new(lf.swing.y, -lf.swing.x);
    if (lf.hinge - lf.latch).dot(right) < 0.0 { "LH" } else { "RH" }
}

pub(super) fn lay_out(d: &mut Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let upf = ctx.upf;
    let k = upf / 12.0;
    if want("openings") {
        doors_and_windows(d, sp, r, ctx, batch, upf, k);
    }
    if want("firestopping") {
        firestops(d, sp, r, ctx, batch, upf, k);
    }
}

#[allow(clippy::too_many_arguments)]
fn doors_and_windows(d: &mut Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, upf: f64, k: f64) {
    // The walls by level, to know a door's wall and so its frame.
    let walls: Vec<super::walls::Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| super::walls::read_wall(e))
        .take(200_000)
        .collect();
    let sets: Vec<(&Fact, Option<(f64, f64)>)> = r.facts_of("openings.hardware_set").map(|f| (f, set_size(&f.quote))).collect();
    // Each set's openings left to hand out.
    let mut left: Vec<f64> = sets.iter().map(|(f, _)| f.number.unwrap_or(0.0)).collect();
    let mut updates: Vec<(Handle, Vec<(&'static str, String, Source)>)> = Vec::new();
    let mut hw = HwTally::default();
    let els: Vec<(Handle, String, String)> = d
        .model
        .iter()
        .filter_map(|e| {
            let part = super::super::wallgen::made_as(e)?;
            matches!(part.as_str(), "door" | "window").then(|| (e.handle, part, super::super::bspec::made_level(e).unwrap_or_default()))
        })
        .take(MAX_OPENINGS)
        .collect();
    for (h, part, level) in els {
        let Some(e) = d.model.get(h) else { continue };
        let Some((c0, width0, height, bottom, along0)) = opening_of(e) else { continue };
        // A built door's jambs on its wall's line (its box also holds the leaf standing open; the
        // jambs are on its level's plan, the walls where the build moved them).
        let jambs = super::super::wallgen::door_opening(e).filter(|[a, b]| part == "door" && a.dist(*b) > 1e-6);
        let host = match (jambs, super::super::wallgen::opening_plan_width(e)) {
            (Some([a, b]), _) => Host {
                at: Vec2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0) + super::super::bspec::stacked_by(e),
                along: (b - a) * (1.0 / a.dist(b)),
                width: a.dist(b),
                lined: true,
            },
            // Else its frame's line: the long side of the smallest rectangle round it.
            (None, Some((w, depth, along))) => Host { at: c0, along, width: w, lined: w >= LINED_RATIO * depth },
            (None, None) => Host { at: c0, along: along0, width: width0, lined: false },
        };
        // Its wall: the one whose line it sits on; its width along that wall (an open leaf
        // stands out across it).
        let wall = host_wall(&walls, &level, &host);
        let (c, width, along) = match (wall, &e.kind) {
            (Some(w), EntityKind::Mesh(m)) => {
                // The frame and leaf in the wall's thickness: their extent along it.
                let inside: Vec<f64> = m
                    .vertices
                    .iter()
                    .filter(|v| (Vec2::new(v.x, v.y) - w.o).dot(w.n).abs() <= w.t)
                    .map(|v| (Vec2::new(v.x, v.y) - w.o).dot(w.u))
                    .collect();
                let (a, b) = inside.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(*s), hi.max(*s)));
                if b > a {
                    let mid = (a + b) / 2.0;
                    (w.o + w.u * mid + w.n * (c0 - w.o).dot(w.n), b - a, w.u)
                } else {
                    (c0, host.width, host.along)
                }
            }
            _ => (c0, host.width, host.along),
        };
        // A built door's opening (its jambs on the wall's line) is where its frame and leaf are:
        // its mesh's box also holds the leaf standing open across the wall.
        // Its opening and swing are recorded on its level's plan: a stacked level's door has moved
        // by the stacking move it records (Q6835: laid again after the build, an upper storey's
        // hardware stood on the unstacked plan, far off its door).
        let moved = super::super::bspec::stacked_by(e);
        let moved = if moved.is_finite() { moved } else { Vec2::ZERO };
        let (c, width, along) = match jambs.map(|ps| ps.map(|p| p + moved)) {
            Some([a, b]) => (Vec2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0), a.dist(b), (b - a) * (1.0 / a.dist(b))),
            None => (c, width, along),
        };
        let (wf, hf) = (width / upf, height / upf);
        let size = format!("{} x {}", ft_in(wf), ft_in(hf));
        let room = ctx.room_at(&level, c).map(Ctx::room_label).unwrap_or_default();
        let mut props: Vec<(&'static str, String, Source)> = vec![
            ("size", size.clone(), Source::computed()),
            ("area_sf", num_text(wf * hf), Source::computed()),
            ("width_ft", num_text(wf), Source::computed()),
            ("height_ft", num_text(hf), Source::computed()),
        ];
        if part == "window" {
            props.push(("item", r.text("openings.window_item"), r.source("openings.window_item")));
            updates.push((h, props));
            continue;
        }
        let wt = wall.and_then(|w| sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(&w.wall_type)));
        let wood_wall = wt.and_then(|t| t.assembly.as_ref()).is_some_and(|a| {
            a.layers.iter().filter(|l| l.category == "framing").any(|l| {
                let u = l.material.to_ascii_uppercase();
                r.words("framing.wood_words").iter().any(|w| u.contains(w.as_str()))
                    && !r.words("framing.steel_words").iter().any(|w| u.contains(w.as_str()))
            })
        });
        // Its hardware set: the door list's for its number (or its mark or type, as a
        // specification's set lists a typical door); else the set its door schedule row names;
        // else one of a hardware schedule's of its size with openings left, else the first with
        // openings left; else none (a trade-practice set, below).
        let store = props::read(&e.common.xdata);
        let own = |key: &str| {
            store.get(key).filter(|p| p.source.kind != SourceKind::Computed).map(Prop::text).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
        };
        let number = store.get("number").map(Prop::text).unwrap_or_default();
        let marks: Vec<String> =
            [Some(number.trim().to_string()), super::super::bimlook::made_tag(e, "mark").map(|m| m.trim().to_string()), own("type")]
                .into_iter()
                .flatten()
                .filter(|m| !m.is_empty())
                .collect();
        let fits = |sz: &Option<(f64, f64)>| sz.is_some_and(|(w, hh)| (w - wf).abs() < 0.35 && (hh - hf).abs() < 0.6);
        // A set by its id: its group of the door's size, else its first; an id the door schedule
        // writes short (`2`) is the set its specification numbers `2.1`.
        let set_by_id = |set: &str| {
            let exact = |f: &Fact| f.scope.split('|').next().is_some_and(|id| id.eq_ignore_ascii_case(set));
            let under =
                |f: &Fact| f.scope.split('|').next().is_some_and(|id| id.to_ascii_uppercase().starts_with(&format!("{}.", set.to_ascii_uppercase())));
            let find_by = |of_set: &dyn Fn(&Fact) -> bool| {
                sets.iter()
                    .enumerate()
                    .find(|(_, (f, sz))| of_set(f) && fits(sz))
                    .or_else(|| sets.iter().enumerate().find(|(_, (f, _))| of_set(f)))
                    .map(|(i, x)| (i, x.0))
            };
            find_by(&exact).or_else(|| find_by(&under))
        };
        let listed = marks
            .iter()
            .find_map(|m| r.facts_of("openings.door_set").find(|f| f.scope.eq_ignore_ascii_case(m)))
            .and_then(|f| f.value.rsplit("set ").next().map(str::to_string))
            .and_then(|set| set_by_id(&set));
        let scheduled = if listed.is_none() { own("hardware_set").and_then(|set| set_by_id(&set)) } else { None };
        let by_list = listed.is_some();
        let by_schedule = scheduled.is_some();
        // A set that lists its doors (a specification's) is theirs alone.
        let free = |f: &Fact| !f.scope.ends_with('|');
        let pick = listed.or(scheduled).or_else(|| {
            sets.iter()
                .enumerate()
                .filter(|(i, (f, _))| free(f) && left.get(*i).is_some_and(|n| *n >= 1.0))
                .find(|(_, (_, sz))| fits(sz))
                .or_else(|| sets.iter().enumerate().find(|(i, (f, _))| free(f) && left.get(*i).is_some_and(|n| *n >= 1.0)))
                .map(|(i, x)| (i, x.0))
        });
        if let Some((i, _)) = pick
            && let Some(n) = left.get_mut(i)
        {
            *n -= 1.0;
        }
        // The set's door and frame (`… WOOD DOOR X HM FRAME`): the part that names a frame.
        let named_frame = pick
            .map(|(_, f)| f.quote.to_ascii_uppercase())
            .and_then(|q| q.split(" X ").find(|x| x.contains("FRAME")).map(|x| x.split_whitespace().take(4).collect::<Vec<_>>().join(" ")));
        let (frame, f_src) = match named_frame {
            Some(fr) => (fr.to_ascii_lowercase(), pick.map_or_else(|| r.source("openings.frame_source"), |(_, f)| f.source_of())),
            None => (if wood_wall { r.text("openings.frame_wood") } else { r.text("openings.frame_steel") }, r.source("openings.frame_steel")),
        };
        let t = wall.map_or(6.0 * k, |w| w.t);
        let mut fp = Piece::new("openings", "frame", frame.clone(), &level, f_src);
        fp.host = Some(h);
        fp.room = room.clone();
        fp.size = size.clone();
        fp.length_ft = 2.0 * hf + wf;
        let fw = 2.0 * k;
        let half = along * (width / 2.0);
        fp.blocks.push(Block::new(c - half, c - half + along * fw, t + 1.5 * k, bottom, bottom + height));
        fp.blocks.push(Block::new(c + half - along * fw, c + half, t + 1.5 * k, bottom, bottom + height));
        fp.blocks.push(Block::new(c - half, c + half, t + 1.5 * k, bottom + height - fw, bottom + height));
        let fi = batch.push(fp);
        // A door the documents give no set: the set trade practice hangs on any door, inferred,
        // and asked about (Q6835).
        let practice = pick.is_none();
        let practice_basis = r.source_text("openings.practice_set");
        let (item, h_src, set_id) = match pick {
            Some((_, f)) => {
                let id = f.scope.split('|').next().unwrap_or_default().to_string();
                (format!("{} {id}", r.text("openings.hardware_item")), f.source_of(), id)
            }
            None => (
                format!("{} ({})", r.text("openings.hardware_item"), r.text("openings.practice_set_name")),
                Source::from_doc(SourceKind::Rule, &practice_basis),
                String::new(),
            ),
        };
        let mut hp = Piece::new("openings", "hardware_set", item, &level, h_src);
        hp.host = Some(h);
        hp.room = room.clone();
        hp.size = size.clone();
        if !set_id.is_empty() {
            hp = hp.computed("set", set_id.clone()).computed(
                "assigned",
                if by_list {
                    "the hardware schedule's door list, by the door's number or mark"
                } else if by_schedule {
                    "the set the door schedule's row names for this door"
                } else {
                    "by the door's size among the schedule's sets (the door has no number in the door list)"
                },
            );
        } else {
            hp = hp.computed("assigned", r.text("openings.practice_set_question"));
            hp.inferred = Some(practice_basis.clone());
        }
        let lever = c + half * 0.8;
        hp.blocks.push(Block::new(lever - along * (1.0 * k), lever + along * (1.0 * k), t + 3.0 * k, bottom + 36.0 * k, bottom + 40.0 * k));
        let hi = batch.push(hp);
        batch.link(fi, hi);
        hw.doors += 1;
        if by_list {
            hw.by_list += 1;
        } else if by_schedule {
            hw.by_schedule += 1;
        } else if practice {
            hw.practice += 1;
            if hw.practice_doors.len() < 40 && !number.trim().is_empty() {
                hw.practice_doors.push(number.trim().to_string());
            }
        } else {
            hw.by_size += 1;
        }
        // The set's items (the trade-practice set's for a door with none), each its own piece on
        // the door, as many as the schedule lists for one door, where trade practice puts it,
        // sided by the door's swing.
        let items: Vec<(super::docs::HwItem, Source)> = if practice {
            practice_items(r, hf * 12.0).into_iter().map(|it| (it, Source::from_doc(SourceKind::Rule, &practice_basis))).collect()
        } else {
            r.facts_of("openings.hardware_item")
                .filter(|f| f.scope.split('|').next().is_some_and(|x| x.eq_ignore_ascii_case(&set_id)))
                .take(200)
                .filter_map(|f| super::docs::HwItem::of(f).map(|it| (it, f.source_of())))
                .collect()
        };
        if !items.is_empty() {
            let swing = super::super::wallgen::door_swing(e).map(|ps| ps.map(|p| p + moved));
            let hs = swing.map_or(-1.0, |[a, _, _]| if (a - c).dot(along) < 0.0 { -1.0 } else { 1.0 });
            let perp = Vec2::new(-along.y, along.x);
            let ns = swing.map_or(1.0, |[a, b, _]| if (b - a).dot(perp) < 0.0 { -1.0 } else { 1.0 });
            let hinge = c + along * (hs * width / 2.0);
            let inward = along * -hs;
            let lf = Leaf { hinge, latch: hinge + inward * width, inward, swing: perp * ns, width, bottom, height, t, k };
            let hand = if swing.is_some() {
                format!("{} (the door's drawn swing)", hand_of(&lf))
            } else {
                "not drawn: hinges taken at the opening's first end, swinging to its left; check the door's hand".to_string()
            };
            if swing.is_some() {
                props.push(("hand", hand_of(&lf).to_string(), Source::computed()));
            }
            let pairs = r.words("openings.hardware_pair_units");
            let most = r.num("openings.hardware_most_per_door", 24.0).clamp(1.0, 200.0) as usize;
            let place_src = r.source_text("openings.hardware_kinds");
            let set_name = if practice { r.text("openings.practice_set_name") } else { set_id.clone() };
            for (it, src) in items {
                let hk = hardware_kind(r, &it.ty, &format!("{} {}", it.ty, it.model)).unwrap_or(HwKind {
                    kind: "hardware_item",
                    place: "latch".into(),
                    z_in: Some(42.0),
                    backset_in: 6.0,
                    size_in: [1.0, 1.0, 1.0],
                    note_words: Vec::new(),
                });
                // Its height: the one the set's notes give its kind, else the kind's default.
                let mut hk = hk;
                let item_words = format!("{} {}", it.ty, it.model);
                let mount = match noted_height(&hk, &item_words, &sp.mount_notes) {
                    Some((z, said)) => {
                        hk.z_in = Some(z);
                        hw.noted += 1;
                        Some(said)
                    }
                    None => hk.z_in.filter(|_| !hk.note_words.is_empty()).map(|z| {
                        hw.defaulted += 1;
                        format!(
                            "{} in to its centre (default: trade practice, rules openings.hardware_kinds; no note of the set gives one)",
                            num_text(z)
                        )
                    }),
                };
                let per = if pairs.contains(&it.uom.to_ascii_uppercase()) { 2.0 } else { 1.0 };
                let units = (it.qty * per).round().clamp(0.0, 10_000.0) as usize;
                if units == 0 {
                    continue;
                }
                // Past the most laid out one by one: one piece standing for all of them.
                let (pieces, each) = if units > most { (1, units as f64) } else { (units, 0.0) };
                let item = if it.model.is_empty() { it.ty.clone() } else { format!("{} {}", it.ty, it.model).trim().to_string() };
                let basis = if hk.place == "hinges" { r.source_text("openings.hinge_source") } else { place_src.clone() };
                for blocks in hardware_blocks(&lf, &hk, r, pieces) {
                    let mut p = Piece::new("openings", hk.kind, item.clone(), &level, src.clone())
                        .computed("set", set_name.clone())
                        .computed("qty_per_door", num_text(it.qty))
                        .computed("position", basis.clone())
                        .computed("hand", hand.clone())
                        .computed("family", DOOR_HARDWARE_FAMILY);
                    if let Some(m) = &mount {
                        p = p.computed(key::MOUNT_HEIGHT, m.clone());
                    }
                    for (key, v) in [("model", &it.model), ("finish", &it.finish), ("manufacturer", &it.mfr), ("unit", &it.uom)] {
                        if !v.is_empty() {
                            p = p.with(key, v.clone(), src.clone());
                        }
                    }
                    p.ty = it.ty.clone();
                    p.host = Some(h);
                    p.room = room.clone();
                    p.qty = each;
                    p.blocks = blocks;
                    if practice {
                        p.inferred = Some(practice_basis.clone());
                        hw.practice_items += 1;
                    } else {
                        hw.items += 1;
                    }
                    let pi = batch.push(p);
                    batch.link(hi, pi);
                    if let Some(p) = batch.pieces.get_mut(pi) {
                        p.touches.push(h);
                    }
                }
            }
        }
        if let Some(p) = batch.pieces.get_mut(fi) {
            p.touches.push(h);
        }
        if let Some(w) = wall
            && let Some(p) = batch.pieces.get_mut(fi)
        {
            p.touches.push(w.handle);
        }
        if !set_id.is_empty() {
            props.push(("hardware_set", set_id, Source::computed()));
        }
        props.push(("frame", frame, Source::computed()));
        updates.push((h, props));
    }
    for (h, props) in updates {
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            for (key, v, src) in props {
                // A person's edit stays.
                if ps.get(key).is_some_and(|p| p.source.kind == SourceKind::User) {
                    continue;
                }
                ps.set(key, Prop::new(v, src));
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    let unused: f64 = left.iter().sum();
    if unused >= 1.0 {
        batch.notes.push(format!("{unused} openings of the hardware schedule's sets have no door in the model"));
    }
    if hw.practice > 0 {
        let some = if hw.practice_doors.is_empty() { String::new() } else { format!(" (doors {})", hw.practice_doors.join(", ")) };
        batch.notes.push(format!(
            "RFI: {} door(s){some} have no hardware set the documents read give them; each took the trade-practice set ({}), inferred: confirm their sets",
            hw.practice,
            r.source_text("openings.practice_set")
        ));
    }
    if hw.doors > 0 {
        batch.checks.insert("doorHardware".into(), hw.json(sets.len()));
    }
}

/// The family a door hardware item is placed by hand under (`element.add`, elementadd.json):
/// each laid item says it, so the element finder takes them as one kind (Q6835).
pub(crate) const DOOR_HARDWARE_FAMILY: &str = "door_hardware";

/// How the doors got their hardware, for the build's report.
#[derive(Default)]
struct HwTally {
    doors: usize,
    by_list: usize,
    by_schedule: usize,
    by_size: usize,
    practice: usize,
    practice_doors: Vec<String>,
    items: usize,
    practice_items: usize,
    /// Items whose height a note of the set gave, and those left at the default.
    noted: usize,
    defaulted: usize,
}

impl HwTally {
    fn json(&self, sets: usize) -> Value {
        json!({
            "doors": self.doors, "sets_read": sets,
            "set_by_door_list": self.by_list, "set_by_door_schedule": self.by_schedule, "set_by_size": self.by_size,
            "trade_practice_set": self.practice, "items_from_sets": self.items, "items_trade_practice": self.practice_items,
            "height_from_notes": self.noted, "height_default": self.defaulted,
        })
    }
}

/// The trade-practice set a door with no set takes (rules data `openings.practice_set`): each
/// item with its quantity, hinges by the leaf's height (`height_in`).
fn practice_items(r: &Rules, height_in: f64) -> Vec<super::docs::HwItem> {
    let mut out = Vec::new();
    for v in r.list("openings.practice_set").iter().take(40) {
        let Some(ty) = v.get("item").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let n = |key: &str| v.get(key).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0 && *x <= 100.0);
        let qty = match n("per_height_in") {
            Some(per) if height_in.is_finite() && height_in > 0.0 => (height_in / per).ceil().clamp(n("min").unwrap_or(1.0), 20.0),
            _ => n("qty").unwrap_or(1.0),
        };
        out.push(super::docs::HwItem { qty, uom: "EA".into(), ty: ty.chars().take(60).collect(), ..Default::default() });
    }
    out
}

/// A piece of a run as a segment: its two ends (a stick's stored ends where they lie in its
/// body, else its body's long axis), its size and what it is. A body moved without its stored
/// ends (an edit that moves the mesh only) is where the piece is (Q6815: its firestops were laid
/// at the ends it had left).
fn penetrant(e: &cadaddy_doc::Entity) -> Option<(Vec3, Vec3, String, String)> {
    let ps = props::read(&e.common.xdata);
    let size = super::super::bimlook::made_tag(e, "size").unwrap_or_default().to_string();
    let kind = super::super::bimlook::made_tag(e, key::KIND).unwrap_or("pipe").to_string();
    let body = super::super::fieldview::mesh_box(e).filter(|(lo, hi)| lo.iter().chain(hi.iter()).all(|v| v.is_finite()));
    if let Some((a, b)) = super::super::mepatoms::build::stick_ends(&ps) {
        let Some((lo, hi)) = body else { return Some((a, b, size, kind)) };
        // Within the body by its thickness (its second-largest side).
        let mut sides = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        sides.sort_by(f64::total_cmp);
        let within = sides[1].max(1e-6);
        let inside = |p: Vec3| [p.x, p.y, p.z].iter().zip(lo.iter().zip(hi.iter())).all(|(v, (l, h))| *v >= l - within && *v <= h + within);
        if inside(a) && inside(b) {
            return Some((a, b, size, kind));
        }
    }
    let (lo, hi) = body?;
    let d = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let (a, b) = if d[2] >= d[0] && d[2] >= d[1] {
        (Vec3::new(c[0], c[1], lo[2]), Vec3::new(c[0], c[1], hi[2]))
    } else if d[0] >= d[1] {
        (Vec3::new(lo[0], c[1], c[2]), Vec3::new(hi[0], c[1], c[2]))
    } else {
        (Vec3::new(c[0], lo[1], c[2]), Vec3::new(c[0], hi[1], c[2]))
    };
    Some((a, b, size, kind))
}

/// A floor firestop's type until the floor's rating is read ([`super::details`] rates it as its
/// assembly).
pub(super) const FLOOR_NOT_READ: &str = "floor (its rating not read)";

/// A fire-rated wall as built, and its rating.
pub(super) type Rated = (super::walls::Wall, String);
/// A penetrant: its element, level, ends, size and kind.
pub(super) type Pen = (Handle, String, Vec3, Vec3, String, String);

/// A built wall whose type has a fire rating, with it.
pub(super) fn rated_wall(e: &cadaddy_doc::Entity, sp: &BuildingSpec) -> Option<Rated> {
    if super::super::wallgen::made_as(e).as_deref() != Some("wall") {
        return None;
    }
    let w = super::walls::read_wall(e)?;
    let rating = sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(&w.wall_type))?.assembly.as_ref()?.fire_rating.clone()?;
    (!rating.trim().is_empty()).then_some((w, rating))
}

/// Whether an element can pass through a wall or floor: a duct, pipe or conduit segment, or an
/// electrical piece that runs (not its fittings and boxes).
pub(super) fn is_penetrant(e: &cadaddy_doc::Entity) -> bool {
    super::super::wallgen::made_as(e).as_deref() == Some("mep") && {
        let p = super::super::bimlook::made_tag(e, "part").unwrap_or("segment");
        p == "segment" || p == "atom:conduit" || p == "atom:cable" || p.is_empty()
    }
}

/// A penetrant read back.
pub(super) fn pen_of(e: &cadaddy_doc::Entity) -> Option<Pen> {
    penetrant(e).map(|(a, b, s, kd)| (e.handle, super::super::bspec::made_level(e).unwrap_or_default(), a, b, s, kd))
}

/// Firestops at the penetrations of rated walls and of floors.
fn firestops(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, upf: f64, k: f64) {
    let rated: Vec<Rated> = d.model.iter().filter_map(|e| rated_wall(e, sp)).take(200_000).collect();
    let pens: Vec<Pen> = d.model.iter().filter(|e| is_penetrant(e)).filter_map(|e| pen_of(e)).take(MAX_PENETRANTS).collect();
    let env = Envelope::of(d, sp, r, upf, &|level, p| ctx.room_at(level, p).is_some());
    let (mut cut, mut gone) = (0, 0);
    let mut laid = wall_firestops(&rated, &pens, r, upf, k, &|_, _| true, &env);
    laid.extend(floor_firestops(d, sp, &pens, r, k));
    for mut p in laid {
        match env.keep_behind(&mut p, r) {
            Behind::Clear => {}
            Behind::Cut => cut += 1,
            Behind::Gone => {
                gone += 1;
                continue;
            }
        }
        batch.push(p);
    }
    if cut + gone > 0 {
        batch.notes.push(format!(
            "{cut} firestops cut back out of an exterior wall's finish, {gone} left out (their crossing in the finish itself) ({})",
            r.source_text("firestopping.seals")
        ));
    }
    if rated.is_empty() {
        batch.missing.insert("firestopping (walls)".into(), "no fire-rated wall types (the partition legend gives no ratings)".into());
    }
}

/// The firestop at each place a penetrant's plan line crosses a rated wall's centreline inside
/// the wall (not through an opening), for the pairs `pair(penetrant, wall)` takes.
/// Each one fills the layers of the wall it seals ([`sealed_span`]), its exterior finish left out
/// (Q6973); `env` says which face of an exterior wall is its outside.
pub(super) fn wall_firestops(
    rated: &[Rated],
    pens: &[Pen],
    r: &Rules,
    upf: f64,
    k: f64,
    pair: &dyn Fn(Handle, Handle) -> bool,
    env: &Envelope,
) -> Vec<Piece> {
    let mut out = Vec::new();
    let src = r.source("firestopping.item");
    let seals = r.words("firestopping.seals");
    // Each rated wall's sealed layers across it (towards side 1 as it stands), and what they are.
    let spans: Vec<Option<(f64, f64, String)>> = rated
        .iter()
        .map(|(w, _)| {
            let asm = assembly_of(env.spec_types.as_slice(), &w.wall_type)?;
            let (lo, hi, what) = sealed_span(asm, &seals, k)?;
            Some(if env.turned(w.handle) { (-hi, -lo, what) } else { (lo, hi, what) })
        })
        .collect();
    // A grid of the rated walls by level.
    let cell = 10.0 * upf;
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(String, i64, i64), Vec<usize>> = HashMap::new();
    for (i, (w, _)) in rated.iter().enumerate() {
        let [a, b] = w.ends();
        let (k0, k1) = (key(Vec2::new(a.x.min(b.x), a.y.min(b.y))), key(Vec2::new(a.x.max(b.x), a.y.max(b.y))));
        if (k1.0 - k0.0 + 1).saturating_mul(k1.1 - k0.1 + 1) > 10_000 {
            continue;
        }
        for x in k0.0..=k1.0 {
            for y in k0.1..=k1.1 {
                grid.entry((w.level.to_ascii_uppercase(), x, y)).or_default().push(i);
            }
        }
    }
    for (h, level, a, b, size, kind) in pens {
        let (pa, pb) = (Vec2::new(a.x, a.y), Vec2::new(b.x, b.y));
        if pa.dist(pb) < 1e-6 {
            continue;
        }
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let (k0, k1) = (key(Vec2::new(pa.x.min(pb.x), pa.y.min(pb.y))), key(Vec2::new(pa.x.max(pb.x), pa.y.max(pb.y))));
        if (k1.0 - k0.0 + 1).saturating_mul(k1.1 - k0.1 + 1) > 400 {
            continue;
        }
        for x in k0.0..=k1.0 {
            for y in k0.1..=k1.1 {
                for &wi in grid.get(&(level.to_ascii_uppercase(), x, y)).into_iter().flatten() {
                    if !seen.insert(wi) {
                        continue;
                    }
                    let Some((w, rating)) = rated.get(wi) else { continue };
                    if !pair(*h, w.handle) {
                        continue;
                    }
                    // Where the piece's plan line crosses the wall's centreline.
                    let (sa, sb) = ((pa - w.o).dot(w.n), (pb - w.o).dot(w.n));
                    if sa.signum() == sb.signum() || (sa - sb).abs() < 1e-9 {
                        continue;
                    }
                    let t = sa / (sa - sb);
                    let at = pa + (pb - pa) * t;
                    let z = a.z + (b.z - a.z) * t;
                    let s = (at - w.o).dot(w.u);
                    if s < w.s0 || s > w.s1 || z < w.zf || z > w.zt {
                        continue;
                    }
                    // Not through an opening.
                    if w.holes.iter().any(|hh| s > hh.s0 && s < hh.s1 && z > hh.z0 && z < hh.z1) {
                        continue;
                    }
                    let mut p = Piece::new(
                        "firestopping",
                        "firestop",
                        format!("{}, {} wall, {} {}", r.text("firestopping.item"), rating, size, kind).replace("  ", " "),
                        level,
                        src.clone(),
                    );
                    p.host = Some(w.handle);
                    p.ty = rating.clone();
                    p.size = size.clone();
                    p = p.computed("penetrant", kind.clone()).with(
                        "assembly",
                        w.wall_type.clone(),
                        Source::from_doc(SourceKind::Legend, &format!("wall type {}", w.wall_type)),
                    );
                    p.touches = vec![*h, w.handle];
                    let r0 = 3.0 * k;
                    // Through the layers it seals, not the whole wall (Q6973).
                    let (lo, hi) = match spans.get(wi).and_then(Option::as_ref) {
                        Some((lo, hi, what)) => {
                            p = p.with("seals", what.clone(), r.source("firestopping.seals"));
                            (*lo, *hi)
                        }
                        None => (-w.t / 2.0, w.t / 2.0),
                    };
                    p.blocks.push(Block::new(at + w.n * lo, at + w.n * hi, r0 * 2.0, z - r0, z + r0));
                    out.push(p);
                }
            }
        }
    }
    out
}

// ─── Firestops stop behind the exterior finish (Q6973) ───────────────────────

/// The wall type's assembly (by its name, any case).
pub(super) fn assembly_of<'a>(types: &'a [(String, cadaddy_walk3d::Assembly)], name: &str) -> Option<&'a cadaddy_walk3d::Assembly> {
    types.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, a)| a)
}

/// The layers a penetration firestop fills across a wall of assembly `asm`: the core (the stud
/// cavity, the masonry) and the face layers of the categories `seals` names (upper case; the
/// rules': board and sheathing), from the face of the first to the face of the last, as offsets
/// towards side 1 from the centreline the way the layers are laid out
/// ([`super::walls::place_layers`], sheet units), and what they are. Exterior insulation, the
/// barrier and the cladding outside them are never filled. None when the assembly lists none.
pub(super) fn sealed_span(asm: &cadaddy_walk3d::Assembly, seals: &[String], k: f64) -> Option<(f64, f64, String)> {
    let mut span: Option<(f64, f64)> = None;
    let mut what: Vec<String> = Vec::new();
    for p in super::walls::place_layers(asm, k) {
        let cat = p.layer.category.trim().to_ascii_uppercase();
        let sealed = p.layer.side == cadaddy_walk3d::LayerSide::Core || seals.contains(&cat);
        if !sealed || p.depth.is_nan() || p.depth <= 0.0 {
            continue;
        }
        let (a, b) = (p.off - p.depth / 2.0, p.off + p.depth / 2.0);
        if !(a.is_finite() && b.is_finite()) {
            continue;
        }
        span = Some(span.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))));
        let c = cat.to_ascii_lowercase();
        if !c.is_empty() && !what.contains(&c) {
            what.push(c);
        }
    }
    let (lo, hi) = span.filter(|(lo, hi)| hi - lo > 1e-9)?;
    Some((lo, hi, what.join(", ")))
}

/// The built rooms' outlines by level (upper case), for [`Envelope::of`] where no layout context
/// is at hand: whether a level has a room at a point.
pub(super) struct Rooms(HashMap<String, Vec<Vec<Vec2>>>);

impl Rooms {
    pub(super) fn of(d: &Drawing) -> Rooms {
        let mut by: HashMap<String, Vec<Vec<Vec2>>> = HashMap::new();
        for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("room")).take(MAX_ELEMENTS) {
            let EntityKind::Mesh(m) = &e.kind else { continue };
            let outline: Vec<Vec2> = m.vertices.iter().take(10_000).map(|v| Vec2::new(v.x, v.y)).collect();
            if outline.len() >= 3 {
                by.entry(super::super::bspec::made_level(e).unwrap_or_default().to_ascii_uppercase()).or_default().push(outline);
            }
        }
        Rooms(by)
    }
    pub(super) fn at(&self, level: &str, p: Vec2) -> bool {
        self.0.get(&level.to_ascii_uppercase()).is_some_and(|rs| rs.iter().any(|o| cadaddy_geom::point_in_polygon(o, p)))
    }
}

/// An exterior wall's outside face: the wall, its outward normal, how far out from its
/// centreline a firestop may reach (the outer face of the layers it seals) and the outer face of
/// its layers (its finish's face).
struct Face {
    w: super::walls::Wall,
    out: Vec2,
    limit: f64,
    outer: f64,
}

/// What [`Envelope::keep_behind`] did to a firestop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Behind {
    /// Nothing of it reaches an exterior finish.
    Clear,
    /// Cut back to stop behind one.
    Cut,
    /// Its crossing is in an exterior wall's finish and neither side of it keeps 1/4": nothing is
    /// left of it.
    Gone,
}

/// How a box stands to an exterior wall's finish.
enum Clip {
    Clear,
    To(Block),
    Gone,
}

/// The exterior walls' outside faces as built, indexed in plan: no firestop reaches into their
/// finish (exterior insulation, barrier, cladding), whichever wall or floor it seals (Q6973).
#[derive(Default)]
pub(super) struct Envelope {
    faces: Vec<Face>,
    grid: HashMap<(i64, i64), Vec<usize>>,
    cell: f64,
    /// Exterior walls laid out turned (drawn with side 1 towards a room).
    turned: BTreeSet<Handle>,
    /// The wall types' assemblies, by name.
    pub(super) spec_types: Vec<(String, cadaddy_walk3d::Assembly)>,
    k: f64,
}

impl Envelope {
    /// The built exterior walls of `d` (a wall of an exterior type), each outside face found as
    /// the wall layout finds it (`room_at`: whether a level has a room at a point).
    pub(super) fn of(d: &Drawing, sp: &BuildingSpec, r: &Rules, upf: f64, room_at: &dyn Fn(&str, Vec2) -> bool) -> Envelope {
        let k = upf / 12.0;
        let seals = r.words("firestopping.seals");
        let types: Vec<(String, cadaddy_walk3d::Assembly)> =
            sp.wall_types.iter().filter_map(|t| Some((t.name.clone(), t.assembly.clone()?))).take(10_000).collect();
        let mut env = Envelope { cell: (10.0 * upf).max(1e-6), k, ..Default::default() };
        if types.iter().any(|(_, a)| a.external) {
            for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(200_000) {
                let Some(w) = super::walls::read_wall(e) else { continue };
                let Some(asm) = assembly_of(&types, &w.wall_type).filter(|a| a.external) else { continue };
                let Some((_, limit, _)) = sealed_span(asm, &seals, k) else { continue };
                let outer = super::walls::place_layers(asm, k).iter().map(|p| p.off + p.depth / 2.0).fold(w.t / 2.0, f64::max);
                let turned = super::walls::facing_by(&w, asm, upf, room_at) == super::walls::Facing::Turned;
                if turned {
                    env.turned.insert(w.handle);
                }
                let out = if turned { w.n * -1.0 } else { w.n };
                let reach = outer.max(w.t / 2.0);
                let [a, b] = w.ends();
                let (lo, hi) = (Vec2::new(a.x.min(b.x) - reach, a.y.min(b.y) - reach), Vec2::new(a.x.max(b.x) + reach, a.y.max(b.y) + reach));
                let i = env.faces.len();
                if env.index(lo, hi, i) {
                    env.faces.push(Face { w, out, limit, outer });
                }
            }
        }
        env.spec_types = types;
        env
    }

    /// The face `i` in the cells over `lo`..`hi` (false: too many cells, left out).
    fn index(&mut self, lo: Vec2, hi: Vec2, i: usize) -> bool {
        let cells = self.cells(lo, hi);
        if cells.is_empty() {
            return false;
        }
        for c in cells {
            self.grid.entry(c).or_default().push(i);
        }
        true
    }

    fn cells(&self, lo: Vec2, hi: Vec2) -> Vec<(i64, i64)> {
        if !(lo.is_finite() && hi.is_finite()) {
            return Vec::new();
        }
        let key = |v: f64| (v / self.cell).floor() as i64;
        let (x0, x1, y0, y1) = (key(lo.x), key(hi.x), key(lo.y), key(hi.y));
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 10_000 {
            return Vec::new();
        }
        (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))).collect()
    }

    /// Whether the exterior wall `h` was laid out turned.
    pub(super) fn turned(&self, h: Handle) -> bool {
        self.turned.contains(&h)
    }

    /// How box `b` stands to each exterior wall's finish near it, cut back where it reaches one.
    fn clip(&self, b: Block) -> Clip {
        let (lo, hi) = plan_box(&b);
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let mut cur = b;
        let mut cut = false;
        for c in self.cells(lo, hi) {
            for &i in self.grid.get(&c).into_iter().flatten() {
                if !seen.insert(i) {
                    continue;
                }
                let Some(f) = self.faces.get(i) else { continue };
                match clip_to(cur, f, self.k) {
                    Clip::Clear => {}
                    Clip::To(nb) => {
                        cur = nb;
                        cut = true;
                    }
                    Clip::Gone => return Clip::Gone,
                }
            }
        }
        if cut { Clip::To(cur) } else { Clip::Clear }
    }

    /// A firestop kept behind every exterior finish: its bodies cut back where they reach one,
    /// and it says so (the rule).
    pub(super) fn keep_behind(&self, p: &mut Piece, r: &Rules) -> Behind {
        if self.faces.is_empty() {
            return Behind::Clear;
        }
        let mut cut = false;
        let mut kept = Vec::with_capacity(p.blocks.len());
        for b in p.blocks.iter().copied() {
            match self.clip(b) {
                Clip::Clear => kept.push(b),
                Clip::To(nb) => {
                    cut = true;
                    kept.push(nb);
                }
                Clip::Gone => cut = true,
            }
        }
        if !cut {
            return Behind::Clear;
        }
        if kept.is_empty() {
            return Behind::Gone;
        }
        p.blocks = kept;
        p.extra.push(("cut_back", "kept out of the exterior finish of the wall it meets".into(), r.source("firestopping.seals")));
        Behind::Cut
    }

    /// Whether a body (its points in plan, its bottom and top: a firestop as built) reaches into
    /// an exterior finish.
    pub(super) fn reaches(&self, plan: &[Vec2], z: (f64, f64)) -> bool {
        if self.faces.is_empty() || plan.is_empty() || !plan.iter().all(|p| p.is_finite()) {
            return false;
        }
        let lo = plan.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| Vec2::new(m.x.min(p.x), m.y.min(p.y)));
        let hi = plan.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| Vec2::new(m.x.max(p.x), m.y.max(p.y)));
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        self.cells(lo, hi).into_iter().any(|c| {
            self.grid
                .get(&c)
                .into_iter()
                .flatten()
                .any(|&i| seen.insert(i) && self.faces.get(i).is_some_and(|f| into_finish(plan, z, f, self.k).is_some()))
        })
    }
}

/// Whether points `pts` (a body in plan, from `z.0` up to `z.1`) run into face `f`'s finish: the
/// body's extents across the wall (outwards) when they do. `k`: sheet units per inch.
fn into_finish(pts: &[Vec2], z: (f64, f64), f: &Face, k: f64) -> Option<(f64, f64, f64, f64)> {
    let w = &f.w;
    let eps = 0.01 * k;
    if !(z.1 > w.zf + eps && z.0 < w.zt - eps) {
        return None;
    }
    let q = |p: &Vec2| (*p - w.o).dot(f.out);
    let s = |p: &Vec2| (*p - w.o).dot(w.u);
    let (qmin, qmax) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(q(p)), b.max(q(p))));
    let (smin, smax) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(s(p)), b.max(s(p))));
    // Into its finish: past the limit, not wholly outside its face, along the wall.
    (qmax > f.limit + eps && qmin < f.outer - eps && smax > w.s0 + eps && smin < w.s1 - eps).then_some((qmin, qmax, smin, smax))
}

/// A box's four plan corners.
fn corners(b: &Block) -> [Vec2; 4] {
    let ax = b.b - b.a;
    let len = ax.len();
    let d = if len > 1e-12 { ax * (1.0 / len) } else { Vec2::new(1.0, 0.0) };
    let e = d.perp() * (b.t / 2.0);
    [b.a + e, b.a - e, b.b + e, b.b - e]
}

/// A box's plan extents.
fn plan_box(b: &Block) -> (Vec2, Vec2) {
    let c = corners(b);
    let lo = c.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| Vec2::new(m.x.min(p.x), m.y.min(p.y)));
    let hi = c.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| Vec2::new(m.x.max(p.x), m.y.max(p.y)));
    (lo, hi)
}

/// Box `b` against exterior wall face `f`: clear of its finish, or cut to stay out of it. A box
/// whose middle is inside the finish's back (the outer face of the layers a firestop seals) stops
/// there; one whose middle is past the finish's face (a crossing outside the wall: a rated wall
/// run on past it) stops at that face; one whose middle is in the finish keeps its larger side.
/// It is cut at its far end where its length runs through the wall, at its side where its width
/// does, else to its extents in the wall's frame. `k`: sheet units per inch.
fn clip_to(b: Block, f: &Face, k: f64) -> Clip {
    let w = &f.w;
    let least = 0.25 * k;
    let pts = corners(&b);
    let q = |p: Vec2| (p - w.o).dot(f.out);
    let Some((qmin, qmax, smin, smax)) = into_finish(&pts, (b.z0, b.z1), f, k) else { return Clip::Clear };
    let mid = pts.iter().map(|p| q(*p)).sum::<f64>() / 4.0;
    let inside = (f.limit - qmin).max(0.0);
    let outside = (qmax - f.outer).max(0.0);
    let (t0, t1) = if mid <= f.limit || (mid < f.outer && inside >= outside) { (qmin, f.limit) } else { (f.outer, qmax) };
    if t1 - t0 < least {
        return Clip::Gone;
    }
    let ax = b.b - b.a;
    let len = ax.len();
    let along = if len > 1e-12 { (ax * (1.0 / len)).dot(f.out) } else { 0.0 };
    let nb = if along.abs() > 0.999 {
        // Its length runs through the wall: an end past the cut comes back to it.
        let back = |p: Vec2| p - f.out * (q(p) - q(p).clamp(t0, t1));
        let (a2, b2) = (back(b.a), back(b.b));
        if a2.dist(b2) < least {
            return Clip::Gone;
        }
        Block { a: a2, b: b2, ..b }
    } else if along.abs() < 0.001 {
        // Its width runs through the wall: its side past the cut comes back to it.
        let shift = (t0 + t1) / 2.0 - q(b.a);
        Block { a: b.a + f.out * shift, b: b.b + f.out * shift, t: t1 - t0, ..b }
    } else {
        // Oblique to it: its extents in the wall's frame, cut.
        let m = w.o + w.u * ((smin + smax) / 2.0);
        Block::new(m + f.out * t0, m + f.out * t1, (smax - smin).max(least), b.z0, b.z1)
    };
    Clip::To(nb)
}

/// The firestop at each floor above the lowest a riser (a penetrant standing up) passes: where
/// the riser's centreline meets the floor, in the riser's own frame ([`Frames`]).
pub(super) fn floor_firestops(d: &Drawing, sp: &BuildingSpec, pens: &[Pen], r: &Rules, k: f64) -> Vec<Piece> {
    let mut out = Vec::new();
    let src = r.source("firestopping.item");
    let upf = upf_of(sp);
    let mut floors: Vec<(&str, f64)> = sp.levels.iter().filter(|l| l.sheet.is_none()).map(|l| (l.name.as_str(), l.elevation_ft * upf)).collect();
    floors.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Read once, when the first floor firestop is laid (a look at every built object).
    let mut frames: Option<Frames> = None;
    for (h, level, a, b, size, kind) in pens {
        if (Vec2::new(a.x, a.y)).dist(Vec2::new(b.x, b.y)) > 1.0 * k {
            continue;
        }
        let (z0, z1) = (a.z.min(b.z), a.z.max(b.z));
        // A riser's piece cut at the floors (Q6493) stands on the floor it passes: that floor is
        // named on it.
        let named: Vec<String> = d
            .model
            .get(*h)
            .and_then(|e| super::super::bimlook::made_prop(e, super::super::mep::FLOOR_PENETRATION).map(str::to_string))
            .map(|v| v.split(", ").map(|f| f.trim().to_string()).collect())
            .unwrap_or_default();
        for (name, z) in floors.iter().skip(1) {
            let passed = named.iter().any(|f| f.eq_ignore_ascii_case(name)) && *z >= z0 - 1e-6 && *z < z1 - 1e-6;
            if passed || *z > z0 + 1e-6 && *z < z1 - 1e-6 {
                let mut p = Piece::new(
                    "firestopping",
                    "firestop",
                    format!("{}, floor, {} {}", r.text("firestopping.item"), size, kind).replace("  ", " "),
                    name,
                    src.clone(),
                );
                p.size = size.clone();
                p.ty = FLOOR_NOT_READ.into();
                p = p.computed("penetrant", kind.clone()).computed("riser_level", level.clone());
                p.touches = vec![*h];
                // Where the centreline is at the floor's height (a riser leaning a little moves).
                let t = if (b.z - a.z).abs() > 1e-9 { ((*z - a.z) / (b.z - a.z)).clamp(0.0, 1.0) } else { 0.0 };
                let spot = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                let (at, stacked) = frames.get_or_insert_with(|| Frames::of(d, sp)).on_floor(level, name, spot);
                p.stacked = stacked;
                let r0 = 3.0 * k;
                p.blocks.push(Block::new(at - Vec2::new(r0, 0.0), at + Vec2::new(r0, 0.0), 2.0 * r0, z - r0, z + r0));
                out.push(p);
            }
        }
    }
    out
}

/// Where the levels' built objects stand, to carry a riser's spot from its level to a floor it
/// passes (Q6815). The firestop goes where the riser's centreline meets the floor, in the frame
/// the riser itself is in, never a sheet's or a view's:
/// - **A stacked model** (`model.build` moved every level's objects onto the lowest's plan, each
///   with its move recorded) has the riser and the floor in one building: the spot stays, and the
///   firestop records the floor's move as that floor's own objects do (a later pass laying it
///   used to add the two levels' plan origins again: on a 4-storey building, floor firestops
///   64,000-92,000 in east of their risers).
/// - **A model not stacked** (the build before its stacking step, or levels kept side by side)
///   has each level on its own plan: the spot moves by the two levels' stacking moves
///   ([`super::super::bspec::stack_offsets`]), the very move the stacking step takes back from
///   the floor's objects. A level with no move found (one plan for every level) keeps the spot.
pub(super) struct Frames {
    pub(super) stacked: bool,
    /// Uppercased level name → stacked: the move its objects took; else the one stacking gives them.
    pub(super) moves: HashMap<String, Vec2>,
}

impl Frames {
    pub(super) fn of(d: &Drawing, sp: &BuildingSpec) -> Frames {
        let levels = sp.levels.iter().filter(|l| l.sheet.is_none()).count();
        let mut moves: HashMap<String, Vec2> = HashMap::new();
        for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).is_some()) {
            // Every level but the lowest (which never moves) found.
            if moves.len() + 1 >= levels.max(1) && !moves.is_empty() {
                break;
            }
            let off = super::super::bspec::stacked_by(e);
            if !(off.is_finite() && off.len() > 1e-9) {
                continue;
            }
            if let Some(l) = super::super::bspec::made_level(e) {
                moves.entry(l.to_ascii_uppercase()).or_insert(off);
            }
        }
        if !moves.is_empty() {
            return Frames { stacked: true, moves };
        }
        let moves = super::super::bspec::stack_offsets(d, sp).into_iter().map(|(n, o)| (n.to_ascii_uppercase(), o)).collect();
        Frames { stacked: false, moves }
    }

    /// A point of `level`'s objects in the building's frame (as the levels stand stacked).
    pub(super) fn world(&self, level: &str, p: Vec3) -> Vec3 {
        match self.moves.get(&level.to_ascii_uppercase()).filter(|m| !self.stacked && m.is_finite()) {
            Some(m) => Vec3::new(p.x + m.x, p.y + m.y, p.z),
            None => p,
        }
    }

    /// A riser's spot `at` (its frame: `riser_level`'s objects') carried onto the floor of
    /// `floor`: the spot in that floor's frame, and the stacking move to record on what is laid
    /// there (none where the model is not stacked: the stacking step records it).
    pub(super) fn on_floor(&self, riser_level: &str, floor: &str, at: Vec2) -> (Vec2, Option<Vec2>) {
        let mv = |l: &str| self.moves.get(&l.to_ascii_uppercase()).copied().filter(|v| v.is_finite());
        if self.stacked {
            return (at, mv(floor));
        }
        match (mv(riser_level), mv(floor)) {
            (Some(r), Some(f)) => (at + r - f, None),
            _ => (at, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Levels' plans drawn side by side, not stacked yet (the build before its stacking step):
    /// a riser's spot on each floor it passes moves onto that floor's plan by exactly the move
    /// the stacking step then gives the floor's objects, so it lands on the riser; one plan for
    /// every level leaves the spot.
    #[test]
    fn a_risers_floor_spot_before_the_stack_is_taken_back_by_it() {
        let lv = |name: &str, el: f64, x0: f64, base: Option<[f64; 2]>| cadaddy_walk3d::Level {
            name: name.into(),
            elevation_ft: el,
            height_ft: 10.0,
            ceiling_ft: 8.0,
            region: Some([x0, 0.0, x0 + 1000.0, 800.0]),
            base,
            attr: None,
            sheet: None,
        };
        let sp = BuildingSpec {
            levels: vec![
                lv("Level 1", 0.0, 0.0, Some([100.0, 50.0])),
                lv("Level 2", 10.0, 60_000.0, Some([60_100.0, 88.0])),
                lv("Roof", 20.0, 90_000.0, None),
            ],
            stack: true,
            ..Default::default()
        };
        let d = Drawing::default();
        let f = Frames::of(&d, &sp);
        assert!(!f.stacked);
        let moves: HashMap<String, Vec2> = super::super::super::bspec::stack_offsets(&d, &sp).into_iter().collect();
        let at = Vec2::new(400.0, 300.0);
        for floor in ["Level 2", "Roof"] {
            let (spot, tag) = f.on_floor("Level 1", floor, at);
            assert!(tag.is_none());
            let landed = spot + moves.get(floor).copied().unwrap_or(Vec2::ZERO);
            assert!(landed.dist(at) < 1e-9, "{floor}: {spot:?} lands at {landed:?}");
        }
        assert_eq!(f.on_floor("Level 1", "Level 1", at).0, at);
        // A riser of no known level: where it is.
        assert_eq!(f.on_floor("", "Level 2", at).0, at);
        // One plan for every level (no regions, no base points): where it is.
        let mut one = sp.clone();
        for l in &mut one.levels {
            l.region = None;
            l.base = None;
        }
        assert_eq!(Frames::of(&d, &one).on_floor("Level 1", "Level 2", at).0, at);
    }

    #[test]
    fn schedule_sizes_read() {
        assert_eq!(set_size("3-0 X 7-0 X 1 3/4"), Some((3.0, 7.0)));
        assert_eq!(set_size("6-0 X 7-0"), Some((6.0, 7.0)));
        assert_eq!(set_size("nothing"), None);
        assert_eq!(ft_in(3.0), "3-0");
        assert_eq!(ft_in(2.5), "2-6");
    }

    /// A built wall along `a`-`b` on level `L1`, `t` thick.
    fn wall_on(a: Vec2, b: Vec2, t: f64, id: u64) -> super::super::walls::Wall {
        let len = a.dist(b);
        let u = (b - a) * (1.0 / len);
        super::super::walls::Wall {
            handle: Handle(id),
            level: "L1".into(),
            wall_type: String::new(),
            o: a,
            u,
            n: u.perp(),
            s0: 0.0,
            s1: len,
            t,
            zf: 0.0,
            zt: 120.0,
            holes: Vec::new(),
        }
    }

    /// Q6827: a window's wall is the one along it, nearest across, never the first wall near it.
    /// A 72" window in an outside wall along x at y 0 (its middle at x 36): a partition along y
    /// meets that wall at the window's jamb, built through to the outside face (its length
    /// passes the window's middle, its line 39" off it, within the window's width), listed first;
    /// the outside wall's piece ends at the window's middle and the next piece goes on from there.
    #[test]
    fn a_windows_wall_runs_along_it_not_across_it() {
        let partition = wall_on(Vec2::new(75.0, -4.0), Vec2::new(75.0, 200.0), 7.25, 1);
        let piece = wall_on(Vec2::new(-40.0, 0.0), Vec2::new(35.6, 0.0), 7.84, 2);
        let next = wall_on(Vec2::new(35.6, 0.0), Vec2::new(300.0, 0.0), 7.84, 3);
        let inner = wall_on(Vec2::new(-40.0, 3.9), Vec2::new(300.0, 3.9), 14.0, 4);
        let window = Host { at: Vec2::new(36.0, 0.0), along: Vec2::new(1.0, 0.0), width: 72.0, lined: true };
        let walls = vec![partition.clone(), piece.clone(), inner.clone()];
        assert_eq!(host_wall(&walls, "L1", &window).map(|w| w.handle), Some(Handle(2)), "the piece along it, ending at its middle");
        let walls = vec![partition.clone(), inner.clone(), next.clone()];
        assert_eq!(host_wall(&walls, "L1", &window).map(|w| w.handle), Some(Handle(3)), "the nearest along it across, not the inner layer");
        // With no wall along it, none: its box's long side gives its width.
        assert!(host_wall(std::slice::from_ref(&partition), "L1", &window).is_none());
        // On another level, none.
        assert!(host_wall(&walls, "L2", &window).is_none());
        // A door's box with its leaf open (not lined): the nearest wall whose length passes its
        // middle within its width.
        let door = Host { at: Vec2::new(30.0, 18.0), along: Vec2::new(1.0, 0.0), width: 36.0, lined: false };
        let walls = vec![partition, piece, next];
        assert_eq!(host_wall(&walls, "L1", &door).map(|w| w.handle), Some(Handle(2)));
        // Hostile numbers find nothing and never panic.
        let nan = Host { at: Vec2::new(f64::NAN, 0.0), along: Vec2::new(1.0, 0.0), width: f64::NAN, lined: true };
        assert!(host_wall(&walls, "L1", &nan).is_none());
    }

    /// A box mesh `w` along `u` by `d` across it, centred on `c`, 0-60 high.
    fn box_entity(c: Vec2, u: Vec2, w: f64, d: f64) -> cadaddy_doc::Entity {
        let n = u.perp();
        let mut vertices = Vec::new();
        for z in [0.0, 60.0] {
            for (a, b) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                let p = c + u * (a * w) + n * (b * d);
                vertices.push(cadaddy_geom::Vec3 { x: p.x, y: p.y, z });
            }
        }
        cadaddy_doc::Entity::new(Handle(0x50), EntityKind::Mesh(cadaddy_doc::Mesh { vertices, faces: Vec::new(), kind: Default::default() }))
    }

    /// Q6827: an opening's plan width is along its own line at any angle (never the box's x or y
    /// extent), a door's between its jambs; its size text and width property both read it.
    #[test]
    fn an_openings_plan_width_is_along_its_line() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        // A 72" x 9 1/4" frame along y: 72 wide, 9 1/4 deep (its x extent is the depth).
        let (w, d, u) =
            super::super::super::wallgen::opening_plan_width(&box_entity(Vec2::new(5.0, 7.0), Vec2::new(0.0, 1.0), 72.0, 9.25)).expect("width");
        assert!(near(w, 72.0) && near(d, 9.25) && near(u.x.abs(), 0.0), "{w} {d} {u:?}");
        // On a wall at 30°: still 72 x 9 1/4 (its box is about 67 x 44).
        let at30 = Vec2::new(30f64.to_radians().cos(), 30f64.to_radians().sin());
        let (w, d, u) = super::super::super::wallgen::opening_plan_width(&box_entity(Vec2::new(-3.0, 40.0), at30, 72.0, 9.25)).expect("width");
        assert!(near(w, 72.0) && near(d, 9.25) && near(u.dot(at30).abs(), 1.0), "{w} {d} {u:?}");
        // A door: its jambs 36" apart, its box (leaf open) 43" x 43".
        let mut door = box_entity(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 43.0, 43.0);
        door.common.xdata.push(cadaddy_doc::RawTag { code: 1000, value: "opening:-18,0,18,0".into() });
        let (w, _, u) = super::super::super::wallgen::opening_plan_width(&door).expect("width");
        assert!(near(w, 36.0) && near(u.x.abs(), 1.0), "{w} {u:?}");
        // No mesh, or hostile points: none, never a panic.
        let mut bad = box_entity(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 1.0, 1.0);
        if let EntityKind::Mesh(m) = &mut bad.kind {
            for v in &mut m.vertices {
                v.x = f64::NAN;
            }
        }
        assert!(super::super::super::wallgen::opening_plan_width(&bad).is_none());
    }
}
