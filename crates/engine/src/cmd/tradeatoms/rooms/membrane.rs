//! Where a gypsum ceiling's layers go (Q6776): a ceiling fastened to the framing over it
//! (directly, or on resilient, hat or furring channel) is stacked from the underside of that
//! framing down, layer by layer in the order it is installed: the channel, then board layer 1,
//! layer 2… The room's finished ceiling is the underside of the last layer. Only a suspended
//! ceiling (main runners, hangers) is hung from the ceiling height; its last layer's underside
//! is then that height.
//!
//! The framing is the floors' and roof's members as the build lays them out (the joists of the
//! floor over the room, the trusses' bottom chords at their bearing), so the board and the
//! members it is screwed to come from the same documents and rules. Where the stack and the
//! room's ceiling height disagree, the sheets keep both: the design height beside the height as
//! built, with the change and the rule.

use super::super::walls::heads::Over;
use super::*;
use cadaddy_walk3d::{AssemblyLayer, CeilingType};

/// Most channel rows laid across one ceiling, and most pieces of one ceiling's channel.
const MAX_ROWS: usize = 4_000;
const MAX_CHANNEL: usize = 20_000;

/// A board layer as installed.
#[derive(Clone, Debug)]
pub(super) struct Board {
    pub material: String,
    pub th_in: f64,
    pub src: Source,
}

/// What the boards are fastened through to the framing: resilient, hat or furring channel, wood
/// furring.
#[derive(Clone, Debug)]
pub(super) struct Spacer {
    pub material: String,
    pub depth_in: f64,
    pub spacing_in: Option<f64>,
    pub src: Source,
}

/// A gypsum ceiling's build-up: its boards in the order they are installed (layer 1 next to the
/// framing or the channel), the channel, and whether it hangs from a suspension system.
#[derive(Clone, Debug, Default)]
pub(super) struct BuildUp {
    pub boards: Vec<Board>,
    pub spacer: Option<Spacer>,
    /// Hung from a suspension system (main runners, hangers): set at the ceiling height.
    pub suspended: Option<String>,
}

fn upper(l: &AssemblyLayer) -> String {
    l.material.to_ascii_uppercase()
}

/// A layer the boards are fastened through (channel, furring, framing), not a board.
fn is_spacer(l: &AssemblyLayer) -> bool {
    !super::is_board(l) && (matches!(l.category.as_str(), "furring" | "framing") || ["CHANNEL", "FURRING"].iter().any(|w| upper(l).contains(w)))
}

impl BuildUp {
    /// A ceiling type's build-up. Its layers are listed from the room's face up (the ceiling
    /// legend's order) unless its channel or framing comes first (listed from the framing down);
    /// either way the boards come out in installed order.
    pub(super) fn of_type(t: &CeilingType, src: &Source, r: &Rules) -> BuildUp {
        let layers: Vec<&AssemblyLayer> = t.layers.iter().take(12).collect();
        let first_board = layers.iter().position(|l| super::is_board(l));
        let first_spacer = layers.iter().position(|l| is_spacer(l));
        let top_down = matches!((first_spacer, first_board), (Some(s), Some(b)) if s < b);
        let mut boards: Vec<Board> = layers
            .iter()
            .filter(|l| super::is_board(l))
            .map(|l| Board { material: l.material.clone(), th_in: l.thickness_in.clamp(0.25, 2.0), src: src.clone() })
            .collect();
        if !top_down {
            boards.reverse();
        }
        let words = r.words("drywall.ceiling_suspended_words");
        let says = |text: &str| {
            let u = text.to_ascii_uppercase();
            words.iter().find(|w| !w.trim().is_empty() && u.contains(w.as_str())).cloned()
        };
        let suspended = layers
            .iter()
            .filter(|l| is_spacer(l))
            .find_map(|l| says(&l.material).map(|w| format!("its {} ({w})", l.material)))
            .or_else(|| says(&t.description).map(|w| format!("its description ({w})")));
        let spacer = layers.iter().filter(|l| is_spacer(l)).find(|l| says(&l.material).is_none()).map(|l| {
            let depth = if l.thickness_in.is_finite() && l.thickness_in > 0.0 { l.thickness_in } else { super::super::walls::layer_depth(l) };
            Spacer {
                material: l.material.clone(),
                depth_in: depth.clamp(0.0, 4.0),
                spacing_in: l.spacing_in.or_else(|| super::super::walls::text_spacing(&l.material)).filter(|v| v.is_finite() && *v > 0.0),
                src: src.clone(),
            }
        });
        BuildUp { boards, spacer, suspended }
    }

