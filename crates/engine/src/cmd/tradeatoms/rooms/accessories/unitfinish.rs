//! What comes with a room's tubs and showers (Q6850), built where the trade would install it:
//!
//! - a bath or shower unit bought with its own walls (its schedule row or approved cut sheet says
//!   so: `3 WALLS`, a wall set, a tub/shower module; [`super::super::super::super::plumbproducts`]
//!   reads how many and how tall) has them: one panel on the wall behind it and one on each end
//!   wall beside it, from the floor to the walls' height, on the room side of each wall face;
//! - a tub or shower with a shower head and no door or glass enclosure has a curtain set: the
//!   curtain, its liner and its hooks along the rod line across its open side (where the shower
//!   rod goes, end wall to end wall), from just under the rod down to the tub's rim.
//!
//! Each piece says where it went and why: the walls derived from the documents that say the unit
//! has them, the curtain set inferred by the trade's practice (rules data,
//! `specialties.unit_walls` and `specialties.curtain_set`), with the fixture it belongs to.

use super::*;
use cadaddy_mepfix::key;

/// Most fixtures one room's parts are laid for.
const MAX_ROOM_FIXTURES: usize = 32;

/// A part of a curtain set (rules data): which part, what it is bought as, how far out from the
/// rod line it hangs (inches, into the room positive) and how thick it is.
struct SetPart {
    part: String,
    item: String,
    out_in: f64,
    thick_in: f64,
}

