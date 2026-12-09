//! Blocking behind what hangs on a wall (Q6937): a typical-details note's
//!
//! ```text
//! 2X BLOCKING AT ALL GRAB BARS, HANDRAILS, TOILET ACCESSORIES, WALL-HUNG TVS, FIRE
//! EXTINGUISHER CABINETS AND CASEWORK
//! ```
//!
//! and the code and trade practice behind it: a grab bar (250 lbf, ICC A117.1 609.8), a handrail
//! (200 lbf, IBC 1607.9) or a cabinet screwed to gypsum board alone pulls out, so the framer
//! lays 2x blocking between the studs behind every one of them.
//!
//! - **What hangs on a wall** ([`classes`], rules data `framing.mount_blocking`): each kind
//!   blocked (grab bar, handrail, toilet accessory, casework, TV, extinguisher cabinet, wall
//!   rail) by the kinds of the pieces it is (an accessory's kind, `casework`) and the words of
//!   their names, its band of blocking and whether it is blocked with no note naming it (the
//!   code's and the trade's: `always`). The pieces are the accessories, casework and rails the
//!   rooms' layout just laid (else the model's, when the specialties are not laid again), the
//!   model's devices of those kinds and the stairs' handrails.
//! - **The notes** ([`read_notes`]): a sheet's note saying `BLOCKING` (or backing) and naming the
//!   kinds it is behind (`GRAB BARS`, `TOILET ACCESSORIES`, `AV EQUIPMENT`) or every
//!   wall-supported item; kept in the spec (`trades.blocking_notes`). A kind a note names is
//!   blocked as the note says (its pieces derived from it); one no note names, as the rule says
//!   (inferred, with the rule's reason).
//! - **Where** ([`lay_out`]): on every framed wall whose face the piece's back is against (a
//!   handrail: running beside it), between the studs round the piece: from the stud at or before
//!   its start to the one at or after its end, one piece of blocking a stud bay, cut between them
//!   and linked to both. Its height: across the piece's mounting height (one row; a piece taller
//!   than `mount_blocking_strip_over_in` gets a row at its top and one at its bottom); a sloped
//!   handrail's follows the rail bay by bay. Two pieces behind one bay share one row where their
//!   bands meet. A rod spanning between two walls (a shower rod) is blocked at its two ends.
//!
//! Blocking is the host wall's framing piece and goes with it. Every scan is capped, nothing
//! here panics.

use super::walls::Wall;
use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most pieces looked at, kinds kept, notes kept, texts of one sheet read.
const MAX_MOUNTS: usize = 100_000;
const MAX_CLASSES: usize = 32;
const MAX_NOTES: usize = 60;
const MAX_TEXTS: usize = 40_000;
/// A note's text kept, characters at most.
const MAX_NOTE_CHARS: usize = 400;
/// Most stud bays one piece's blocking spans; most points of one piece's body looked at.
const MAX_BAYS: usize = 24;
const MAX_POINTS: usize = 4_096;

/// A kind of thing hung on a wall that is blocked (rules data `framing.mount_blocking`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MountClass {
    /// Its name (`grab bar`, `toilet accessory`).
    pub class: String,
    /// The kinds of the pieces it is: an accessory's kind (`towel bar`), a piece's kind
    /// (`casework`, `wall_rail`), a device's kind, `handrail` for the stairs' handrails.
    pub kinds: Vec<String>,
    /// Words of a piece's name that make it one (`EXTINGUISHER`), whatever its kind.
    pub words: Vec<String>,
    /// Words of a piece's name, and its kinds, that make it none (a window `SILL`).
    pub not_words: Vec<String>,
    pub not_kinds: Vec<String>,
    /// The words a blocking note names it by.
    pub note_words: Vec<String>,
    /// The height of its row of blocking (inches) and how far under the piece's centre it is
    /// (a handrail's brackets).
    pub band_in: f64,
    pub drop_in: f64,
    /// A piece of it spanning between two walls is held at its two ends (a shower rod).
    pub ends: bool,
    /// Blocked where no note names it (the code's and the trade's).
    pub always: bool,
    pub source: String,
}

pub(crate) fn classes(r: &Rules) -> Vec<MountClass> {
    r.list("framing.mount_blocking").into_iter().take(MAX_CLASSES).filter_map(|v| serde_json::from_value(v).ok()).collect()
}

// ─── The notes ──────────────────────────────────────────────────────────────

/// One note calling for blocking behind what hangs on the walls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct BlockingNote {
    /// The sheet it is on (several: a note printed on each).
    pub sheet: String,
    /// The levels it covers; empty: every level.
    #[serde(default)]
    pub levels: Vec<String>,
    /// The note as printed (its lines joined).
    pub note: String,
    /// The kinds it names (the rules' classes).
    #[serde(default)]
    pub classes: Vec<String>,
    /// It names every wall-supported item.
    #[serde(default)]
    pub all: bool,
}

/// The blocking notes a spec keeps (`trades.blocking_notes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Notes {
    #[serde(default)]
    pub notes: Vec<BlockingNote>,
}

impl Notes {
    pub(crate) fn of(sp: &BuildingSpec) -> Notes {
        sp.trades.get("blocking_notes").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub(crate) fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.notes.is_empty() {
            o.remove("blocking_notes");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("blocking_notes".into(), v);
        }
    }