    /// The rules' boards, nothing else.
    pub(super) fn of_boards(boards: Vec<Board>) -> BuildUp {
        BuildUp { boards, spacer: None, suspended: None }
    }

    /// The boards' thickness, inches.
    pub(super) fn boards_in(&self) -> f64 {
        self.boards.iter().map(|b| b.th_in).sum()
    }

    /// The channel's depth, inches.
    pub(super) fn spacer_in(&self) -> f64 {
        self.spacer.as_ref().map_or(0.0, |s| s.depth_in)
    }
}

/// How a ceiling hangs.
#[derive(Clone, Debug)]
pub(super) struct Hang {
    /// Fastened to the framing over it: the lowest member's bottom over the ceiling (sheet
    /// units), its item. None: hung at the ceiling height.
    pub under: Option<(f64, String)>,
    /// The members' way in plan (a unit vector), when members are over it.
    pub members_way: Option<Vec2>,
    /// The room's ceiling height (sheet units): the built ceiling's.
    pub design: f64,
    /// Why it hangs where it does, for the pieces.
    pub why: String,
    pub src: Source,
    /// The board's top (layer 1's top) for a sheet over plan box `a`–`c`, sheet units, and the
    /// window the members over it are looked for in.
    window: (f64, f64),
    k: f64,
    spacer_in: f64,
    boards_in: f64,
}

/// The members over plan box `lo`–`hi` whose bottom is in `window` (sheet units) and that
/// overlap `polys` (the ceiling's faces) in plan.
fn members_over<'a>(over: &'a Over, polys: &[Vec<Vec2>], lo: Vec2, hi: Vec2, window: (f64, f64)) -> Vec<&'a Member> {
    let cy = (lo.y + hi.y) / 2.0;
    let b = Block::new(Vec2::new(lo.x, cy), Vec2::new(hi.x, cy), (hi.y - lo.y).max(1e-6), window.0, window.1);
    over.hit(&b, 0.0)
        .into_iter()
        .filter(|m| matches!(m.kind, "joist" | "truss") && m.z0 >= window.0 && m.z0 <= window.1)
        .filter(|m| polys.iter().any(|p| meets(m.a, m.b, p, lo, hi)))
        .collect()
}

/// Whether segment `a`–`b`, kept to box `lo`–`hi`, passes over polygon `p`.
fn meets(a: Vec2, b: Vec2, p: &[Vec2], lo: Vec2, hi: Vec2) -> bool {
    let d = b - a;
    let l = d.len();
    if !(l.is_finite() && l > 1e-9) {
        return cadaddy_geom::point_in_polygon(p, a);
    }
    let u = d * (1.0 / l);
    // The member's span inside the box, then inside the polygon.
    let in_box = |t: f64| {
        let q = a + u * t;
        q.x >= lo.x - 1e-6 && q.x <= hi.x + 1e-6 && q.y >= lo.y - 1e-6 && q.y <= hi.y + 1e-6
    };
    geo::inside_spans(p, a, u).into_iter().any(|(t0, t1)| {
        let (t0, t1) = (t0.max(0.0), t1.min(l));
        t1 > t0 + 1e-6 && (0..=8).any(|i| in_box(t0 + (t1 - t0) * f64::from(i) / 8.0))
    })
}

/// The way most of `ms` run (by length; a unit vector), when any has a length.
fn way_of(ms: &[&Member]) -> Option<Vec2> {
    // Directions folded to a half turn: summed at twice their angle.
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for m in ms {
        let d = m.b - m.a;
        let l = d.len();
        if !(l.is_finite() && l > 1e-9) {
            continue;
        }
        let a = 2.0 * d.y.atan2(d.x);
        c += l * a.cos();
        s += l * a.sin();
    }
    if c.hypot(s) < 1e-9 {
        return None;
    }
    let a = s.atan2(c) / 2.0;
    Some(Vec2::new(a.cos(), a.sin()))
}