fn set_parts(r: &Rules) -> Vec<SetPart> {
    r.get("specialties.curtain_set")
        .and_then(|v| v.get("parts"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(|p| {
            Some(SetPart {
                part: p.get("part")?.as_str()?.to_string(),
                item: p.get("item")?.as_str()?.to_string(),
                out_in: num(p, "out_in").unwrap_or(0.0),
                thick_in: num(p, "thick_in").filter(|t| *t > 0.0).unwrap_or(0.125),
            })
        })
        .collect()
}

/// A number of the curtain set's or unit walls' rules.
fn rule_num(r: &Rules, section: &str, key: &str, dflt: f64) -> f64 {
    r.get(&format!("specialties.{section}")).and_then(|v| num(v, key)).filter(|v| v.is_finite()).unwrap_or(dflt)
}

/// The words of one of those rules' lists, upper case.
fn rule_words(r: &Rules, section: &str, key: &str) -> Vec<String> {
    upper_words(r.get(&format!("specialties.{section}")).and_then(|v| v.get(key)))
}

/// The walls each bath or shower unit comes with and the curtain sets of the tubs and showers
/// without a door, in every room of the model (Q6850). Counts for the build's checks.
pub(in super::super) fn fixture_parts(r: &Rules, ctx: &Ctx, among: &Among, batch: &mut Batch, k: f64) -> Value {
    let wall_fixtures = rule_words(r, "unit_walls", "fixtures");
    let wall_thick = rule_num(r, "unit_walls", "thick_in", 0.25);
    let wall_item = r.get("specialties.unit_walls").and_then(|v| v.get("item")).and_then(Value::as_str).unwrap_or("wall set panel").to_string();
    let set_fixtures = rule_words(r, "curtain_set", "fixtures");
    let shower_words = rule_words(r, "curtain_set", "shower_words");
    let enclosed_words = rule_words(r, "curtain_set", "enclosed_words");
    let rod_front = rule_num(r, "curtain_set", "rod_front_in", -2.0);
    let rod_height = rule_num(r, "curtain_set", "rod_height_in", 78.0);
    let hooks_in = rule_num(r, "curtain_set", "hooks_in", 3.0);
    let hooks_per = rule_num(r, "curtain_set", "hooks_per_set", 12.0);
    let parts = set_parts(r);
    let set_why = r.source_text("specialties.curtain_set");
    let walls_why = r.source_text("specialties.unit_walls");
    // The rod's height: the sheets' mounting note for a shower rod, else the rules'.
    // The rod's height: the shower rod's own (the sheets' mounting note naming it, else its
    // kind's rule), else the curtain set's rule.
    let (rod_in, rod_src) = match kinds(r).iter().find(|kd| kd.kind == "shower rod") {
        Some(kd) => {
            let (h, _, src) = height_of(kd, among.notes, false);
            (h, src)
        }
        None => (rod_height, format!("rule: {set_why}")),
    };
    let lower = |v: &[String]| v.iter().map(|w| w.to_ascii_lowercase()).collect::<Vec<_>>();
    let (wall_fixtures, set_fixtures) = (lower(&wall_fixtures), lower(&set_fixtures));
    let mut seen: BTreeSet<Handle> = BTreeSet::new();
    let (mut units, mut panels, mut sets, mut enclosed) = (0usize, 0usize, 0usize, 0usize);
    for rm in ctx.rooms.iter().take(MAX_ROOMS) {
        let here = among.in_room(rm);
        if here.is_empty() {
            continue;
        }
        let walls = among.room_walls(rm, k);
        for f in here.into_iter().take(MAX_ROOM_FIXTURES) {
            // A fixture by two rooms (its number and its outline) is laid once.
            if !seen.insert(f.handle) {
                continue;
            }
            let Some(fr) = frame(f, &among.fk, &walls, k, among.reach_in) else { continue };
            let label = Ctx::room_label(rm);
            let fixture_text = if f.mark.is_empty() { f.text.trim().to_string() } else { format!("{} ({})", f.text.trim(), f.mark) };
            // Its own walls.
            if let Some((n, h_in, h_why)) = f.surround.as_ref().filter(|_| wall_fixtures.contains(&f.kind)) {
                let z0 = f.z0;
                let z1 = z0 + h_in * k;
                let t = wall_thick * k;
                let base = fr.back.o + fr.back.u * fr.centre_s;
                let half = fr.width / 2.0;
                // Its back from end wall to end wall (where they close its ends), on the back face.
                let end = |dir: f64| {
                    let p = base + fr.back.u * (dir * half);
                    fr.sides
                        .iter()
                        .filter(|w| w.n.dot(fr.back.u) * dir < 0.0)
                        .map(|w| (w.out(p), w))
                        .filter(|(d, _)| d.abs() <= 12.0 * k)
                        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                };
                let (left, right) = (end(-1.0), end(1.0));
                let pa = left.map_or(base - fr.back.u * half, |(_, w)| w.foot(base - fr.back.u * half));
                let pb = right.map_or(base + fr.back.u * half, |(_, w)| w.foot(base + fr.back.u * half));
                let off = fr.back.n * (t / 2.0);
                let mut blocks: Vec<(&str, Block, Option<Handle>)> = vec![("back", Block::new(pa + off, pb + off, t, z0, z1), fr.back.wall)];
                // Its ends: the end walls that close it, as many as it comes with (the back first),
                // each from the back out to its front.
                let ends: Vec<(&Face, Vec2)> = [left.map(|(_, w)| (w, pa)), right.map(|(_, w)| (w, pb))].into_iter().flatten().collect();
                for (w, a) in ends.into_iter().take((*n as usize).saturating_sub(1)) {
                    let b = a + fr.back.n * fr.front;
                    let off = w.n * (t / 2.0);
                    blocks.push(("end", Block::new(a + off, b + off, t, z0, z1), w.wall));
                }
                units += 1;
                for (part, block, wall) in blocks {
                    let mut p = Piece::new(
                        "specialties",
                        "accessory",
                        format!("{} {wall_item} ({part})", if f.mark.is_empty() { "tub/shower" } else { f.mark.as_str() }),
                        &rm.level,
                        Source::from_doc(SourceKind::Schedule, &format!("{fixture_text}: its schedule row and submittal")),
                    );
                    p.host = Some(f.handle);
                    p.room = label.clone();
                    p.qty = 1.0;
                    p.ty = "wall set".into();
                    p.length_ft = block.a.dist(block.b) / k / 12.0;
                    p.area_sf = p.length_ft * h_in / 12.0;
                    p = p
                        .computed("part", part.to_string())
                        .computed("fixture", fixture_text.clone())
                        .computed("mark", f.mark.clone())
                        .computed("height", format!("{} in from the floor ({h_why})", num_text(*h_in)))
                        .computed(
                            "position",
                            format!("on the wall {} the tub, the room side of its face", if part == "back" { "behind" } else { "at the end of" }),
                        );
                    p.derived = Some(format!("the unit comes with {n} walls ({}); {walls_why}", f.words.trim()).chars().take(240).collect());
                    if let Some(w) = wall {
                        p.touches.push(w);
                    }
                    p.touches.push(f.handle);
                    p.blocks.push(block);
                    batch.push(p);
                    panels += 1;
                }
            }
            // Its curtain set: a shower over it and no door or glass round it.
            if !set_fixtures.contains(&f.kind) || parts.is_empty() {
                continue;
            }
            let words = padded(&format!("{} {}", f.text, f.words));
            let shower = f.kind == "shower" || shower_words.iter().any(|w| words.contains(&padded(w)));
            if !shower {
                continue;
            }
            if enclosed_words.iter().any(|w| words.contains(&padded(w))) {
                enclosed += 1;
                continue;
            }
            let pl = Place { at: f.kind.clone(), wall: "front".into(), front_in: Some(rod_front), ..Place::default() };
            let Some(sp) = spot(&pl, &fr, &walls, k) else { continue };
            let Some((a, b)) = sp.span else { continue };
            let rod = rm.z + rod_in * k;
            let top = rod - hooks_in * k;
            let rim = f.z1.max(rm.z);
            if top <= rim {
                continue;
            }
            for part in &parts {
                let off = sp.face.n * (part.out_in * k);
                let (z0, z1) = if part.part == "hooks" { (top, rod) } else { (rim, top) };
                let block = Block::new(a + off, b + off, part.thick_in * k, z0, z1);
                let mut p = Piece::new("specialties", "accessory", part.item.clone(), &rm.level, r.source("specialties.curtain_set"));
                p.host = Some(f.handle);
                p.room = label.clone();
                p.qty = if part.part == "hooks" { hooks_per.max(1.0) } else { 1.0 };
                p.ty = "shower curtain set".into();
                p.length_ft = a.dist(b) / k / 12.0;
                p = p
                    .computed("part", part.part.clone())
                    .computed("fixture", fixture_text.clone())
                    .computed("position", format!("{} on the rod line ({} in from the floor, {rod_src})", sp.how, num_text(rod_in)))
                    .computed(
                        "height",
                        format!("{} to {} in from the floor", num_text(((z0 - rm.z) / k).round()), num_text(((z1 - rm.z) / k).round())),
                    );
                p.inferred = Some(format!("{}: {set_why}", fixture_text).chars().take(240).collect());
                if let Some(w) = sp.face.wall {
                    p.touches.push(w);
                }
                p.touches.push(f.handle);
                p.blocks.push(block);
                batch.push(p);
            }
            sets += 1;
        }
    }
    json!({"units_with_walls": units, "wall_panels": panels, "curtain_sets": sets, "enclosed": enclosed})
}

/// A built window: its element, level and box.
struct Win {
    handle: Handle,
    level: String,
    lo: [f64; 3],
    hi: [f64; 3],
    /// Its level's stacking move: its place on its floor's plan is its place less it.
    off: Vec2,
}

impl Win {
    fn centre(&self) -> Vec2 {
        Vec2::new((self.lo[0] + self.hi[0]) / 2.0, (self.lo[1] + self.hi[1]) / 2.0)
    }
    /// How far a plan point is from its box.
    fn dist(&self, p: Vec2) -> f64 {
        let dx = (self.lo[0] - p.x).max(p.x - self.hi[0]).max(0.0);
        let dy = (self.lo[1] - p.y).max(p.y - self.hi[1]).max(0.0);
        dx.hypot(dy)
    }
}

fn windows(d: &Drawing) -> Vec<Win> {
    d.model
        .iter()
        .filter(|e| super::super::super::super::wallgen::made_as(e).as_deref() == Some("window"))
        .take(MAX_FIXTURES)
        .filter_map(|e| {
            let (lo, hi) = super::super::super::super::fieldview::mesh_box(e)?;
            let level = super::super::super::super::bspec::made_level(e).unwrap_or_default();
            Some(Win { handle: e.handle, level, lo, hi, off: super::super::super::super::bspec::stacked_by(e) })
        })
        .collect()
}

/// How far a plan point is from a room's outline.
fn from_outline(p: Vec2, outline: &[Vec2]) -> f64 {
    let n = outline.len();
    (0..n)
        .filter_map(|i| {
            let (a, b) = (*outline.get(i)?, *outline.get((i + 1) % n)?);
            let ab = b - a;
            let l2 = ab.dot(ab);
            let u = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            Some(p.dist(a + ab * u))
        })
        .fold(f64::INFINITY, f64::min)
}

fn centroid(outline: &[Vec2]) -> Vec2 {
    let n = outline.len().max(1) as f64;
    outline.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / n)
}

/// How far a wall face runs along its line (its own reach in `face`'s terms, low and high): the
/// faces of the walls on the same line, facing the same way, end to end with it (a wall built in
/// pieces, at its joints and openings, is one face to a panel laid on it), gaps up to 2 in.
fn wall_line(face: &Face, walls: &[Wall], k: f64) -> (f64, f64) {
    let mut spans: Vec<(f64, f64)> = walls
        .iter()
        .filter(|w| w.u.dot(face.u).abs() > 0.99)
        .map(|w| Face::of(w, face.o + face.n * (12.0 * k)))
        .filter(|f| f.n.dot(face.n) > 0.99 && face.out(f.o).abs() <= 1.0 * k)
        .map(|f| {
            let (a, b) = (face.s(f.o + f.u * f.s0), face.s(f.o + f.u * f.s1));
            (a.min(b), a.max(b))
        })
        .take(256)
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut lo, mut hi) = (face.s0.min(face.s1), face.s0.max(face.s1));
    // Grow from its own span both ways while a span touches it.
    loop {
        let before = (lo, hi);
        for (a, b) in &spans {
            if *a <= hi + 2.0 * k && *b >= lo - 2.0 * k {
                lo = lo.min(*a);
                hi = hi.max(*b);
            }
        }
        if (lo, hi) == before {
            break;
        }
    }
    (lo, hi)
}