    /// Add a sheet's notes: a note read on several sheets is one note covering all their levels.
    pub(crate) fn extend(&mut self, notes: Vec<BlockingNote>) {
        for n in notes {
            let full = self.notes.len() >= MAX_NOTES;
            match self.notes.iter_mut().find(|o| o.note == n.note) {
                Some(o) => {
                    if o.levels.is_empty() || n.levels.is_empty() {
                        o.levels.clear();
                    } else {
                        for l in n.levels {
                            if !o.levels.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                                o.levels.push(l);
                            }
                        }
                    }
                    if !o.sheet.split(", ").any(|s| s == n.sheet) && o.sheet.len() < 200 {
                        o.sheet = format!("{}, {}", o.sheet, n.sheet);
                    }
                }
                None if !full => self.notes.push(n),
                None => {}
            }
        }
    }

    /// For the job's log: the kinds the notes name and their sheets.
    pub(crate) fn summary(&self) -> String {
        if self.notes.is_empty() {
            return "no note calls for blocking behind what hangs on the walls".into();
        }
        self.notes
            .iter()
            .take(6)
            .map(|n| {
                let what = if n.all { "every wall-supported item".to_string() } else { n.classes.join("/") };
                format!("blocking at {what} ({})", n.sheet)
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The note calling for blocking behind `class` on `level`: one naming it first, else one
    /// naming every wall-supported item.
    fn naming(&self, class: &str, level: &str) -> Option<&BlockingNote> {
        let on = |n: &&BlockingNote| n.levels.is_empty() || n.levels.iter().any(|l| l.eq_ignore_ascii_case(level));
        self.notes
            .iter()
            .filter(on)
            .find(|n| n.classes.iter().any(|c| c.eq_ignore_ascii_case(class)))
            .or_else(|| self.notes.iter().filter(on).find(|n| n.all))
    }
}

/// The notes of one sheet's texts calling for blocking behind what hangs on the walls (`sheet`
/// its number, `levels` the levels its plans are of; none: every level).
pub(crate) fn read_notes(sheet: &str, levels: &[String], texts: &[TextItem], r: &Rules) -> Vec<BlockingNote> {
    let classes = classes(r);
    if classes.is_empty() {
        return Vec::new();
    }
    let texts: Vec<TextItem> = texts.iter().take(MAX_TEXTS).cloned().collect();
    // Its numbered notes (one text a line), then any text that is a whole note (an MTEXT).
    let mut paras = super::corners::paragraphs(&texts);
    paras.extend(texts.iter().map(|t| t.value.replace("\\P", " ")).filter(|v| v.len() >= 12));
    let mut out: Vec<BlockingNote> = Vec::new();
    for p in paras.into_iter().take(MAX_TEXTS) {
        let u = super::corners::squash(&p);
        let Some(n) = note_of(&u, &classes, r) else { continue };
        // (a numbered note's own line read again on its own is the same note)
        if out.iter().any(|o| o.note.contains(&n.note) || n.note.contains(&o.note)) {
            continue;
        }
        out.push(BlockingNote { sheet: sheet.to_string(), levels: levels.to_vec(), ..n });
        if out.len() >= MAX_NOTES {
            break;
        }
    }
    out
}

/// A note's blocking: the kinds it names (`u` squashed), if it calls for blocking at all.
fn note_of(u: &str, classes: &[MountClass], r: &Rules) -> Option<BlockingNote> {
    let words = words_of(u);
    if !r.words("framing.mount_blocking_note_words").iter().any(|w| has(&words, w)) {
        return None;
    }
    let all = r.words("framing.mount_blocking_all_words").iter().any(|w| has(&words, w));
    let named: Vec<String> = classes.iter().filter(|c| c.note_words.iter().any(|w| has(&words, w))).map(|c| c.class.clone()).collect();
    if named.is_empty() && !all {
        return None;
    }
    Some(BlockingNote { note: u.chars().take(MAX_NOTE_CHARS).collect(), classes: named, all, ..BlockingNote::default() })
}

/// The whole words of a text, upper case, each singular (`BARS` → `BAR`, `ACCESSORIES` →
/// `ACCESSORY`).
fn words_of(u: &str) -> Vec<String> {
    u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(4_000).map(singular).collect()
}

fn singular(w: &str) -> String {
    let w = w.to_ascii_uppercase();
    if w.len() > 4
        && let Some(s) = w.strip_suffix("IES")
    {
        return format!("{s}Y");
    }
    if w.len() > 2
        && !w.ends_with("SS")
        && let Some(s) = w.strip_suffix('S')
    {
        return s.to_string();
    }
    w
}

/// Whether `words` have `phrase`'s words in a row.
fn has(words: &[String], phrase: &str) -> bool {
    let p = words_of(phrase);
    !p.is_empty() && words.windows(p.len()).any(|w| w == p.as_slice())
}

// ─── What hangs on the walls ────────────────────────────────────────────────

/// A piece hung on a wall that is blocked.
#[derive(Clone, Debug)]
struct Mount {
    level: String,
    /// Its kind blocked (an index into the classes).
    class: usize,
    item: String,
    room: String,
    /// Its body's corners.
    pts: Vec<Vec3>,
    /// A handrail run: its two ends.
    rail: Option<(Vec3, Vec3)>,
    /// Its piece in the batch, or its element in the model.
    piece: Option<usize>,
    handle: Option<Handle>,
}

/// The kind blocked a piece is (its `kind`, its type `ty` and its name `item`), if one.
fn class_of(classes: &[MountClass], kind: &str, ty: &str, item: &str) -> Option<usize> {
    let words = words_of(&super::corners::squash(item));
    // An accessory is the kind its type says (`grab bar`); another piece its type or its kind.
    let keys = [ty.trim(), if kind.eq_ignore_ascii_case("accessory") { "" } else { kind.trim() }];
    classes.iter().position(|c| {
        let kinds = |list: &[String]| keys.iter().any(|k| !k.is_empty() && list.iter().any(|x| x.eq_ignore_ascii_case(k)));
        (kinds(&c.kinds) || c.words.iter().any(|w| has(&words, w))) && !kinds(&c.not_kinds) && !c.not_words.iter().any(|w| has(&words, w))
    })
}

/// A box piece's corners.
fn corners(b: &Block) -> Vec<Vec3> {
    let d = b.b - b.a;
    let len = d.len();
    let n = if len > 1e-9 { Vec2::new(-d.y / len, d.x / len) } else { Vec2::new(0.0, 1.0) };
    let h = n * (b.t / 2.0);
    let mut out = Vec::with_capacity(8);
    for p in [b.a + h, b.a - h, b.b + h, b.b - h] {
        for z in [b.z0, b.z1] {
            out.push(Vec3::new(p.x, p.y, z));
        }
    }
    out
}

/// A mesh's vertices (at most [`MAX_POINTS`]).
fn mesh_points(e: &cadaddy_doc::Entity) -> Vec<Vec3> {
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    m.vertices.iter().take(MAX_POINTS).copied().filter(|v| v.is_finite()).collect()
}

/// Everything hung on the walls that is blocked: the specialties pieces just laid (else, when
/// the specialties aren't laid again, the model's), the model's devices of a kind blocked that
/// no backing rule takes, and the stairs' handrails.
fn mounts(d: &Drawing, r: &Rules, ctx: &Ctx, batch: &Batch, classes: &[MountClass], relaid: bool) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    let hung = |kind: &str| matches!(kind, "accessory" | "casework" | "wall_rail");
    for (i, p) in batch.pieces.iter().enumerate().take(MAX_MOUNTS) {
        if p.trade != "specialties" || !hung(p.kind) {
            continue;
        }
        let Some(class) = class_of(classes, p.kind, &p.ty, &p.item) else { continue };
        let pts: Vec<Vec3> = p.blocks.iter().take(64).flat_map(corners).collect();
        if !pts.is_empty() {
            out.push(Mount {
                level: p.level.clone(),
                class,
                item: p.item.clone(),
                room: p.room.clone(),
                pts,
                rail: None,
                piece: Some(i),
                handle: None,
            });
        }
    }
    // The model's, when the specialties are not laid again with the framing.
    if !relaid {
        for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
            if out.len() >= MAX_MOUNTS {
                break;
            }
            if trade_of(e).as_deref() != Some("specialties") {
                continue;
            }
            let ps = props::read(&e.common.xdata);
            let text = |k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
            let kind = text(super::super::mepatoms::ATOM_KEY);
            if !hung(&kind) {
                continue;
            }
            let Some(class) = class_of(classes, &kind, &text("type"), &text("item")) else { continue };
            let pts = mesh_points(e);
            if !pts.is_empty() {
                let level = super::super::bspec::made_level(e).unwrap_or_default();
                out.push(Mount { level, class, item: text("item"), room: text(key::ROOM), pts, rail: None, piece: None, handle: Some(e.handle) });
            }
        }
    }
    // Devices of a kind blocked that the backing rules don't already back.
    let backed: Vec<String> = r
        .list("framing.backing")
        .iter()
        .filter_map(|x| x.get("kinds").and_then(Value::as_array).cloned())
        .flatten()
        .filter_map(|k| k.as_str().map(str::to_ascii_lowercase))
        .collect();
    for DeviceEl { level, kind, h, .. } in ctx.devices.iter().take(MAX_MOUNTS) {
        if out.len() >= MAX_MOUNTS {
            break;
        }
        if kind == "casework" || backed.iter().any(|b| b == kind) {
            continue;
        }
        let Some(e) = d.model.get(*h) else { continue };
        let item = props::read(&e.common.xdata).get("item").map(Prop::text).unwrap_or_default();
        let Some(class) = class_of(classes, kind, &kind.replace('_', " "), &item) else { continue };
        let pts = mesh_points(e);
        if !pts.is_empty() {
            out.push(Mount {
                level: level.clone(),
                class,
                item: if item.is_empty() { kind.replace('_', " ") } else { item },
                room: String::new(),
                pts,
                rail: None,
                piece: None,
                handle: Some(*h),
            });
        }
    }
    // The stairs' handrails.
    if let Some(class) = classes.iter().position(|c| c.kinds.iter().any(|k| k.eq_ignore_ascii_case("handrail"))) {
        for (level, a, b) in super::super::stairs::handrails(d).into_iter().take(MAX_MOUNTS) {
            if out.len() >= MAX_MOUNTS {
                break;
            }
            out.push(Mount {
                level,
                class,
                item: "handrail".into(),
                room: String::new(),
                pts: vec![a, b],
                rail: Some((a, b)),
                piece: None,
                handle: None,
            });
        }
    }
    out
}

