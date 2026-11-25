//! The rails a general finish note calls for on the walls of a room type (Q6914: `BUMPER ON
//! WALLS IN CORRIDOR`), read by the job into `trades.wall_notes`
//! ([`super::super::wallnotes`]).
//!
//! Each is laid the way the field runs it: continuous along every wall face of each room the note
//! names on the levels it covers, as base is laid ([`base::lay`]), broken at each door (its
//! frame's casing past the opening: the rules' `wall_rail_frame_in`), where nothing faces the
//! room and where something fixed stands against the wall under it. Its height is the note's
//! (`@ 10" AFF` to its centre, `4" HIGH`), else the rail kind's rules, said unsure; its product is
//! none the note names (`RE: MANUF.`). Derived from the note; the rule is on every run.

use super::super::wallnotes::{Docs, RailKind, WallNote, rail_kinds};
use super::*;
use cadaddy_mepfix::key;

/// Whether a note covers a room: its levels and the room types it names (all of a phrase's words
/// in the room's name, singular or plural).
fn covers(n: &WallNote, rm: &RoomEl) -> bool {
    if !n.levels.is_empty() && !n.levels.iter().any(|l| l.eq_ignore_ascii_case(&rm.level)) {
        return false;
    }
    let name: Vec<String> =
        rm.name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).take(24).collect();
    let has = |w: &str| name.iter().any(|x| x == w || *x == format!("{w}S") || (w.ends_with('Y') && *x == format!("{}IES", &w[..w.len() - 1])));
    n.rooms.iter().any(|p| {
        let words: Vec<&str> = p.split_whitespace().collect();
        !words.is_empty() && words.iter().all(|w| has(w))
    })
}

/// The rails the notes call for on the wall faces of the rooms they cover: `doors` by level, the
/// walls' faces and what stands on the floors as base meets them.
#[allow(clippy::too_many_arguments)]
pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, doors: &[(String, DoorZone)], upf: f64) {
    let docs = Docs::of(sp);
    if docs.notes.is_empty() {
        return;
    }
    let k = upf / 12.0;
    let kinds = rail_kinds(r);
    let base_rules = base::BaseRules::of(r);
    let walls = accessories::walls(d);
    let standing = base::standing(d, &base_rules);
    let frame_in = r.num("specialties.wall_rail_frame_in", 2.0).clamp(0.0, 12.0);
    let min_run_in = r.num("specialties.wall_rail_min_run_in", 6.0).clamp(0.0, 120.0);
    let bridge_in = r.num("specialties.wall_rail_bridge_in", 4.0).clamp(0.0, 12.0);
    let rule = r.source_text("specialties.wall_rail_source");
    let mut by_note: Vec<Value> = Vec::new();
    let (mut runs_laid, mut feet) = (0usize, 0.0f64);
    for n in docs.notes.iter().take(64) {
        let Some(kind) = kinds.iter().find(|x| x.kind == n.kind) else { continue };
        let rooms: Vec<&RoomEl> = ctx.rooms.iter().take(MAX_ROOMS).filter(|rm| covers(n, rm)).collect();
        // Its height: the note's centre and size, else the kind's rules.
        let size = n.height_in.unwrap_or(kind.height_in).max(0.5);
        let (bottom, top) = match n.mount_in {
            Some(c) => ((c - size / 2.0).max(0.0), c + size / 2.0),
            None => (kind.bottom_in.max(0.0), kind.bottom_in.max(0.0) + size),
        };
        let thick = kind.projection_in.max(0.125);
        let rr = base_rules.rail(top, thick, min_run_in);
        let said = format!("{} note: {}", n.sheet, n.note);
        let (mut laid_here, mut feet_here) = (0usize, 0.0f64);
        for rm in &rooms {
            let mut laid = base_of(d, rm, doors, &walls, &standing, &rr, upf);
            // One rail along a straight face: the runs the outline's corners split end to end.
            laid.runs = joined(std::mem::take(&mut laid.runs), bridge_in * k, k);
            // A run stopped by a door stops at its frame: the casing past the opening.
            for run in &mut laid.runs {
                let l = run.a.dist(run.b);
                if !(l.is_finite() && l > 1e-9) {
                    continue;
                }
                let u = (run.b - run.a) * (1.0 / l);
                let cut = frame_in * k;
                if run.ends[0] == "door" && l > 2.0 * cut {
                    run.a += u * cut;
                }
                if run.ends[1] == "door" && run.a.dist(run.b) > 2.0 * cut {
                    run.b -= u * cut;
                }
            }
            let runs: Vec<&base::Run> = laid.runs.iter().filter(|x| x.a.dist(x.b) >= min_run_in * k).collect();
            let total = runs.len();
            for (i, run) in runs.into_iter().enumerate() {
                let p = rail_piece(n, kind, rm, run, (i + 1, total), (bottom, top, thick), &said, &rule, r, upf);
                feet_here += p.length_ft;
                batch.push(p);
                laid_here += 1;
            }
        }
        runs_laid += laid_here;
        feet += feet_here;
        by_note.push(json!({
            "note": n.note.chars().take(120).collect::<String>(), "sheet": n.sheet, key::KIND: n.kind, "rooms": rooms.len(),
            "runs": laid_here, "length_ft": (feet_here * 10.0).round() / 10.0, "levels": n.levels, "levels_by": n.levels_by,
        }));
        if rooms.is_empty() {
            batch.notes.push(format!("{} ({}): no room it names ({}) is in the model on its levels", n.kind, n.sheet, n.rooms.join(", ")));
        }
    }
    batch.notes.push(format!("{runs_laid} wall rail runs ({:.0} ft) the general finish notes call for", feet));
    batch.checks.insert("wall_rails".into(), json!({"runs": runs_laid, "length_ft": (feet * 10.0).round() / 10.0, "notes": by_note}));
}