/// The room element of a code's room: by its number (else the label the job gave it), on its
/// level where several rooms carry it (the job names a level by its sheets' code, `1`, the
/// model by its name, `Level 1`).
fn room_of<'a>(ctx: &'a Ctx, v: &Value) -> Option<&'a RoomEl> {
    let room = v.get(key::ROOM).and_then(Value::as_str).unwrap_or_default().trim();
    let level = v.get(key::LEVEL).and_then(Value::as_str).unwrap_or_default().trim().to_ascii_uppercase();
    if room.is_empty() {
        return None;
    }
    let named: Vec<&RoomEl> = ctx
        .rooms
        .iter()
        .filter(|rm| rm.number.trim().eq_ignore_ascii_case(room) || Ctx::room_label(rm).trim().eq_ignore_ascii_case(room))
        .take(64)
        .collect();
    let on_level = |rm: &&RoomEl| {
        let l = rm.level.trim().to_ascii_uppercase();
        l == level || l.split_whitespace().last() == Some(level.as_str())
    };
    match named.as_slice() {
        [one] => Some(*one),
        _ => named.iter().copied().find(|rm| on_level(rm)),
    }
}

/// The finish and accessory codes the typical units' sheets tag (Q6850, read by the job into
/// `trades.unit_codes`), each built in its rooms where the trade installs it:
///
/// - a window sill at each window its code stands at in a room (the code's point laid into the
///   room from the typical's view; the nearest code a window has is its), and, in a room of the
///   type whose view did not lie on it, at each of its windows: its top at the window's sill, its
///   back on the window's frame, its front the rules' overhang past the wall's room face;
/// - a backsplash over the counter run of each room of the type (the casework built there, else
///   a run centred on its kitchen sink as long as the elevation's band runs, else the rules'
///   usual one), between the heights the elevation dimensions round its code (else the rules').
///
/// Counts for the build's checks, with the codes not built and why.
pub(in super::super) fn unit_codes(d: &Drawing, sp: &BuildingSpec, ctx: &Ctx, among: &Among, batch: &mut Batch, k: f64) -> Value {
    let Some(codes) = sp.trades.get("unit_codes") else { return json!({"read": 0}) };
    let rules = super::super::super::super::guided::unit_codes::code_rules();
    let kind = |name: &str| rules.kinds.iter().find(|x| x.kind == name);
    let wins = windows(d);
    let mut left: Vec<String> = Vec::new();
    let (mut sills, mut splashes) = (0usize, 0usize);
    // Window sills: every window of each room of a type the typical calls for them in (a code
    // its finish plan prints, its sheet's note), each marked with the nearest code laid into the
    // room within reach of it.
    let plan: Vec<&Value> = codes.get("plan").and_then(Value::as_array).into_iter().flatten().take(400).collect();
    let near_room = |w: &Win, rm: &RoomEl| w.level.eq_ignore_ascii_case(&rm.level) && from_outline(w.centre(), &rm.outline) <= 18.0 * k;
    let mut mark_of: BTreeMap<Handle, (f64, usize)> = BTreeMap::new();
    for (gi, g) in plan.iter().enumerate() {
        let Some(kr) = g.get(key::KIND).and_then(Value::as_str).and_then(kind).filter(|kr| kr.at == "window") else { continue };
        let reach = if kr.reach_in > 0.0 { kr.reach_in } else { 30.0 } * k;
        for rv in g.get("rooms").and_then(Value::as_array).into_iter().flatten().take(2_000) {
            let Some(rm) = room_of(ctx, rv) else { continue };
            let Some(p) = rv.get("plan_at").and_then(Value::as_array).and_then(|a| Some(Vec2::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?))) else {
                continue;
            };
            // (The code's point is on its floor's plan; a window's there is its place less its
            // level's stacking move.)
            let near = wins
                .iter()
                .filter(|w| near_room(w, rm))
                .map(|w| (w.dist(p + w.off), w.handle))
                .filter(|(dd, _)| *dd <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((dd, wh)) = near
                && mark_of.get(&wh).is_none_or(|m| dd < m.0)
            {
                mark_of.insert(wh, (dd, gi));
            }
        }
    }
    // A code a legend calls a sill marks the windows it stands by; of the codes only a note tells
    // (every code of its sheet), the one standing by the most windows is the sill's, and only it.
    let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, gi) in mark_of.values() {
        if let Some(g) = plan.get(*gi).filter(|g| g.get("by").and_then(Value::as_str) == Some("note")) {
            *votes.entry(g.get("code").and_then(Value::as_str).unwrap_or_default()).or_default() += 1;
        }
    }
    let noted = votes.iter().max_by_key(|(_, n)| **n).map(|(c, _)| (*c).to_string());
    mark_of.retain(|_, (_, gi)| {
        plan.get(*gi)
            .is_some_and(|g| g.get("by").and_then(Value::as_str) == Some("legend") || g.get("code").and_then(Value::as_str) == noted.as_deref())
    });
    // The sill's code of each typical sheet one stood by a window from: the typical's, so every
    // window of its type's rooms takes it (a room its view lies on turned another way still has
    // the typical's sill).
    let mut sheet_mark: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for (_, gi) in mark_of.values() {
        if let Some(g) = plan.get(*gi) {
            let sheet = g.get("sheet").and_then(Value::as_str).unwrap_or_default().to_string();
            let code = g.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
            if !code.is_empty() {
                sheet_mark.entry(sheet).or_insert((*gi, code));
            }
        }
    }
    // And of each other typical sheet printing the set's sill code (it stood by no window there:
    // its view laid turned): the same code is the same sill.
    for (gi, g) in plan.iter().enumerate() {
        let code = g.get("code").and_then(Value::as_str).unwrap_or_default();
        if !code.is_empty() && Some(code) == noted.as_deref() {
            let sheet = g.get("sheet").and_then(Value::as_str).unwrap_or_default().to_string();
            sheet_mark.entry(sheet).or_insert((gi, code.to_string()));
        }
    }
    // (window, the entry it is built by, its mark.)
    let mut fill: Vec<(Handle, usize, Option<String>)> = Vec::new();
    for (gi, g) in plan.iter().enumerate() {
        if g.get(key::KIND).and_then(Value::as_str).and_then(kind).is_none_or(|kr| kr.at != "window") {
            continue;
        }
        for rv in g.get("type_rooms").and_then(Value::as_array).into_iter().flatten().take(2_000) {
            let Some(rm) = room_of(ctx, rv) else { continue };
            for w in wins.iter().filter(|w| near_room(w, rm)) {
                if fill.iter().any(|f| f.0 == w.handle) {
                    continue;
                }
                match mark_of.get(&w.handle).and_then(|m| plan.get(m.1).map(|mg| (m.1, mg))) {
                    Some((mi, mg)) => {
                        let code = mg.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
                        fill.push((w.handle, mi, (!code.is_empty()).then_some(code)));
                    }
                    None => match sheet_mark.get(g.get("sheet").and_then(Value::as_str).unwrap_or_default()) {
                        Some((mi, code)) => fill.push((w.handle, *mi, Some(code.clone()))),
                        None => fill.push((w.handle, gi, None)),
                    },
                }
            }
        }
    }
    let walls_of = |level: &str| among.walls.get(&level.to_ascii_lowercase()).cloned().unwrap_or_default();
    for (wh, gi, mark) in fill {
        let (Some(g), Some(w)) = (plan.get(gi), wins.iter().find(|w| w.handle == wh)) else { continue };
        let Some(kr) = g.get(key::KIND).and_then(Value::as_str).and_then(kind) else { continue };
        // Its room: the one whose outline it stands on.
        let Some(rm) = ctx
            .rooms
            .iter()
            .filter(|rm| rm.level.eq_ignore_ascii_case(&w.level))
            .map(|rm| (from_outline(w.centre(), &rm.outline), rm))
            .filter(|(dd, _)| *dd <= 18.0 * k)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
        else {
            continue;
        };
        let (dx, dy) = (w.hi[0] - w.lo[0], w.hi[1] - w.lo[1]);
        let (u, width, thick) = if dx >= dy { (Vec2::new(1.0, 0.0), dx, dy) } else { (Vec2::new(0.0, 1.0), dy, dx) };
        let c = w.centre();
        let n = u.perp();
        let n = if (centroid(&rm.outline) - c).dot(n) >= 0.0 { n } else { n * -1.0 };
        let frame_off = thick / 2.0;
        // The wall's room face: the farthest face along the window on its room side, in reach.
        let face_off = walls_of(&w.level)
            .iter()
            .filter(|f| f.u.dot(u).abs() > 0.95)
            .filter_map(|f| {
                let off = (f.a - c).dot(n);
                let s0 = (f.a - c).dot(u);
                let s1 = s0 + f.len * f.u.dot(u);
                let covers = s0.min(s1) <= width / 2.0 && s0.max(s1) >= -width / 2.0;
                (covers && off >= frame_off - 0.5 * k && off <= 18.0 * k).then_some(off)
            })
            .max_by(f64::total_cmp);
        let overhang = kr.overhang_in.max(0.0) * k;
        let depth = (face_off.map_or(0.0, |o| o - frame_off) + overhang).max(kr.min_depth_in.max(1.0) * k);
        let t = if kr.thick_in > 0.0 { kr.thick_in } else { 0.75 } * k;
        let top = w.lo[2];
        let mid = c + n * (frame_off + depth / 2.0);
        let block = Block::new(mid - u * (width / 2.0), mid + u * (width / 2.0), depth, top - t, top);
        let code = mark.clone().unwrap_or_default();
        let material = g.get("material").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
        let said = g.get("said").and_then(Value::as_str).unwrap_or_default();
        let item = format!("{code} {}{}", if material.is_empty() { String::new() } else { format!("{material} ") }, kr.item).trim().to_string();
        let mut p = Piece::new("specialties", "casework", item, &rm.level, Source::from_doc(SourceKind::Print, said));
        p.host = Some(w.handle);
        p.room = Ctx::room_label(rm);
        p.qty = 1.0;
        p.ty = "window sill".into();
        p.length_ft = width / k / 12.0;
        let view = g.get("view").and_then(Value::as_str).unwrap_or_default();
        let where_from = match &mark {
            Some(c) => format!("at the window; {c} is the sill's code its type's typical prints at its window ({view})"),
            None => format!("at each window of the room: its type's sheet calls for window sills ({view}); no code stands by this window"),
        };
        p = p
            .computed("mark", code.to_string())
            .computed("window", w.handle.hex())
            .computed("depth_in", num_text((depth / k * 100.0).round() / 100.0))
            .computed("position", where_from)
            .computed("height", format!("its top at the window's sill, {} in from the floor", num_text(((top - rm.z) / k * 100.0).round() / 100.0)));
        p.derived = Some(format!("{said}; {}", kr.basis).chars().take(240).collect());
        p.touches.push(w.handle);
        p.blocks.push(block);
        batch.push(p);
        sills += 1;
    }
    // Backsplashes over each room's counter run.
    let fixtures_of = |rm: &RoomEl| among.in_room(rm);
    for g in codes.get("elevation").and_then(Value::as_array).into_iter().flatten().take(400) {
        let Some(kr) = g.get(key::KIND).and_then(Value::as_str).and_then(kind).filter(|kr| kr.at == "counter") else { continue };
        let code = g.get("code").and_then(Value::as_str).unwrap_or_default();
        let said = g.get("said").and_then(Value::as_str).unwrap_or_default();
        let band = g.get("band_in").and_then(Value::as_array).and_then(|b| Some((b.first()?.as_f64()?, b.get(1)?.as_f64()?)));
        let (lo_in, hi_in, band_said) = match band {
            Some((a, b)) if b > a => (a, b, g.get("band_by").and_then(Value::as_str).unwrap_or_default().to_string()),
            _ => (
                kr.band_in.first().copied().unwrap_or(36.0),
                kr.band_in.get(1).copied().unwrap_or(54.0),
                format!("no height dimensioned round it: {}", kr.basis),
            ),
        };
        let width_in = g.get("width_in").and_then(Value::as_f64).filter(|w| w.is_finite() && *w > 0.0);
        let t = if kr.thick_in > 0.0 { kr.thick_in } else { 0.125 } * k;
        for rv in g.get("type_rooms").and_then(Value::as_array).into_iter().flatten().take(2_000) {
            let Some(rm) = room_of(ctx, rv) else { continue };
            let walls = among.room_walls(rm, k);
            // The counter run: the room's counter casework, else a run on its kitchen sink.
            let counters: Vec<([f64; 3], [f64; 3])> = d
                .model
                .iter()
                .filter(|e| super::super::super::super::furniture::trade_of(e) == Some("cabinets"))
                .take(MAX_ELEMENTS)
                .filter(|e| {
                    let ps = props::read(&e.common.xdata);
                    let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default().to_ascii_lowercase();
                    kr.counter_kinds.iter().any(|x| x.eq_ignore_ascii_case(&kind))
                        && super::super::super::super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(&rm.level))
                })
                .filter_map(|e| super::super::super::super::fieldview::mesh_box(e))
                .filter(|(lo, hi)| cadaddy_geom::point_in_polygon(&rm.outline, Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0)))
                .take(64)
                .collect();
            let run: Option<(Face, f64, f64, String, Option<Handle>)> = if !counters.is_empty() {
                let lo = counters.iter().fold([f64::INFINITY; 2], |a, (l, _)| [a[0].min(l[0]), a[1].min(l[1])]);
                let hi = counters.iter().fold([f64::NEG_INFINITY; 2], |a, (_, h)| [a[0].max(h[0]), a[1].max(h[1])]);
                let c = Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
                let long = if hi[0] - lo[0] >= hi[1] - lo[1] { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
                let half_deep = (long.perp().x.abs() * (hi[0] - lo[0]) + long.perp().y.abs() * (hi[1] - lo[1])) / 2.0;
                walls
                    .iter()
                    .filter(|w| w.u.dot(long).abs() > 0.95)
                    .map(|w| Face::of(w, c))
                    .filter(|f| f.covers(f.s(c), 2.0 * k) && (f.out(c) - half_deep).abs() <= 6.0 * k)
                    .min_by(|a, b| a.out(c).total_cmp(&b.out(c)))
                    .map(|f| {
                        let (s0, s1) = [Vec2::new(lo[0], lo[1]), Vec2::new(hi[0], hi[1])]
                            .iter()
                            .map(|p| f.s(*p))
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, s| (a.0.min(s), a.1.max(s)));
                        (f, s0, s1, "over the counter run the room's casework makes".to_string(), None)
                    })
            } else {
                fixtures_of(rm).into_iter().filter(|f| f.kind == "sink").find_map(|f| {
                    let fr = frame(f, &among.fk, &walls, k, among.reach_in)?;
                    let len = width_in.or_else(|| (kr.run_in > 0.0).then_some(kr.run_in))? * k;
                    let (olo, ohi) =
                        rm.outline.iter().map(|p| fr.back.s(*p)).fold((f64::INFINITY, f64::NEG_INFINITY), |a, s| (a.0.min(s), a.1.max(s)));
                    let (along_lo, along_hi) = wall_line(&fr.back, &walls, k);
                    let (flo, fhi) = (along_lo.max(olo), along_hi.min(ohi));
                    let s0 = (fr.centre_s - len / 2.0).max(flo);
                    let s1 = (s0 + len).min(fhi);
                    let how = match width_in {
                        Some(w) => {
                            format!("over the counter run at its kitchen sink ({}), {} in as the elevation's band runs", f.text.trim(), num_text(w))
                        }
                        None => format!(
                            "over the counter run at its kitchen sink ({}), the usual {} in run: no casework built and no band width measured",
                            f.text.trim(),
                            num_text(kr.run_in)
                        ),
                    };
                    (s1 > s0).then_some((fr.back, s0, s1, how, Some(f.handle)))
                })
            };
            let Some((face, s0, s1, how, fixture)) = run else {
                left.push(format!("{code} in {}: no counter casework or kitchen sink in the room", Ctx::room_label(rm)));
                continue;
            };
            let off = face.n * (t / 2.0);
            let (a, b) = (face.o + face.u * s0 + off, face.o + face.u * s1 + off);
            let block = Block::new(a, b, t, rm.z + lo_in * k, rm.z + hi_in * k);
            let material = g.get("material").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
            let item = format!("{code} {}{}", if material.is_empty() { String::new() } else { format!("{material} ") }, kr.item).trim().to_string();
            let mut p = Piece::new("specialties", "wall_panel", item, &rm.level, Source::from_doc(SourceKind::Print, said));
            p.host = Some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = 1.0;
            p.ty = "backsplash".into();
            p.length_ft = a.dist(b) / k / 12.0;
            p.area_sf = p.length_ft * (hi_in - lo_in) / 12.0;
            p = p
                .computed("mark", code.to_string())
                .computed("position", how)
                .computed("height", format!("{} to {} in from the floor ({band_said})", num_text(lo_in), num_text(hi_in)));
            p.derived = Some(format!("{said}; {}", kr.basis).chars().take(240).collect());
            if let Some(w) = face.wall {
                p.touches.push(w);
            }
            if let Some(f) = fixture {
                p.touches.push(f);
            }
            p.blocks.push(block);
            batch.push(p);
            splashes += 1;
        }
    }
    // Thresholds in the door openings their codes' leaders end in.
    let (thresholds, by_hardware) = door_codes(d, ctx, &plan, &rules, batch, &mut left, k);
    if !left.is_empty() {
        batch.notes.push(format!(
            "{} typical units' finish codes not built: {}",
            left.len(),
            left.iter().take(12).cloned().collect::<Vec<_>>().join("; ")
        ));
    }
    json!({
        "window_sills": sills, "backsplashes": splashes, "thresholds": thresholds, "thresholds_in_hardware_sets": by_hardware,
        "not_built": left.iter().take(40).collect::<Vec<_>>()
    })
}