// ─── Where the blocking goes ────────────────────────────────────────────────

/// Where a piece hangs on a wall: the side of the wall it is on, its span along the wall and
/// its heights there; a handrail's ends along the wall and their heights.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Contact {
    side: f64,
    s0: f64,
    s1: f64,
    z0: f64,
    z1: f64,
    slope: Option<[f64; 4]>,
}

/// How far a piece's back may stand off a wall's face (`gap`), and a handrail's centre
/// (`rail_gap`), drawing units.
#[derive(Clone, Copy, Debug)]
struct Reach {
    k: f64,
    gap: f64,
    rail_gap: f64,
}

/// Where `m` hangs on `w`, if it does: its back against one of the wall's faces (within the
/// gap) and running along it; a piece of a kind held at its ends (a rod spanning between two
/// walls) also where an end of it meets the face; a handrail running beside it.
fn contact(m: &Mount, w: &Wall, cls: &MountClass, reach: Reach) -> Option<Contact> {
    let k = reach.k;
    let tol = 0.5 * k;
    let h = w.t / 2.0;
    let frame = |p: Vec3| {
        let q = Vec2::new(p.x, p.y) - w.o;
        (q.dot(w.u), q.dot(w.n), p.z)
    };
    if let Some((a, b)) = m.rail {
        let ((sa, oa, za), (sb, ob, zb)) = (frame(a), frame(b));
        let ds = (sb - sa).abs();
        if ds < 6.0 * k || (ob - oa).abs() > 0.1 * ds + k {
            return None;
        }
        let om = (oa + ob) / 2.0;
        let clear = om.abs() - h;
        if clear < -tol || clear > reach.rail_gap || za.max(zb) <= w.zf || za.min(zb) >= w.zt {
            return None;
        }
        let (s0, s1) = (sa.min(sb).max(w.s0), sa.max(sb).min(w.s1));
        if s1 - s0 < k {
            return None;
        }
        return Some(Contact { side: om.signum(), s0, s1, z0: za.min(zb), z1: za.max(zb), slope: Some([sa, za, sb, zb]) });
    }
    let (mut smin, mut smax, mut omin, mut omax, mut zmin, mut zmax) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in m.pts.iter().take(MAX_POINTS) {
        let (s, o, z) = frame(*p);
        (smin, smax, omin, omax, zmin, zmax) = (smin.min(s), smax.max(s), omin.min(o), omax.max(o), zmin.min(z), zmax.max(z));
    }
    if !(smin.is_finite() && smax.is_finite() && omin.is_finite() && omax.is_finite() && zmin.is_finite() && zmax.is_finite()) {
        return None;
    }
    if zmax <= w.zf || zmin >= w.zt || smax <= w.s0 || smin >= w.s1 {
        return None;
    }
    let side = if omin >= h - tol && omin <= h + reach.gap {
        1.0
    } else if omax <= -h + tol && omax >= -h - reach.gap {
        -1.0
    } else {
        return None;
    };
    // Square to the wall, reaching out from it further than it is tall (a rod spanning between two
    // walls): it meets the face with its end. Anything else hangs flat on the face (a vertical
    // bar is no deeper off it than it is wide along it, but taller than both).
    let (s0, s1) = if omax - omin <= smax - smin || omax - omin < zmax - zmin {
        let c = (smin + smax) / 2.0;
        let half = ((smax - smin) / 2.0).max(k);
        (c - half, c + half)
    } else if cls.ends {
        // Its end against the face: held there, a flange's width.
        let c = (smin + smax) / 2.0;
        let half = ((smax - smin) / 2.0).max(2.0 * k);
        (c - half, c + half)
    } else {
        return None;
    };
    let (s0, s1) = (s0.max(w.s0), s1.min(w.s1));
    if s1 - s0 < 0.25 * k {
        return None;
    }
    Some(Contact { side, s0, s1, z0: zmin.max(w.zf), z1: zmax.min(w.zt), slope: None })
}