/// Most runs of one room joined.
const MAX_JOIN_RUNS: usize = 600;

/// Runs on one face line end to end (an outline's vertex along a straight wall splits base, not a
/// rail; a joint's notch in the face a rail spans): each pair facing the same way, on the same
/// line, the one's end within `bridge` of the other's start, is one run (`k` units an inch).
fn joined(mut runs: Vec<base::Run>, bridge: f64, k: f64) -> Vec<base::Run> {
    if runs.len() > MAX_JOIN_RUNS {
        return runs;
    }
    loop {
        let mut merged = false;
        'pairs: for i in 0..runs.len() {
            for j in 0..runs.len() {
                if i == j {
                    continue;
                }
                let (Some(a), Some(b)) = (runs.get(i), runs.get(j)) else { continue };
                let la = a.a.dist(a.b);
                if !(la.is_finite() && la > 1e-9) {
                    continue;
                }
                let u = (a.b - a.a) * (1.0 / la);
                let lb = b.a.dist(b.b);
                let same_way = lb > 1e-9 && ((b.b - b.a) * (1.0 / lb)).dot(u) > 0.999 && a.n.dot(b.n) > 0.999;
                let on_line = (b.a - a.a).dot(a.n).abs() <= 0.25 * k;
                let gap = (b.a - a.b).dot(u);
                if !(same_way && on_line && gap >= -k && gap <= bridge.max(k)) {
                    continue;
                }
                let (end, end_why, mut walls) = (b.b, b.ends[1].clone(), b.walls.clone());
                if let Some(a) = runs.get_mut(i) {
                    a.b = end;
                    a.ends[1] = end_why;
                    walls.retain(|w| !a.walls.contains(w));
                    a.walls.extend(walls);
                }
                runs.remove(j);
                merged = true;
                break 'pairs;
            }
        }
        if !merged {
            return runs;
        }
    }
}

/// One run of rail on a room's wall face: its body standing off the face from `bottom` to `top`
/// over the room's floor, `thick` off it (inches); what it is, where from and how sure.
#[allow(clippy::too_many_arguments)]
fn rail_piece(
    n: &WallNote,
    kind: &RailKind,
    rm: &RoomEl,
    run: &base::Run,
    (i, total): (usize, usize),
    (bottom, top, thick): (f64, f64, f64),
    said: &str,
    rule: &str,
    r: &Rules,
    upf: f64,
) -> Piece {
    let k = upf / 12.0;
    let t = thick * k;
    let item = format!("{} ({})", kind.kind, n.item.to_ascii_lowercase());
    let mut p = Piece::new("specialties", "wall_rail", item, &rm.level, Source::from_doc(SourceKind::Note, said));
    p.host = Some(rm.handle);
    p.room = Ctx::room_label(rm);
    p.ty = kind.kind.clone();
    p.size = format!("{} x {}", inches_text(top - bottom), inches_text(thick));
    p.length_ft = run.a.dist(run.b) / upf;
    p.touches = run.walls.clone();
    let (height_src, sure) = match (n.mount_in, n.height_in) {
        (Some(_), Some(_)) => (format!("the note's height ({})", n.sheet), true),
        (Some(_), None) => (format!("the note's height to its centre, the rail's own size the rules' ({})", kind.source), false),
        _ => (kind.source.clone(), false),
    };
    p = p
        .computed("run", format!("{i} of {total}"))
        .computed("ends", run.ends.join(" / "))
        .computed("bottom_in", num_text((bottom * 100.0).round() / 100.0))
        .computed("top_in", num_text((top * 100.0).round() / 100.0))
        .computed("projection_in", num_text(thick))
        .computed("height", height_src)
        .computed("rooms_rule", format!("every wall face of the rooms the note names ({}): {rule}", n.rooms.join(", ")))
        .computed(
            "product",
            if n.by_maker {
                "undefined: the note refers to the maker's (no legend, schedule or specification names it)"
            } else {
                "undefined: no legend, schedule or specification names it"
            },
        );
    if n.mount_in.is_some() {
        p = p.with("mount_rule", "the note's height is to the rail's centre", r.source("specialties.wall_rail_mount_source"));
    }
    if !n.levels_by.is_empty() {
        p = p.with("levels", n.levels_by.clone(), r.source("specialties.wall_rail_finish_plan_source"));
    }
    if !sure {
        p = p.computed("unsure", "its height and profile: no note, detail or specification gives them; check the maker's product");
    }
    p.derived = Some(format!("{said} (rule: {rule})").chars().take(400).collect());
    let off = run.n * (t / 2.0);
    p.blocks.push(Block::new(run.a + off, run.b + off, t, rm.z + bottom * k, rm.z + top * k));
    p
}