/// A built door's opening as a threshold fills it: its door, level, middle on the wall's line,
/// the unit along the wall and square to it, its width (jamb to jamb), half the wall's depth, its
/// floor, and its level's stacking move (its place on its floor's plan is its place less it).
struct Opening {
    door: Handle,
    number: String,
    level: String,
    mid: Vec2,
    along: Vec2,
    normal: Vec2,
    width: f64,
    half: f64,
    z0: f64,
    off: Vec2,
}

impl Opening {
    /// How far a plan point (on its floor's plan) is from the opening's line, jamb to jamb.
    fn dist(&self, p: Vec2) -> f64 {
        let q = p + self.off - self.mid;
        let s = q.dot(self.along).clamp(-self.width / 2.0, self.width / 2.0);
        q.dist(self.along * s)
    }
}

fn openings(d: &Drawing, k: f64) -> Vec<Opening> {
    // The walls' boxes by level: an opening is as deep as the wall it is in.
    let mut walls: BTreeMap<String, Vec<super::super::super::walls::WBox>> = BTreeMap::new();
    let mut n = 0usize;
    for e in d.model.iter().filter(|e| super::super::super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_ELEMENTS) {
        let EntityKind::Mesh(own) = &e.kind else { continue };
        let level = super::super::super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase();
        // Its body without the cuts of things set through it (Q6989).
        let filled = super::super::super::walls::recut::layout_mesh(e);
        let m = filled.as_ref().unwrap_or(own);
        let bs = super::super::super::walls::boxes(m).unwrap_or_else(|| super::super::super::walls::extents_box(m).into_iter().collect());
        n += bs.len();
        walls.entry(level).or_default().extend(bs);
        if n >= MAX_ELEMENTS {
            break;
        }
    }
    d.model
        .iter()
        .filter(|e| super::super::super::super::wallgen::made_as(e).as_deref() == Some("door"))
        .take(MAX_ELEMENTS)
        .filter_map(|e| {
            let f = super::super::super::super::wallgen::door_faces(e)?;
            let (lo, _) = super::super::super::super::fieldview::mesh_box(e)?;
            let along = f.normal.perp();
            let ok = f.mid.is_finite() && along.is_finite() && along.len() > 0.5 && f.width > 0.0 && f.half.is_finite() && lo[2].is_finite();
            let number = props::read(&e.common.xdata).get("number").map(Prop::text).unwrap_or_default();
            let level = super::super::super::super::bspec::made_level(e).unwrap_or_default();
            // The wall each jamb stands in: a box along the opening, its line through it, holding
            // the point just past a jamb (its depth; else the door's frame's).
            let jambs = [f.mid + along * (f.width / 2.0 + 2.0 * k), f.mid - along * (f.width / 2.0 + 2.0 * k)];
            let depth = walls
                .get(&level.to_ascii_lowercase())
                .into_iter()
                .flatten()
                .filter(|w| {
                    let len = w.a.dist(w.b);
                    if !(len > 1e-9 && w.t > 0.0 && w.t.is_finite()) {
                        return false;
                    }
                    let u = (w.b - w.a) * (1.0 / len);
                    u.dot(along).abs() > 0.99
                        && jambs.iter().any(|p| {
                            let s = (*p - w.a).dot(u);
                            s >= -k && s <= len + k && (*p - w.a).cross(u).abs() <= w.t / 2.0 + 0.5 * k
                        })
                })
                .map(|w| w.t)
                .max_by(f64::total_cmp);
            let half = depth.map_or(f.half.max(0.0), |t| t / 2.0);
            ok.then(|| Opening {
                door: e.handle,
                number: number.trim().chars().take(24).collect(),
                level,
                mid: f.mid,
                along,
                normal: f.normal,
                width: f.width,
                half,
                z0: lo[2],
                off: super::super::super::super::bspec::stacked_by(e),
            })
        })
        .collect()
}