/// How far a piece's body is off a wall's nearer face in plan (0: touching or inside it).
fn face_gap(m: &Mount, w: &Wall) -> f64 {
    let n = m.pts.len().max(1) as f64;
    let c = m.pts.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + Vec2::new(p.x, p.y)) * (1.0 / n);
    let q = c - w.o;
    let s = q.dot(w.u);
    let along = if s < w.s0 {
        w.s0 - s
    } else if s > w.s1 {
        s - w.s1
    } else {
        0.0
    };
    let across = (q.dot(w.n).abs() - w.t / 2.0).max(0.0);
    (along * along + across * across).sqrt()
}

/// The stud bays round `s0`–`s1` of a wall (`studs` along it, sorted, `f` wide; its ends
/// `ends`): from the stud at or before its start to the one at or after its end, each bay the
/// clear space between two studs (at most [`MAX_BAYS`]), with the indices of its two studs.
fn bays(studs: &[(f64, usize)], f: f64, ends: (f64, f64), s0: f64, s1: f64) -> Vec<(f64, f64, [Option<usize>; 2])> {
    let first = studs.iter().rposition(|(x, _)| *x <= s0 + f / 2.0);
    let last = studs.iter().position(|(x, _)| *x >= s1 - f / 2.0);
    // The edges: the wall's end where no stud stands beyond the piece.
    let mut edges: Vec<(f64, Option<usize>)> = Vec::new();
    match first {
        Some(i) => edges.push(studs.get(i).map_or((ends.0 - f / 2.0, None), |(x, j)| (*x, Some(*j)))),
        None => edges.push((ends.0 - f / 2.0, None)),
    }
    let from = first.map_or(0, |i| i + 1);
    let to = last.unwrap_or(studs.len());
    for (x, j) in studs.iter().take(to).skip(from) {
        edges.push((*x, Some(*j)));
    }
    match last {
        Some(i) if Some(i) != first => edges.push(studs.get(i).map_or((ends.1 + f / 2.0, None), |(x, j)| (*x, Some(*j)))),
        Some(_) => {}
        None => edges.push((ends.1 + f / 2.0, None)),
    }
    edges
        .windows(2)
        .filter_map(|p| {
            let [(a, ia), (b, ib)] = p else { return None };
            let (a, b) = ((a + f / 2.0).max(ends.0), (b - f / 2.0).min(ends.1));
            (b - a > 1e-6).then_some((a, b, [*ia, *ib]))
        })
        .take(MAX_BAYS)
        .collect()
}