/// Feet and inches above a level's floor: `8'-10 3/4"`.
pub(super) fn ft_in(inches: f64) -> String {
    if !inches.is_finite() {
        return "?".into();
    }
    let sixteenths = (inches.abs() * 16.0).round() as i64;
    let (ft, rest) = (sixteenths / 192, sixteenths % 192);
    let sign = if inches < 0.0 && sixteenths > 0 { "-" } else { "" };
    let i = inches_text(rest as f64 / 16.0);
    format!("{sign}{ft}'-{}", if i.is_empty() { "0\"".into() } else { i })
}

/// How a gypsum ceiling at `z` (its room's ceiling height, sheet units) with faces `polys` hangs:
/// fastened to the framing over it when its type isn't suspended and that framing is within the
/// rules' reach of it (a rated membrane's reach is the longer one), else at `z`. `floor`: the
/// level's floor (sheet units), for the heights it says.
#[allow(clippy::too_many_arguments)]
pub(super) fn hang(polys: &[Vec<Vec2>], z: f64, floor: f64, bu: &BuildUp, rated: bool, over: &Over, r: &Rules, k: f64) -> Hang {
    let (boards_in, spacer_in) = (bu.boards_in(), bu.spacer_in());
    let reach_key = if rated { "drywall.ceiling_rated_reach_in" } else { "drywall.ceiling_fastened_reach_in" };
    let reach = r.num(reach_key, if rated { 24.0 } else { 6.0 }).clamp(0.0, 120.0);
    // The members whose bottom is near where the stack's top would be: from `reach` under the
    // room's ceiling height to `reach` over the top of its channel.
    let window = (z - reach * k, z + (boards_in + spacer_in + reach) * k);
    let base = Hang {
        under: None,
        members_way: None,
        design: z,
        why: String::new(),
        src: r.source("drywall.ceiling_under_framing"),
        window,
        k,
        spacer_in,
        boards_in,
    };
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flatten().copied());
    let found = if b.is_empty() { Vec::new() } else { members_over(over, polys, b.min, b.max, window) };
    let members_way = way_of(&found);
    let lowest = found.iter().min_by(|a, b| a.z0.total_cmp(&b.z0));
    let aff = |v: f64| ft_in((v - floor) / k);
    if let Some(why) = &bu.suspended {
        return Hang {
            members_way,
            why: format!("suspended ({why}): hung at the room's ceiling height {}, the last layer's underside", aff(z)),
            src: r.source("drywall.ceiling_suspended_words"),
            ..base
        };
    }
    let on = r.get("drywall.ceiling_under_framing").and_then(Value::as_bool).unwrap_or(true);
    match lowest {
        Some(m) if on => {
            let channel = bu.spacer.as_ref().map(|s| format!(", less {} {}", inches_text(s.depth_in), s.material)).unwrap_or_default();
            Hang {
                under: Some((m.z0, m.item.clone())),
                members_way,
                why: format!(
                    "fastened to the framing over it: stacked from the underside of the {} ({}, {} above the floor){channel}, layer by layer down",
                    m.kind,
                    m.item,
                    aff(m.z0)
                ),
                ..base
            }
        }
        _ => Hang {
            members_way,
            why: format!(
                "{}: its last layer's underside at the room's ceiling height {}",
                if on { format!("no floor or roof framing within {}\" of it", num_text(reach)) } else { "the rule is off".into() },
                aff(z)
            ),
            ..base
        },
    }
}

impl Hang {
    /// Layer 1's top for a sheet over plan box `a`–`c` (sheet units): under the lowest member
    /// over it less the channel, else under the ceiling's lowest; hung: the boards over `design`.
    pub(super) fn top_at(&self, over: &Over, polys: &[Vec<Vec2>], a: Vec2, c: Vec2) -> f64 {
        let Some((under, _)) = &self.under else { return self.design + self.boards_in * self.k };
        let (lo, hi) = (Vec2::new(a.x.min(c.x), a.y.min(c.y)), Vec2::new(a.x.max(c.x), a.y.max(c.y)));
        let here = members_over(over, polys, lo, hi, self.window).into_iter().map(|m| m.z0).reduce(f64::min).unwrap_or(*under);
        here - self.spacer_in * self.k
    }