/// The room on each side of an opening (`k` units an inch): the smallest room whose outline holds
/// a point just past the wall's face that way (a room traced round another holds it too).
fn sides<'a>(o: &Opening, ctx: &'a Ctx, k: f64) -> [Option<&'a RoomEl>; 2] {
    [1.0, -1.0].map(|sgn| room_at(o, ctx, sgn, o.half + 6.0 * k))
}

/// The smallest room of the opening's level holding the point `past` off its middle on side `sgn`.
fn room_at<'a>(o: &Opening, ctx: &'a Ctx, sgn: f64, past: f64) -> Option<&'a RoomEl> {
    let p = o.mid + o.normal * (sgn * past);
    ctx.rooms
        .iter()
        .filter(|rm| rm.level.eq_ignore_ascii_case(&o.level) && rm.outline.len() >= 3)
        .filter(|rm| cadaddy_geom::point_in_polygon(&rm.outline, p))
        .min_by(|a, b| cadaddy_geom::shoelace(&a.outline).abs().total_cmp(&cadaddy_geom::shoelace(&b.outline).abs()))
}

/// What is past an opening from a room on one side of it (none: the room is on neither side, or
/// on both); the far side's room, if one. Each side is looked at just past the wall's face and past
/// the door's swing (a room traced round the swing on the other side holds the near point too).
fn far_side<'a>(o: &Opening, rm: &RoomEl, ctx: &'a Ctx, k: f64) -> Option<Option<&'a RoomEl>> {
    let (near, deep) = (o.half + 6.0 * k, o.half + o.width + 6.0 * k);
    let side = |sgn: f64| (room_at(o, ctx, sgn, near), room_at(o, ctx, sgn, deep));
    let s = [side(1.0), side(-1.0)];
    let is = |x: Option<&RoomEl>| x.is_some_and(|x| x.handle == rm.handle);
    let has = |i: usize| s.get(i).is_some_and(|(a, b)| is(*a) || is(*b));
    let into = |i: usize| s.get(i).is_some_and(|(_, b)| is(*b));
    let mine = match (has(0), has(1)) {
        (true, false) => 0,
        (false, true) => 1,
        (true, true) if into(0) && !into(1) => 0,
        (true, true) if into(1) && !into(0) => 1,
        _ => return None,
    };
    let (a, b) = *s.get(1 - mine)?;
    Some(if is(a) { b.filter(|b| !is(Some(*b))) } else { a })
}