/// The rows of blocking (bottom, top) behind a piece across a bay `a`–`b`: a handrail's follows
/// its slope over the bay, under the rail by the kind's drop; another piece's one row across its
/// height (at least the band), or a row at its top and one at its bottom when it is taller than
/// `strip_over`.
fn rows(c: &Contact, cls: &MountClass, a: f64, b: f64, k: f64, strip_over: f64) -> Vec<(f64, f64)> {
    let band = cls.band_in.max(1.5) * k;
    let drop = cls.drop_in.max(0.0) * k;
    if let Some([sa, za, sb, zb]) = c.slope {
        let z_at = |s: f64| {
            let t = if (sb - sa).abs() > 1e-9 { ((s - sa) / (sb - sa)).clamp(0.0, 1.0) } else { 0.0 };
            za + (zb - za) * t
        };
        let (z0, z1) = (z_at(a).min(z_at(b)), z_at(a).max(z_at(b)));
        return vec![(z0 - drop - band / 2.0, z1 - drop + band / 2.0)];
    }
    let (z0, z1) = (c.z0 - drop, c.z1 - drop);
    if z1 - z0 > strip_over * k && z1 - z0 >= 2.0 * band {
        return vec![(z0, z0 + band), (z1 - band, z1)];
    }
    let mid = (z0 + z1) / 2.0;
    let half = (z1 - z0).max(band) / 2.0;
    vec![(mid - half, mid + half)]
}

/// The lumber a stud is (`2x6` of `2x6 wood stud`), if it names one.
fn lumber_of(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == ',').map(|w| w.trim().to_ascii_lowercase()).find(|w| {
        w.split_once('x')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()))
    })
}