    /// The finished ceiling (the last layer's underside) over the whole ceiling, sheet units.
    pub(super) fn face(&self) -> f64 {
        match &self.under {
            Some((u, _)) => u - (self.spacer_in + self.boards_in) * self.k,
            None => self.design,
        }
    }
}

/// The channel (or furring) of a ceiling as pieces: rows across the members over it (along the
/// ceiling's long way where none is found) at its spacing, each row cut from stock, under the
/// framing. How many pieces.
#[allow(clippy::too_many_arguments)]
pub(super) fn channel(
    polys: &[Vec<Vec2>],
    bu: &BuildUp,
    hang: &Hang,
    r: &Rules,
    level: &str,
    room: &str,
    host: Handle,
    upf: f64,
    batch: &mut Batch,
) -> usize {
    let Some(sp) = &bu.spacer else { return 0 };
    let k = upf / 12.0;
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flatten().copied());
    if b.is_empty() || upf.is_nan() || upf <= 0.0 {
        return 0;
    }
    // The members' way: rows run across it. None: the members span the ceiling's short way.
    let way = hang.members_way.unwrap_or(if b.max.x - b.min.x >= b.max.y - b.min.y { Vec2::new(0.0, 1.0) } else { Vec2::new(1.0, 0.0) });
    let along = way.perp();
    let (spacing, sp_src) = match sp.spacing_in {
        Some(v) => (v, sp.src.clone()),
        None => (r.num("drywall.ceiling_channel_spacing_in", 16.0), r.source("drywall.ceiling_channel_spacing_in")),
    };
    let step = spacing.clamp(8.0, 48.0) * k;
    let corners = [b.min, Vec2::new(b.max.x, b.min.y), b.max, Vec2::new(b.min.x, b.max.y)];
    let (s0, s1) = corners.iter().map(|p| p.dot(way)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let first = r.num("drywall.ceiling_channel_from_wall_in", 6.0).clamp(0.0, 24.0).min(spacing / 2.0) * k;
    let top = hang.under.as_ref().map_or(hang.design + hang.boards_in * k + sp.depth_in * k, |(u, _)| *u);
    let stock = r.num("drywall.ceiling_channel_stock_ft", 12.0).clamp(4.0, 24.0);
    let mut n = 0usize;
    let mut s = s0 + first;
    let mut rows = 0usize;
    while s < s1 - 1e-6 && rows < MAX_ROWS && n < MAX_CHANNEL {
        let p0 = way * s;
        let spans: Vec<(f64, f64)> = geo::merge(polys.iter().flat_map(|p| geo::inside_spans(p, p0, along)).collect());
        for (t0, t1) in spans {
            let mut ta = t0;
            for (len, cut) in geo::stock_cuts((t1 - t0) / upf, stock) {
                let tb = (ta + len * upf).min(t1);
                let mut p = Piece::new("framing", "furring", sp.material.clone(), level, sp.src.clone());
                p.host = Some(host);
                p.room = room.to_string();
                p.size = inches_text(sp.depth_in);
                p.length_ft = len;
                p = p
                    .with("spacing_in", num_text(spacing), sp_src.clone())
                    .with("hung_from", hang.why.clone(), hang.src.clone())
                    .computed("cut", if cut { "true" } else { "false" })
                    .computed("face", "ceiling");
                p.blocks.push(Block::new(p0 + along * ta, p0 + along * tb, 1.5 * k, top - sp.depth_in.max(0.25) * k, top));
                batch.push(p);
                n += 1;
                ta = tb;
            }
        }
        s += step;
        rows += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::CeilingKind;

    fn layer(m: &str, t: f64, cat: &str, spacing: Option<f64>) -> AssemblyLayer {
        AssemblyLayer { material: m.into(), thickness_in: t, category: cat.into(), spacing_in: spacing, ..AssemblyLayer::default() }
    }

    fn ty(layers: Vec<AssemblyLayer>, desc: &str) -> CeilingType {
        CeilingType { name: "C1".into(), description: desc.into(), kind: CeilingKind::Gypsum, layers, ..CeilingType::default() }
    }

    #[test]
    fn a_build_up_comes_out_in_installed_order_either_way_it_is_listed() {
        let r = Rules::default();
        let src = Source::computed();
        // From the room's face up (the legend's order): the face board last installed.
        let up = ty(
            vec![
                layer("5/8\" Type X face", 0.625, "board", None),
                layer("1/2\" first board", 0.5, "board", None),
                layer("1/2\" resilient channel @ 24\" o.c.", 0.5, "furring", None),
            ],
            "1 HR FLOOR/CEILING",
        );
        let b = BuildUp::of_type(&up, &src, &r);
        assert_eq!(b.boards.iter().map(|x| x.material.as_str()).collect::<Vec<_>>(), vec!["1/2\" first board", "5/8\" Type X face"]);
        let sp = b.spacer.as_ref().map(|s| (s.depth_in, s.spacing_in));
        assert_eq!(sp, Some((0.5, Some(24.0))), "the channel and its spacing from its words: {b:?}");
        assert!(b.suspended.is_none());
        assert!((b.boards_in() - 1.125).abs() < 1e-9 && (b.spacer_in() - 0.5).abs() < 1e-9);
        // From the framing down: as listed.
        let down = ty(
            vec![
                layer("7/8\" hat channel", 0.875, "furring", Some(16.0)),
                layer("1/2\" first board", 0.5, "board", None),
                layer("5/8\" Type X face", 0.625, "board", None),
            ],
            "",
        );
        let b = BuildUp::of_type(&down, &src, &r);
        assert_eq!(b.boards.first().map(|x| x.material.as_str()), Some("1/2\" first board"));
        assert_eq!(b.spacer.as_ref().and_then(|s| s.spacing_in), Some(16.0));
    }

    #[test]
    fn a_ceiling_on_main_runners_is_suspended() {
        let r = Rules::default();
        let t = ty(
            vec![
                layer("5/8\" gypsum board", 0.625, "board", None),
                layer("7/8\" furring channel @ 16\" o.c.", 0.875, "furring", Some(16.0)),
                layer("1 1/2\" cold-rolled main runners @ 48\" o.c.", 1.5, "framing", Some(48.0)),
            ],
            "GYPSUM BOARD CEILING",
        );
        let b = BuildUp::of_type(&t, &Source::computed(), &r);
        assert!(b.suspended.as_deref().is_some_and(|w| w.contains("main runners")), "{b:?}");
        // Its channel is the furring under the runners, not the runners.
        assert_eq!(b.spacer.as_ref().map(|s| s.depth_in), Some(0.875));
        let t = ty(vec![layer("5/8\" gypsum board", 0.625, "board", None)], "SUSPENDED GYPSUM BOARD CEILING");
        assert!(BuildUp::of_type(&t, &Source::computed(), &r).suspended.is_some());
    }

    fn member(kind: &'static str, a: Vec2, b: Vec2, z0: f64, z1: f64) -> Member {
        Member { kind, item: format!("{kind} item"), level: "2".into(), host: Handle::default(), a, b, t: 2.5, z0, z1, source: String::new() }
    }

    /// Joists along y at 24" over a 20' x 12' ceiling; bottoms at 108.5" (one, near x = 100, at
    /// 108" — a deeper member).
    fn joists() -> Over {
        let mut ms = Vec::new();
        let mut x = 0.0;
        while x <= 240.0 {
            let z0 = if (x - 96.0f64).abs() < 1.0 { 108.0 } else { 108.5 };
            ms.push(member("joist", Vec2::new(x, -10.0), Vec2::new(x, 154.0), z0, z0 + 16.0));
            x += 24.0;
        }
        // The level's own floor joists far under it: never the framing over it.
        ms.push(member("joist", Vec2::new(12.0, 0.0), Vec2::new(12.0, 144.0), -16.0, 0.0));
        Over::new(ms, 12.0)
    }

    fn square() -> Vec<Vec<Vec2>> {
        vec![vec![Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0), Vec2::new(240.0, 144.0), Vec2::new(0.0, 144.0)]]
    }

    fn rated() -> BuildUp {
        let t = ty(
            vec![
                layer("5/8\" Type X", 0.625, "board", None),
                layer("5/8\" Type X", 0.625, "board", None),
                layer("1/2\" resilient channel", 0.5, "furring", Some(16.0)),
            ],
            "1 HR FLOOR/CEILING",
        );
        BuildUp::of_type(&t, &Source::computed(), &Rules::default())
    }

    #[test]
    fn a_fastened_ceiling_is_stacked_from_the_framing_over_it() {
        let r = Rules::default();
        let over = joists();
        // The room's ceiling height says 8'-10" (106"); the joists' bottom is 108.5".
        let h = hang(&square(), 106.0, 0.0, &rated(), true, &over, &r, 1.0);
        assert_eq!(h.under.as_ref().map(|u| u.0), Some(108.0), "the lowest member over it: {h:?}");
        assert!(h.why.contains("underside of the joist") && h.why.contains("resilient channel"), "{}", h.why);
        // A sheet under the 108.5" joists only: layer 1's top 108.5 - 0.5.
        let top = h.top_at(&over, &square(), Vec2::new(0.0, 0.0), Vec2::new(48.0, 96.0));
        assert!((top - 108.0).abs() < 1.0 / 16.0, "{top}");
        // A sheet under the deeper member: under it.
        let top = h.top_at(&over, &square(), Vec2::new(90.0, 0.0), Vec2::new(138.0, 96.0));
        assert!((top - 107.5).abs() < 1.0 / 16.0, "{top}");
        // The finished ceiling: under the lowest, less channel and both layers.
        assert!((h.face() - (108.0 - 0.5 - 1.25)).abs() < 1e-9, "{}", h.face());
        // The members run along y: the channel rows run along x, 16" apart.
        let way = h.members_way.unwrap_or_default();
        assert!(way.y.abs() > 0.99, "{way:?}");
        let mut batch = Batch::default();
        let n = channel(&square(), &rated(), &h, &r, "1", "101", Handle::default(), 12.0, &mut batch);
        assert!(n > 0);
        let len: f64 = batch.pieces.iter().map(|p| p.length_ft).sum();
        // 144" deep: rows at 6", 22" … 134" = 9 rows of 20'.
        assert!((len - 9.0 * 20.0).abs() < 0.01, "{len}");
        for p in &batch.pieces {
            let b = p.blocks.first().copied().unwrap_or(Block::new(Vec2::ZERO, Vec2::ZERO, 0.0, 0.0, 0.0));
            assert!((b.a.y - b.b.y).abs() < 1e-9, "a row along x: {b:?}");
            assert!((b.z1 - 108.0).abs() < 1e-9, "under the lowest member: {b:?}");
        }
    }

    #[test]
    fn a_ceiling_far_under_the_framing_or_suspended_hangs_at_its_height() {
        let r = Rules::default();
        let over = joists();
        // A plain ceiling 2' under the joists: furred down, not fastened to them.
        let plain = BuildUp::of_boards(vec![Board { material: "5/8\" gypsum board".into(), th_in: 0.625, src: Source::computed() }]);
        let h = hang(&square(), 84.0, 0.0, &plain, false, &over, &r, 1.0);
        assert!(h.under.is_none(), "{h:?}");
        assert!((h.face() - 84.0).abs() < 1e-9);
        // Layer 1's top: the board over the ceiling height (its underside is the room's ceiling).
        assert!((h.top_at(&over, &square(), Vec2::ZERO, Vec2::new(48.0, 96.0)) - 84.625).abs() < 1e-9);
        // Within the plain reach: fastened.
        let h = hang(&square(), 104.0, 0.0, &plain, false, &over, &r, 1.0);
        assert!(h.under.is_some(), "{h:?}");
        // Suspended: at its height whatever is over it.
        let mut s = rated();
        s.suspended = Some("its main runners".into());
        let h = hang(&square(), 106.0, 0.0, &s, true, &over, &r, 1.0);
        assert!(h.under.is_none() && h.why.contains("suspended"), "{h:?}");
        assert!((h.face() - 106.0).abs() < 1e-9);
    }

    #[test]
    fn heights_read_as_a_builder_writes_them() {
        assert_eq!(ft_in(106.75), "8'-10 3/4\"");
        assert_eq!(ft_in(108.0), "9'-0\"");
        assert_eq!(ft_in(-0.5), "-0'-1/2\"");
    }
}