/// How a threshold's door was found: the code's own point in it, the room's door leading where
/// the tagged one does, the door nearest a room traced short of it, or a variant type's room.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reached {
    Tagged,
    Door,
    Nearest,
    Variant,
}

/// A door is taken for a room traced short of its wall within this many feet of the room (looked
/// at every 6 in straight in from the door).
const SHORT_ROOM_REACH_FT: f64 = 12.0;

/// Why a variant type's room gets its base type's door item.
fn r_variant() -> &'static str {
    "a variant of a typical type (its name the type's words and more: an accessible or wider unit) is finished as the type is where its own plans say nothing else (the corridor-to-unit transition is the same floor change)"
}

/// A room name's words (upper case, letters and digits), as a type is told by them.
fn name_words(name: &str) -> BTreeSet<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_ascii_uppercase)
        .take(12)
        .collect()
}

/// What a door leads to from a room, as the typical's door is told from the room's others: a
/// guest room or unit (the connecting door), else the far room's name words (`CORRIDOR`: the
/// entry), else outside (no room).
fn leads_to(far: Option<&RoomEl>) -> String {
    match far {
        Some(rm) if rm.guest => "a guest room".into(),
        Some(rm) => {
            let words: Vec<String> =
                rm.name.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| w.len() >= 2).map(str::to_ascii_uppercase).take(6).collect();
            if words.is_empty() { "an unnamed room".into() } else { words.join(" ") }
        }
        None => "outside".into(),
    }
}