/// Lay the blocking behind everything hung on the framed walls (`batch.framed`): `relaid`, the
/// specialties are laid again in this build (their pieces are the batch's, not the model's).
pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    if batch.framed.is_empty() {
        return;
    }
    let classes = classes(r);
    if classes.is_empty() {
        return;
    }
    let notes = Notes::of(sp);
    let upf = ctx.upf;
    let k = upf / 12.0;
    let reach = Reach {
        k,
        gap: r.num("framing.mount_blocking_face_gap_in", 2.0).clamp(0.0, 12.0) * k,
        rail_gap: r.num("framing.mount_blocking_rail_gap_in", 8.0).clamp(0.0, 24.0) * k,
    };
    let strip_over = r.num("framing.mount_blocking_strip_over_in", 16.0).max(1.0);
    let mounts = mounts(d, r, ctx, batch, &classes, want("specialties"));
    let framed = std::mem::take(&mut batch.framed);
    // The framed walls by level; each one's studs in order along it.
    let mut by_level: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, fw) in framed.iter().enumerate() {
        by_level.entry(fw.wall.level.to_ascii_lowercase()).or_default().push(i);
    }
    let studs: Vec<Vec<(f64, usize)>> = framed
        .iter()
        .map(|fw| {
            let mut s: Vec<(f64, usize)> = fw.studs.iter().copied().filter(|(x, _)| x.is_finite()).collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        })
        .collect();
    // Each bay's rows laid so far: (wall, bay start) → the pieces.
    let mut laid: HashMap<(usize, i64), Vec<usize>> = HashMap::new();
    let (mut blocked, mut on_no_wall, mut pieces, mut unnamed) = (0usize, 0usize, 0usize, 0usize);
    let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    // The first items blocked on no wall, with the nearest framed wall's face (for review).
    let mut unblocked: Vec<Value> = Vec::new();
    for m in &mounts {
        let Some(cls) = classes.get(m.class) else { continue };
        *found.entry(cls.class.clone()).or_default() += 1;
        let note = notes.naming(&cls.class, &m.level);
        if note.is_none() && !cls.always {
            unnamed += 1;
            continue;
        }
        let (src, basis) = match note {
            Some(n) => (Source::from_doc(SourceKind::Note, &format!("{} ({})", n.note, n.sheet)), format!("{}: {}", n.sheet, n.note)),
            None => {
                let why = if cls.source.is_empty() { r.source_text("framing.mount_blocking") } else { cls.source.clone() };
                (Source::from_doc(SourceKind::Default, &why), why)
            }
        };
        let mut any = false;
        let walls = by_level.get(&m.level.to_ascii_lowercase());
        for wi in walls.into_iter().flatten().take(200_000) {
            let (Some(fw), Some(st)) = (framed.get(*wi), studs.get(*wi)) else { continue };
            let w = &fw.wall;
            let Some(c) = contact(m, w, cls, reach) else { continue };
            // Across the studs' depth, where the studs stand.
            let (off, depth) = st
                .first()
                .and_then(|(_, i)| batch.pieces.get(*i))
                .and_then(|p| p.blocks.first())
                .map(|b| (((b.a + b.b) * 0.5 - w.o).dot(w.n), b.t))
                .filter(|(o, t)| o.is_finite() && t.is_finite() && *t > 0.0)
                .unwrap_or((0.0, w.t * 0.6));
            let stud = st.first().and_then(|(_, i)| batch.pieces.get(*i));
            let lumber = stud.and_then(|p| lumber_of(&p.ty).or_else(|| lumber_of(&p.item)));
            let wood = lumber.is_some() || stud.is_some_and(|p| super::walls::is_wood(r, &format!("{} {}", p.ty, p.item)));
            let (item, size) = match (&lumber, wood) {
                (Some(l), _) => (format!("{l} blocking"), l.clone()),
                (None, true) => ("2x blocking".to_string(), String::new()),
                (None, false) => (r.text("framing.mount_blocking_steel_item"), String::new()),
            };
            for (a, b, ends) in bays(st, fw.flange, (w.s0, w.s1), c.s0, c.s1) {
                for (z0, z1) in rows(&c, cls, a, b, k, strip_over) {
                    let (z0, z1) = (z0.max(w.zf), z1.min(w.zt));
                    if z1 - z0 < 0.5 * k || w.holes.iter().any(|h| h.s0 < b && h.s1 > a && h.z0 < z1 && h.z1 > z0) {
                        continue;
                    }
                    let key = (*wi, (a / k * 8.0).round() as i64);
                    // A row of this bay its band meets: the one row, grown to take both.
                    let shared = laid.get(&key).and_then(|v| {
                        v.iter()
                            .copied()
                            .find(|i| batch.pieces.get(*i).and_then(|p| p.blocks.first()).is_some_and(|bl| z0 < bl.z1 + k && z1 > bl.z0 - k))
                    });
                    if let Some(i) = shared {
                        if let Some(bl) = batch.pieces.get_mut(i).and_then(|p| p.blocks.first_mut()) {
                            (bl.z0, bl.z1) = (bl.z0.min(z0), bl.z1.max(z1));
                        }
                        any = true;
                        if let Some(mi) = m.piece {
                            batch.link(i, mi);
                        }
                        if let (Some(h), Some(p)) = (m.handle, batch.pieces.get_mut(i))
                            && !p.touches.contains(&h)
                            && p.touches.len() < 32
                        {
                            p.touches.push(h);
                        }
                        continue;
                    }
                    let mut p = fw.like.clone();
                    p.kind = "blocking";
                    p.item = item.clone();
                    p.size = size.clone();
                    p.length_ft = (b - a) / upf;
                    p.room = if m.room.is_empty() {
                        ctx.room_at(&w.level, w.at((a + b) / 2.0, c.side * (w.t / 2.0 + 1.5 * k))).map(Ctx::room_label).unwrap_or_default()
                    } else {
                        m.room.clone()
                    };
                    p.source = src.clone();
                    if note.is_some() {
                        (p.derived, p.inferred) = (Some(basis.clone()), None);
                    } else {
                        p.inferred = Some(basis.clone());
                    }
                    p = p
                        .computed("role", "mount blocking")
                        .computed("behind", cls.class.clone())
                        .computed("behind_item", m.item.chars().take(120).collect::<String>())
                        .computed("face", if c.side > 0.0 { "side 1" } else { "side 2" });
                    p.blocks = vec![w.block(a, b, off, depth, z0, z1)];
                    if let Some(h) = m.handle {
                        p.touches.push(h);
                    }
                    let bi = batch.push(p);
                    for si in ends.into_iter().flatten() {
                        batch.link(bi, si);
                    }
                    if let Some(mi) = m.piece {
                        batch.link(bi, mi);
                    }
                    laid.entry(key).or_default().push(bi);
                    pieces += 1;
                    any = true;
                }
            }
        }
        if any {
            blocked += 1;
            *by_class.entry(cls.class.clone()).or_default() += 1;
        } else {
            on_no_wall += 1;
            if unblocked.len() < 40 {
                let near = walls.into_iter().flatten().filter_map(|wi| framed.get(*wi)).map(|fw| face_gap(m, &fw.wall)).fold(f64::INFINITY, f64::min);
                let (z0, z1) = m.pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
                unblocked.push(json!({
                    key::KIND: cls.class, "item": m.item.chars().take(80).collect::<String>(), key::LEVEL: m.level, key::ROOM: m.room,
                    "framedWallsOnLevel": walls.map_or(0, Vec::len),
                    "nearestFaceIn": if near.is_finite() { json!((near / k * 10.0).round() / 10.0) } else { Value::Null },
                    "heightIn": [(z0 / k * 10.0).round() / 10.0, (z1 / k * 10.0).round() / 10.0],
                }));
            }
        }
    }
    batch.framed = framed;
    batch.checks.insert(
        "mountBlocking".into(),
        json!({
            "mounts": mounts.len(), "blocked": blocked, "onNoFramedWall": on_no_wall, "noNote": unnamed,
            "pieces": pieces, "byKind": by_class, "found": found, "notes": notes.notes.len(), "unblocked": unblocked,
        }),
    );
    if pieces > 0 {
        batch.notes.push(format!(
            "blocking behind what hangs on the walls: {pieces} pieces behind {blocked} items ({}); {on_no_wall} on no framed wall",
            by_class.iter().map(|(c, n)| format!("{n} {c}")).collect::<Vec<_>>().join(", ")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(note: &str) -> Option<BlockingNote> {
        let r = Rules::default();
        note_of(&super::super::corners::squash(note), &classes(&r), &r)
    }

    #[test]
    fn a_blocking_note_names_the_kinds_it_is_behind() {
        let n = read("2X BLOCKING AT ALL GRAB BARS, HANDRAILS, TOILET ACCESSORIES, WALL-HUNG TVS, FIRE EXTINGUISHER CABINETS AND CASEWORK")
            .expect("a note");
        for c in ["grab bar", "handrail", "toilet accessory", "tv", "fire extinguisher cabinet", "casework"] {
            assert!(n.classes.iter().any(|x| x == c), "{c}: {n:?}");
        }
        assert!(n.all, "wall-hung: {n:?}");
        let n = read("12. FURNISH BLOCKING BEHIND EVERY TOILET ACCESSORY, ALL MILLWORK/CASEWORK AND THE AV EQUIPMENT.").expect("a note");
        assert_eq!(n.classes, vec!["toilet accessory".to_string(), "casework".to_string(), "tv".to_string()], "{n:?}");
        assert!(!n.all);
        let n = read("BACKING IN STUD WALLS AT WALL-MOUNTED ITEMS SUCH AS WOODWORK AND SIGNAGE").expect("a note");
        assert!(n.all && n.classes.contains(&"casework".to_string()), "{n:?}");
    }

    #[test]
    fn a_structural_blocking_note_is_no_mount_note() {
        for note in [
            "2X BLOCKING UNDER ROOF PANEL JOINTS",
            "SOLID BLOCKING BETWEEN FLOOR JOISTS AT EACH BEARING LINE",
            "DOUBLE 2X6 BLOCKING NAILED 12\" O.C.",
            "GRAB BARS SHALL BE STAINLESS STEEL",
        ] {
            assert_eq!(read(note), None, "{note}");
        }
    }

    #[test]
    fn a_piece_is_the_kind_its_type_says() {
        let cs = classes(&Rules::default());
        let name = |i: Option<usize>| i.and_then(|i| cs.get(i)).map(|c| c.class.as_str());
        assert_eq!(name(class_of(&cs, "accessory", "grab bar", "GB-1 42\" grab bar")), Some("grab bar"));
        assert_eq!(name(class_of(&cs, "accessory", "towel bar", "TB-1")), Some("toilet accessory"));
        // A tub's wall set or curtain is no piece hung on the studs.
        assert_eq!(name(class_of(&cs, "accessory", "wall set", "bath wall set panel")), None);
        assert_eq!(name(class_of(&cs, "accessory", "shower curtain set", "shower curtain hooks")), None);
        assert_eq!(name(class_of(&cs, "casework", "casework", "wall cabinet")), Some("casework"));
        assert_eq!(name(class_of(&cs, "casework", "casework", "solid surface window sill")), None);
        assert_eq!(name(class_of(&cs, "casework", "countertop", "quartz top")), None);
        assert_eq!(name(class_of(&cs, "fire_extinguisher_cabinet", "fire extinguisher cabinet", "")), Some("fire extinguisher cabinet"));
    }

    /// A wall along x, 10' long, 4 7/8" thick (inch units), studs at 16" o.c. from its start.
    fn framed() -> (Wall, Vec<(f64, usize)>) {
        let w = Wall {
            handle: Handle(0x42),
            level: "L1".into(),
            wall_type: "P1".into(),
            o: Vec2::new(0.0, 0.0),
            u: Vec2::new(1.0, 0.0),
            n: Vec2::new(0.0, 1.0),
            s0: 0.0,
            s1: 120.0,
            t: 4.875,
            zf: 0.0,
            zt: 108.0,
            holes: Vec::new(),
        };
        let studs = (0..8).map(|i| (0.75 + 16.0 * i as f64, i)).chain(std::iter::once((119.25, 8))).collect();
        (w, studs)
    }

    fn reach() -> Reach {
        Reach { k: 1.0, gap: 2.0, rail_gap: 8.0 }
    }

    #[test]
    fn a_bar_on_a_face_is_blocked_between_the_studs_round_it() {
        let (w, studs) = framed();
        let cs = classes(&Rules::default());
        let Some(gb) = cs.iter().position(|c| c.class == "grab bar") else { panic!("a grab bar kind") };
        // A 36" grab bar from 20" to 56", its back on side 1's face, 1.5" round at 34" (its top).
        let bar = Block::new(Vec2::new(20.0, 2.4375 + 1.5), Vec2::new(56.0, 2.4375 + 1.5), 3.0, 32.5, 34.0);
        let m = Mount {
            level: "L1".into(),
            class: gb,
            item: "grab bar".into(),
            room: String::new(),
            pts: corners(&bar),
            rail: None,
            piece: None,
            handle: None,
        };
        let Some(cls) = cs.get(gb) else { panic!() };
        let c = contact(&m, &w, cls, reach()).expect("on the face");
        assert_eq!(c.side, 1.0);
        assert!((c.s0 - 20.0).abs() < 1e-6 && (c.s1 - 56.0).abs() < 1e-6, "{c:?}");
        let bs = bays(&studs, 1.5, (w.s0, w.s1), c.s0, c.s1);
        // From the stud at 16.75 to the one at 64.75: three bays.
        assert_eq!(bs.len(), 3, "{bs:?}");
        assert!((bs[0].0 - 17.5).abs() < 1e-6 && (bs[2].1 - 64.0).abs() < 1e-6, "{bs:?}");
        assert_eq!(bs[0].2, [Some(1), Some(2)]);
        // One row across its height: at least the 8" band, centred on the bar.
        let rs = rows(&c, cls, bs[0].0, bs[0].1, 1.0, 16.0);
        assert_eq!(rs.len(), 1);
        assert!(rs[0].0 <= 32.5 && rs[0].1 >= 34.0 && (rs[0].1 - rs[0].0 - 8.0).abs() < 1e-6, "{rs:?}");
        // On the other face's far side, or a foot off the wall, it hangs on nothing.
        let off = Block::new(Vec2::new(20.0, 14.0), Vec2::new(56.0, 14.0), 3.0, 32.5, 34.0);
        let m2 = Mount { pts: corners(&off), ..m.clone() };
        assert_eq!(contact(&m2, &w, cls, reach()), None);
        // An 18" vertical bar (1.5" round, 3" off the face): flat on the face, its row its height.
        let vertical = Block::new(Vec2::new(40.0, 2.4375 + 1.5), Vec2::new(41.5, 2.4375 + 1.5), 3.0, 39.0, 57.0);
        let m3 = Mount { pts: corners(&vertical), ..m.clone() };
        let c = contact(&m3, &w, cls, reach()).expect("a vertical bar on the face");
        assert!(c.s0 <= 40.0 && c.s1 >= 41.5 && (c.z0, c.z1) == (39.0, 57.0), "{c:?}");
        let rs = rows(&c, cls, 33.5, 48.0, 1.0, 16.0);
        assert_eq!(rs, vec![(39.0, 47.0), (49.0, 57.0)], "held at its top and bottom flanges");
    }

    #[test]
    fn a_tall_piece_gets_a_row_top_and_bottom_and_a_rod_its_ends() {
        let (w, _) = framed();
        let cs = classes(&Rules::default());
        let Some(acc) = cs.iter().position(|c| c.class == "toilet accessory") else { panic!() };
        let Some(cls) = cs.get(acc) else { panic!() };
        // A 30" tall mirror.
        let mirror = Block::new(Vec2::new(30.0, 2.4375 + 0.5), Vec2::new(54.0, 2.4375 + 0.5), 1.0, 40.0, 70.0);
        let m = Mount {
            level: "L1".into(),
            class: acc,
            item: "mirror".into(),
            room: String::new(),
            pts: corners(&mirror),
            rail: None,
            piece: None,
            handle: None,
        };
        let c = contact(&m, &w, cls, reach()).expect("on the face");
        let rs = rows(&c, cls, 33.0, 47.0, 1.0, 16.0);
        assert_eq!(rs, vec![(40.0, 46.0), (64.0, 70.0)]);
        // A rod square to the wall, its end against side 2's face: held at its end.
        let rod = Block::new(Vec2::new(60.0, -2.4375), Vec2::new(60.0, -62.0), 1.0, 77.5, 78.5);
        let m = Mount { pts: corners(&rod), ..m };
        let c = contact(&m, &w, cls, reach()).expect("its end");
        assert_eq!(c.side, -1.0);
        assert!(c.s0 <= 58.0 + 1e-6 && c.s1 >= 62.0 - 1e-6 && c.s1 - c.s0 < 5.0, "{c:?}");
    }

    #[test]
    fn a_handrail_beside_a_wall_is_blocked_along_its_slope() {
        let (w, studs) = framed();
        let cs = classes(&Rules::default());
        let Some(hr) = cs.iter().position(|c| c.class == "handrail") else { panic!() };
        let Some(cls) = cs.get(hr) else { panic!() };
        // A rail 3" off side 1's face, rising 34" → 82" over 8' of run.
        let (a, b) = (Vec3::new(10.0, 2.4375 + 3.0, 34.0), Vec3::new(106.0, 2.4375 + 3.0, 82.0));
        let m = Mount {
            level: "L1".into(),
            class: hr,
            item: "handrail".into(),
            room: String::new(),
            pts: vec![a, b],
            rail: Some((a, b)),
            piece: None,
            handle: None,
        };
        let c = contact(&m, &w, cls, reach()).expect("beside the wall");
        let bs = bays(&studs, 1.5, (w.s0, w.s1), c.s0, c.s1);
        assert_eq!(bs.len(), 7, "{bs:?}");
        let mut last = f64::NEG_INFINITY;
        for (sa, sb, _) in &bs {
            let rs = rows(&c, cls, *sa, *sb, 1.0, 16.0);
            let (z0, z1) = rs[0];
            // The rail's height over the bay, less the brackets' drop, inside the row.
            let at = |s: f64| 34.0 + (82.0 - 34.0) * ((s - 10.0) / 96.0).clamp(0.0, 1.0) - 2.5;
            assert!(z0 <= at(*sa) && z1 >= at(*sb), "{sa}-{sb}: {rs:?}");
            assert!(z0 > last, "rows step up the slope");
            last = z0;
        }
        // A rail across the wall (square to it) or 2' off it is beside no wall.
        let far = (Vec3::new(10.0, 30.0, 34.0), Vec3::new(106.0, 30.0, 82.0));
        assert_eq!(contact(&Mount { rail: Some(far), ..m.clone() }, &w, cls, reach()), None);
    }

    #[test]
    fn notes_keep_their_sheets_and_say_which_covers_a_kind() {
        let mut n = Notes::default();
        n.extend(vec![
            BlockingNote { sheet: "A1".into(), note: "N".into(), classes: vec!["grab bar".into()], ..BlockingNote::default() },
            BlockingNote { sheet: "A2".into(), note: "N".into(), classes: vec!["grab bar".into()], ..BlockingNote::default() },
            BlockingNote { sheet: "A3".into(), levels: vec!["L2".into()], note: "M".into(), all: true, ..BlockingNote::default() },
        ]);
        assert_eq!(n.notes.len(), 2);
        assert_eq!(n.notes[0].sheet, "A1, A2");
        assert_eq!(n.naming("grab bar", "L1").map(|x| x.note.as_str()), Some("N"));
        assert_eq!(n.naming("tv", "L1"), None);
        assert_eq!(n.naming("tv", "L2").map(|x| x.note.as_str()), Some("M"));
        assert_eq!(lumber_of("wood 2x6"), Some("2x6".into()));
        assert_eq!(lumber_of("3 5/8\" 20 ga metal stud"), None);
    }
}