/// The codes of the typical units' finish plans that stand in a door's opening (a threshold), each
/// built in the opening of every room of its type the typical's door is: the door its code's point
/// (its leader's tip) falls in where the view lies on a room, and in each room of the type the
/// door that leads where that one does (the corridor: the entry; another guest room: the
/// connecting door). One per opening (a pair of leaves, a door between two rooms of the type);
/// a door whose hardware set already holds a threshold keeps that one (the code marks it).
/// Counts built and left to the hardware.
fn door_codes(
    d: &Drawing,
    ctx: &Ctx,
    plan: &[&Value],
    rules: &super::super::super::super::guided::unit_codes::CodeRules,
    batch: &mut Batch,
    left: &mut Vec<String>,
    k: f64,
) -> (usize, usize) {
    let kind = |name: &str| rules.kinds.iter().find(|x| x.kind == name && x.at == "door");
    if !plan.iter().any(|g| g.get(key::KIND).and_then(Value::as_str).and_then(kind).is_some()) {
        return (0, 0);
    }
    let ops = openings(d, k);
    // The doors whose hardware set's threshold is built already (a re-lay of these trades only).
    let hardware: BTreeSet<String> = d
        .model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:threshold") && e.common.xdata.iter().any(|t| t.value == "trade:openings"))
        .take(MAX_ELEMENTS)
        .filter_map(|e| props::read(&e.common.xdata).get(key::HOST).map(|p| p.text().trim().to_ascii_uppercase()))
        .collect();
    let (mut built, mut in_hardware) = (0usize, 0usize);
    let mut done: Vec<(String, Vec2)> = Vec::new();
    // The rooms of every type a door code is read for (a variant with its own is not another's).
    let coded: BTreeSet<Handle> = plan
        .iter()
        .filter(|g| g.get(key::KIND).and_then(Value::as_str).and_then(kind).is_some())
        .flat_map(|g| g.get("type_rooms").and_then(Value::as_array).into_iter().flatten().take(2_000))
        .filter_map(|rv| room_of(ctx, rv).map(|rm| rm.handle))
        .collect();
    for g in plan {
        let Some(kr) = g.get(key::KIND).and_then(Value::as_str).and_then(kind) else { continue };
        let code = g.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
        let said = g.get("said").and_then(Value::as_str).unwrap_or_default().to_string();
        let view = g.get("view").and_then(Value::as_str).unwrap_or_default();
        let reach = if kr.reach_in > 0.0 { kr.reach_in } else { 30.0 } * k;
        // Where the view lies on a room: the opening its point falls in (or is nearest within
        // reach of), and where that door leads.
        let mut tagged: Vec<(usize, Handle)> = Vec::new();
        let mut leads: BTreeMap<String, usize> = BTreeMap::new();
        for rv in g.get("rooms").and_then(Value::as_array).into_iter().flatten().take(2_000) {
            let Some(rm) = room_of(ctx, rv) else { continue };
            let Some(p) = rv.get("plan_at").and_then(Value::as_array).and_then(|a| Some(Vec2::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?))) else {
                continue;
            };
            let near = ops
                .iter()
                .enumerate()
                .filter(|(_, o)| o.level.eq_ignore_ascii_case(&rm.level))
                .map(|(i, o)| (o.dist(p), i))
                .filter(|(dd, _)| *dd <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, i)) = near else { continue };
            let Some(o) = ops.get(i) else { continue };
            // (its room is the one it opens from; the far side is the other)
            let Some(far) = far_side(o, rm, ctx, k) else { continue };
            tagged.push((i, rm.handle));
            *leads.entry(leads_to(far)).or_default() += 1;
        }
        let Some(to) = leads.iter().max_by_key(|(_, n)| **n).map(|(t, _)| t.clone()) else {
            left.push(format!("{code}: its point falls in no door's opening in a room its view lies on ({view})"));
            continue;
        };
        // Every room of the type (and of its variants no door code of their own is read for:
        // `SINGLE Q ADA` of `SINGLE Q`): its doors that lead there (and the tagged ones).
        let mut at: Vec<(usize, Handle, Reached)> = tagged.iter().map(|(i, h)| (*i, *h, Reached::Tagged)).collect();
        let type_rooms: Vec<&RoomEl> =
            g.get("type_rooms").and_then(Value::as_array).into_iter().flatten().take(2_000).filter_map(|rv| room_of(ctx, rv)).collect();
        let words = type_rooms.first().map(|rm| name_words(&rm.name)).unwrap_or_default();
        let variants: Vec<&RoomEl> = ctx
            .rooms
            .iter()
            .filter(|rm| !coded.contains(&rm.handle) && !words.is_empty())
            .filter(|rm| {
                let w = name_words(&rm.name);
                w != words && words.iter().all(|x| w.contains(x))
            })
            .take(2_000)
            .collect();
        for (rm, variant) in type_rooms.iter().map(|rm| (*rm, false)).chain(variants.iter().map(|rm| (*rm, true))) {
            let mut found = false;
            for (i, o) in ops.iter().enumerate().filter(|(_, o)| o.level.eq_ignore_ascii_case(&rm.level)) {
                let Some(far) = far_side(o, rm, ctx, k) else { continue };
                if leads_to(far) == to {
                    found = true;
                    if !at.iter().any(|(j, ..)| *j == i) {
                        at.push((i, rm.handle, if variant { Reached::Variant } else { Reached::Door }));
                    }
                }
            }
            // A room traced short of the wall its door is in (its entry hall left out): the door
            // that leads there from no room, the first room straight in from it this one.
            if !found {
                let near = ops
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.level.eq_ignore_ascii_case(&rm.level))
                    .filter_map(|(i, o)| {
                        let [a, b] = sides(o, ctx, k);
                        let sgn = match (a, b) {
                            (Some(x), None) if leads_to(Some(x)) == to => -1.0,
                            (None, Some(y)) if leads_to(Some(y)) == to => 1.0,
                            _ => return None,
                        };
                        let steps = (SHORT_ROOM_REACH_FT * 2.0) as usize;
                        let first = (1..=steps).find_map(|j| room_at(o, ctx, sgn, o.half + j as f64 * 6.0 * k).map(|x| (j, x)))?;
                        (first.1.handle == rm.handle).then_some((first.0, i))
                    })
                    .min_by_key(|x| x.0);
                if let Some((_, i)) = near
                    && !at.iter().any(|(j, ..)| *j == i)
                {
                    at.push((i, rm.handle, if variant { Reached::Variant } else { Reached::Nearest }));
                }
            }
        }
        let material = g.get("material").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
        let by = g.get("by").and_then(Value::as_str).unwrap_or_default();
        let t = if kr.thick_in > 0.0 { kr.thick_in } else { 0.5 } * k;
        for (i, rh, reached) in at {
            let Some(o) = ops.get(i) else { continue };
            // One per opening: a pair of leaves, or the same door reached from both its rooms.
            if done.iter().any(|(lv, m)| lv.eq_ignore_ascii_case(&o.level) && m.dist(o.mid) <= o.half.max(6.0 * k)) {
                continue;
            }
            done.push((o.level.clone(), o.mid));
            let pair = ops.iter().filter(|x| x.level.eq_ignore_ascii_case(&o.level) && x.mid.dist(o.mid) <= o.half.max(6.0 * k));
            if pair.map(|x| x.door.hex()).any(|h| hardware.contains(&h)) {
                in_hardware += 1;
                continue;
            }
            let Some(rm) = ctx.rooms.iter().find(|x| x.handle == rh) else { continue };
            let item = match (material.is_empty(), by) {
                (false, _) => format!("{code} {material} {}", kr.item),
                (true, "letters") => format!("{code} {} (product undefined)", kr.item),
                _ => format!("{code} {}", kr.item),
            };
            let mut p = Piece::new("specialties", "threshold", item.trim().to_string(), &o.level, Source::from_doc(SourceKind::Print, &said));
            p.host = Some(o.door);
            p.room = Ctx::room_label(rm);
            p.qty = 1.0;
            p.ty = kr.item.clone();
            p.size = format!("{} x {} x {}", inches_text(o.width / k), inches_text(2.0 * o.half / k), inches_text(t / k));
            p.length_ft = o.width / k / 12.0;
            let how = match reached {
                Reached::Tagged => format!("in the door's opening its code's leader ends in ({view}), jamb to jamb and through the wall's depth"),
                Reached::Door => format!(
                    "in the room's door leading to {to}: the door its type's typical tags {code} at ({view}), jamb to jamb and through the wall's depth"
                ),
                Reached::Nearest => format!(
                    "in the door leading to {to} nearest the room (its outline stops short of the door's wall): the door its type's typical tags {code} at ({view})"
                ),
                Reached::Variant => format!(
                    "in the room's door leading to {to}: a variant of the type whose typical tags {code} there ({view}); its own plans print no such code"
                ),
            };
            p = p
                .computed("mark", code.clone())
                .computed("door", if o.number.is_empty() { o.door.hex() } else { o.number.clone() })
                .computed("leads_to", to.clone())
                .computed("position", how)
                .computed("height", format!("on the finished floor, {} high", inches_text(t / k)));
            if material.is_empty() {
                p = p.computed(
                    "product",
                    if by == "letters" { "undefined: no legend row, schedule or specification names it" } else { "the legend row names no material" },
                );
            }
            if reached == Reached::Variant {
                p = p.computed("unsure", format!("its own type's plans print no threshold code; the base type's typical tags {code} at this door"));
                p.inferred = Some(format!("{said}; {}; {}", r_variant(), kr.basis).chars().take(300).collect());
            } else {
                p.derived = Some(format!("{said}; {}", kr.basis).chars().take(240).collect());
            }
            p.touches.push(o.door);
            p.touches.push(rm.handle);
            p.blocks.push(Block::new(o.mid - o.along * (o.width / 2.0), o.mid + o.along * (o.width / 2.0), 2.0 * o.half, o.z0, o.z0 + t));
            batch.push(p);
            built += 1;
        }
    }
    (built, in_hardware)
}

/// A door's hardware set and its finish code's threshold are one threshold (Q6914): where the
/// openings laid one in a door the finish plan's code put one in too, the hardware's stays and
/// carries the code (its product is the set's); the code's is not laid. After both layouts.
pub(in super::super) fn one_threshold_a_door(batch: &mut Batch) {
    // (each hardware threshold by its door and the middle of its body: a pair of leaves is one
    // opening, its set's threshold on either leaf)
    let mid = |p: &Piece| p.blocks.first().map(|b| (b.a.mid(b.b), b.t.max(b.a.dist(b.b) / 2.0), b.z0));
    let hardware: Vec<(usize, Handle, Vec2, f64, f64)> = batch
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| p.trade == "openings" && p.kind == "threshold")
        .filter_map(|(i, p)| {
            let (m, r, z) = mid(p)?;
            Some((i, p.host?, m, r, z))
        })
        .collect();
    if hardware.is_empty() {
        return;
    }
    let mut marks: Vec<(usize, String, String)> = Vec::new();
    for p in batch.pieces.iter_mut().filter(|p| p.trade == "specialties" && p.kind == "threshold" && !p.blocks.is_empty()) {
        let Some((m, r, z)) = mid(p) else { continue };
        let same =
            |(_, h, hm, hr, hz): &&(usize, Handle, Vec2, f64, f64)| Some(*h) == p.host || (hm.dist(m) <= r.max(*hr) && (hz - z).abs() <= r.max(*hr));
        let Some(&(hi, ..)) = hardware.iter().find(same) else { continue };
        let mark = p.extra.iter().find(|(k, _, _)| *k == "mark").map(|(_, v, _)| v.clone()).unwrap_or_default();
        marks.push((hi, mark, p.item.clone()));
        // (a piece with no body makes no element: the indices of the batch stay)
        p.blocks.clear();
    }
    let n = marks.len();
    for (hi, mark, item) in marks {
        if let Some(h) = batch.pieces.get_mut(hi) {
            let taken = std::mem::take(h);
            *h = taken.computed("mark", mark).computed(
                "finish_code",
                format!("{item}: the finish plan's code at this door is the hardware set's threshold (one threshold an opening)"),
            );
        }
    }
    if n > 0 {
        batch.notes.push(format!("{n} finish-plan threshold codes marked on their doors' hardware-set thresholds (one threshold an opening)"));
    }
}
