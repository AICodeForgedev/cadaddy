//! Concrete and the floors' and roof's framing as pieces.
//!
//! - Each pour: the spec's concrete elements (`concrete`, as `concrete.*` keeps them), else the
//!   lowest level's slab on grade under its built floor: its volume, thickness, mix and strength
//!   (the mix submittals) and its reinforcement as pieces — bars cut to stock with their laps,
//!   welded wire sheets with their laps, post-tensioning tendons (strand, spacing, chairs and
//!   anchors from the PT design read) — the vapor barrier's strips under it, and the conduit
//!   and pipe pieces that cross it linked to it.
//! - The floors above, where the documents give their framing (an I-joist or floor truss
//!   submittal): joists at their spacing across each floor's shorter span, rim board round it,
//!   subfloor panels over it, and the underlayment the documents give.
//! - The roof: a roof the build framed (its members, Q6314) is framed by those members, one
//!   piece each with the member's body (bearing, spacing, slope) and the roof's sheathing on
//!   them (Q6405: one framing system per roof); else, where the documents give trusses, trusses
//!   at their spacing over the top storey and the roof's sheathing panels.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_walk3d::concrete::{ConcreteElement, Rebar};

/// Most bars, tendons, sheets or joists one element gets.
const MAX_PER_ELEMENT: usize = 20_000;
/// The largest a concrete element is laid out at (feet across, deep).
const MAX_ELEMENT_FT: f64 = 5_000.0;

/// A prism over plan polygons from `z0` up to `z1`.
fn prism(polys: &[Vec<Vec2>], z0: f64, z1: f64) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    for poly in polys.iter().take(10_000) {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
        for p in poly {
            m.vertices.push(Vec3::new(p.x, p.y, z0));
        }
        for p in poly {
            m.vertices.push(Vec3::new(p.x, p.y, z1));
        }
        let n32 = u32::try_from(n).unwrap_or(0);
        m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).rev().map(|i| base + i).collect(), hidden: 0 });
        m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).map(|i| base + n32 + i).collect(), hidden: 0 });
        for i in 0..n32 {
            let j = (i + 1) % n32;
            m.faces.push(cadaddy_doc::MeshFace { v: vec![base + i, base + j, base + n32 + j, base + n32 + i], hidden: 0 });
        }
    }
    m
}

/// A plan polygon clipped to the box `lo`–`hi` (Sutherland–Hodgman: the box is convex).
pub(crate) fn clip_box(poly: &[Vec2], lo: Vec2, hi: Vec2) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = poly.to_vec();
    let edges: [(Vec2, f64); 4] =
        [(Vec2::new(1.0, 0.0), lo.x), (Vec2::new(-1.0, 0.0), -hi.x), (Vec2::new(0.0, 1.0), lo.y), (Vec2::new(0.0, -1.0), -hi.y)];
    for (nrm, c) in edges {
        let input = std::mem::take(&mut out);
        let n = input.len();
        if n == 0 {
            break;
        }
        let inside = |p: Vec2| p.dot(nrm) >= c - 1e-12;
        for i in 0..n {
            let (Some(cur), Some(prev)) = (input.get(i).copied(), input.get((i + n - 1) % n).copied()) else { continue };
            let (ci, pi) = (inside(cur), inside(prev));
            if ci != pi {
                let (dc, dp) = (cur.dot(nrm) - c, prev.dot(nrm) - c);
                let t = dp / (dp - dc);
                if t.is_finite() {
                    out.push(prev + (cur - prev) * t);
                }
            }
            if ci {
                out.push(cur);
            }
        }
    }
    out
}

/// A floor element's top: its highest flat faces as plan polygons, and their height.
pub(crate) fn floor_top(m: &Mesh) -> Option<(Vec<Vec<Vec2>>, f64)> {
    let mut faces: Vec<(Vec<Vec2>, f64)> = Vec::new();
    for f in m.faces.iter().take(200_000) {
        let pts: Vec<Vec3> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
        if pts.len() < 3 {
            continue;
        }
        let z = pts.iter().map(|p| p.z).sum::<f64>() / pts.len() as f64;
        if !pts.iter().all(|p| (p.z - z).abs() < 1e-6) {
            continue;
        }
        let poly: Vec<Vec2> = pts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        if cadaddy_geom::shoelace(&poly).abs() > 1e-9 {
            faces.push((poly, z));
        }
    }
    let top = faces.iter().map(|f| f.1).fold(f64::NEG_INFINITY, f64::max);
    if !top.is_finite() {
        return None;
    }
    let polys: Vec<Vec<Vec2>> = faces.into_iter().filter(|f| (f.1 - top).abs() < 1e-6).map(|f| f.0).collect();
    (!polys.is_empty()).then_some((polys, top))
}

fn area_of(polys: &[Vec<Vec2>]) -> f64 {
    polys.iter().map(|p| cadaddy_geom::shoelace(p).abs()).sum()
}

fn bounds_of(polys: &[Vec<Vec2>]) -> Option<(Vec2, Vec2)> {
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flatten().copied());
    (!b.is_empty() && b.max.x > b.min.x && b.max.y > b.min.y).then_some((b.min, b.max))
}

/// The spans along the line through `p` along `dir` inside any of the polygons, merged.
fn spans(polys: &[Vec<Vec2>], p: Vec2, dir: Vec2) -> Vec<(f64, f64)> {
    geo::merge(polys.iter().flat_map(|poly| geo::inside_spans(poly, p, dir)).collect())
}

/// Parallel lines across the polygons at `step` apart (perpendicular to `dir`), starting `edge`
/// in from the extents: each line's spans as (start, end) points.
fn lines_across(polys: &[Vec<Vec2>], dir: Vec2, step: f64, edge: f64) -> Vec<Vec<(Vec2, Vec2)>> {
    let Some((lo, hi)) = bounds_of(polys) else { return Vec::new() };
    if !(step > 0.0 && step.is_finite()) {
        return Vec::new();
    }
    let across = Vec2::new(-dir.y, dir.x);
    let corners = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    let (mut a0, mut a1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut d0, mut d1) = (f64::INFINITY, f64::NEG_INFINITY);
    for c in corners {
        a0 = a0.min(c.dot(across));
        a1 = a1.max(c.dot(across));
        d0 = d0.min(c.dot(dir));
        d1 = d1.max(c.dot(dir));
    }
    let mut out = Vec::new();
    let mut a = a0 + edge;
    let mut n = 0;
    while a <= a1 - edge + 1e-9 && n < MAX_PER_ELEMENT {
        let origin = across * a + dir * d0;
        let sp: Vec<(Vec2, Vec2)> = spans(polys, origin, dir)
            .into_iter()
            .map(|(t0, t1)| (origin + dir * t0, origin + dir * t1))
            .filter(|(p, q)| p.dist(*q) > edge * 0.5)
            .collect();
        if !sp.is_empty() {
            out.push(sp);
        }
        a += step;
        n += 1;
    }
    let _ = d1;
    out
}

/// The outline of polygons that share edges (a plate cut into strips): the edges no two of them
/// share, joined into straight runs.
pub(super) fn outline_runs(polys: &[Vec<Vec2>], tol: f64) -> Vec<(Vec2, Vec2)> {
    let mut edges: Vec<(Vec2, Vec2)> = Vec::new();
    for poly in polys.iter().take(2000) {
        let n = poly.len();
        for i in 0..n {
            if let (Some(a), Some(b)) = (poly.get(i).copied(), poly.get((i + 1) % n).copied())
                && a.dist(b) > tol
            {
                edges.push((a, b));
            }
        }
    }
    edges.truncate(20_000);
    let same = |p: Vec2, q: Vec2| p.dist(q) <= tol;
    let mut keep = vec![true; edges.len()];
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let (Some(e), Some(f)) = (edges.get(i), edges.get(j)) else { continue };
            if (same(e.0, f.1) && same(e.1, f.0)) || (same(e.0, f.0) && same(e.1, f.1)) {
                if let Some(k) = keep.get_mut(i) {
                    *k = false;
                }
                if let Some(k) = keep.get_mut(j) {
                    *k = false;
                }
            }
        }
    }
    let mut runs: Vec<(Vec2, Vec2)> = edges.into_iter().zip(keep).filter(|(_, k)| *k).map(|(e, _)| e).collect();
    // Join collinear runs that meet end to end.
    let collinear = |a: (Vec2, Vec2), b: (Vec2, Vec2)| {
        let (u, v) = (a.1 - a.0, b.1 - b.0);
        (u.x * v.y - u.y * v.x).abs() <= tol * (u.len() + v.len()) && u.dot(v) > 0.0
    };
    let mut joined = true;
    let mut guard = 0;
    while joined && guard < 10_000 {
        joined = false;
        guard += 1;
        'outer: for i in 0..runs.len() {
            for j in 0..runs.len() {
                if i == j {
                    continue;
                }
                let (Some(a), Some(b)) = (runs.get(i).copied(), runs.get(j).copied()) else { continue };
                if same(a.1, b.0) && collinear(a, b) {
                    if let Some(x) = runs.get_mut(i) {
                        x.1 = b.1;
                    }
                    runs.remove(j);
                    joined = true;
                    break 'outer;
                }
            }
        }
    }
    runs
}

/// The bands of strips `width` wide laid side by side from `a0` to `a1`, each lapped `lap` on
/// the one before, the last cut to `a1`: (from, to) across.
pub(super) fn strip_bands(a0: f64, a1: f64, width: f64, lap: f64) -> Vec<(f64, f64)> {
    let pitch = width - lap.max(0.0);
    if !(a0.is_finite() && a1.is_finite() && a1 > a0 && width.is_finite() && pitch > width * 0.05) || (a1 - a0) / pitch > MAX_PER_ELEMENT as f64 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut b0 = a0;
    loop {
        let b1 = (b0 + width).min(a1);
        out.push((b0, b1));
        if b1 >= a1 - 1e-9 || out.len() >= MAX_PER_ELEMENT {
            break;
        }
        b0 += pitch;
    }
    out
}

/// A run of `len` feet cut into stock pieces lapped `lap` feet: the pieces' lengths.
pub(super) fn lapped_pieces(len: f64, stock: f64, lap: f64) -> Vec<f64> {
    if !(len.is_finite() && len > 1e-6 && stock.is_finite() && stock > lap + 0.5 && lap >= 0.0) || len > (stock - lap) * 1_000.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut covered = 0.0;
    while covered < len - 1e-6 && out.len() < 10_000 {
        let start = if out.is_empty() { 0.0 } else { covered - lap };
        let piece = (len - start).min(stock);
        out.push(piece);
        covered = start + piece;
    }
    out
}

/// The strand weight per foot for a strand diameter, from the rules' table.
fn strand_lb_ft(r: &Rules, dia: f64) -> f64 {
    let mut best = (f64::INFINITY, 0.52);
    for row in r.list("concrete.strand_lb_per_ft") {
        let Some(a) = row.as_array() else { continue };
        if let (Some(d), Some(w)) = (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64))
            && (d - dia).abs() < best.0
        {
            best = ((d - dia).abs(), w);
        }
    }
    best.1
}

/// A welded wire style's weight per square foot, from the rules' table.
fn mesh_lb_sf(r: &Rules, style: &str) -> Option<f64> {
    let norm = |s: &str| s.to_ascii_uppercase().replace([' ', '.', '-'], "").replace('×', "X");
    let want = norm(style);
    r.list("concrete.mesh_lb_per_100sf").iter().find_map(|row| {
        let a = row.as_array()?;
        let (name, w) = (a.first()?.as_str()?, a.get(1)?.as_f64()?);
        want.contains(&norm(name)).then_some(w / 100.0)
    })
}

/// The documents' mix for a slab or pour: its text and strength, with where it was read.
fn mix_of(r: &Rules) -> (String, String, Source) {
    // The building's mix (a site or utility mix is for what is outside): the one that names a
    // slab, else the first; its strength from the same submittal.
    let building = |f: &&Fact| !f.scope.starts_with("site");
    let mixes: Vec<&Fact> = r.facts_of("concrete.mix").filter(building).collect();
    let mix = mixes.iter().find(|f| f.value.to_ascii_uppercase().contains("SLAB")).or(mixes.first()).copied();
    let psi = mix
        .and_then(|m| r.facts_of("concrete.strength_psi").find(|f| f.scope == m.scope))
        .or_else(|| r.facts_of("concrete.strength_psi").find(building));
    let text = mix.map(|f| f.value.clone()).unwrap_or_default();
    let strength = psi.and_then(|f| f.number).map(|v| format!("{} psi", v.round())).unwrap_or_default();
    let src = mix.or(psi).map_or_else(|| Source::from_doc(SourceKind::Default, "no concrete mix in the documents read"), |f| f.source_of());
    (text, strength, src)
}

pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let upf = ctx.upf;
    // The built floors by level (their top polygons).
    let mut floors: Vec<(String, Handle, Vec<Vec<Vec2>>, f64)> = Vec::new();
    // Each floor element's build-up as the build made it (Q6408): its topping and deck.
    let mut built: HashMap<Handle, super::super::floorasm::Built> = HashMap::new();
    // Each slab floor's thickness as it was built: its pour's.
    let mut slabs: HashMap<Handle, (f64, Source)> = HashMap::new();
    // Each level's stacking move (its floor element's): its plan's outlines into the model.
    let mut moves: Vec<(String, Vec2)> = Vec::new();
    // An outdoor room's slab of its own (a patio's) is no storey's floor: never its slab on grade
    // or its framing (Q6943).
    for e in d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("floor") && super::super::wallgen::outdoor_slab(e).is_none())
        .take(MAX_ELEMENTS)
    {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        if let Some((polys, z)) = floor_top(m) {
            floors.push((super::super::bspec::made_level(e).unwrap_or_default(), e.handle, polys, z));
        }
        if let Some(l) = super::super::bspec::made_level(e) {
            moves.push((l, super::super::bspec::stacked_by(e)));
        }
        if let Some(t) = super::super::floorasm::slab_of(e) {
            slabs.insert(e.handle, t);
        }
        if let Some(b) = super::super::floorasm::of_element(e).filter(|b| b.framed) {
            built.insert(e.handle, b);
        }
    }
    let mut levels: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| l.sheet.is_none()).collect();
    levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    let lowest = levels.first().map(|l| l.name.clone()).unwrap_or_default();
    // The MEP pieces near the ground: what may cross a slab on grade.
    let crossers: Vec<(Handle, String, [f64; 3], [f64; 3])> = if want("concrete") {
        d.model
            .iter()
            .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("mep"))
            .filter(|e| {
                super::super::bimlook::made_tag(e, "part")
                    .is_some_and(|p| p.starts_with("atom:conduit") || p.starts_with("segment") || p == "atom:cable")
            })
            .filter_map(|e| {
                super::super::fieldview::mesh_box(e).map(|(lo, hi)| (e.handle, super::super::bspec::made_level(e).unwrap_or_default(), lo, hi))
            })
            .take(MAX_ELEMENTS)
            .collect()
    } else {
        Vec::new()
    };
    if want("concrete") {
        let ce = super::super::concrete::elements(sp, &d.bim_types);
        let cr = super::super::concrete::Rules::of(sp);
        for x in ce.iter().take(cadaddy_walk3d::concrete::MAX_CONCRETE) {
            spec_pour(&x.e, sp, r, &cr, upf, batch);
        }
        // The delegated slab and foundation design (Q6791): its ribs and footings, and its pours
        // with their drawn tendons instead of the default slab.
        let design = super::super::ptdesign::placed(d, sp);
        if let Some(pl) = &design {
            for e in pl.elements.iter().take(cadaddy_walk3d::concrete::MAX_CONCRETE) {
                spec_pour(e, sp, r, &cr, upf, batch);
            }
            batch.notes.extend(pl.notes.iter().take(40).cloned());
        }
        let pours = design.as_ref().map(|p| p.pours.as_slice()).unwrap_or_default();
        let covered = ce.iter().any(|x| x.e.kind == "slab" && x.e.level.eq_ignore_ascii_case(&lowest));
        if !covered {
            match floors.iter().find(|f| f.0.eq_ignore_ascii_case(&lowest)) {
                Some((level, h, _, z)) if !pours.is_empty() => {
                    for pp in pours {
                        let pd = design.as_ref().map(|pl| PourDesign {
                            pour: pp,
                            slab_in: pl.slab_in,
                            slab_source: &pl.slab_source,
                            pt: pl.pours.iter().any(|x| x.tendons.iter().any(|t| t.path.len() >= 2)),
                        });
                        slab_on_grade(level, *h, &pp.polys, *z, slabs.get(h).cloned(), r, &cr, upf, batch, &crossers, pd.as_ref());
                    }
                }
                Some((level, h, polys, z)) => {
                    slab_on_grade(level, *h, polys, *z, slabs.get(h).cloned(), r, &cr, upf, batch, &crossers, None);
                    batch.notes.push(super::super::ptdesign::rules().basis.default_slab.clone());
                }
                None => {
                    batch.missing.insert("concrete".into(), "no slab: the spec has no concrete and the lowest level has no built floor".into());
                }
            }
        }
    }
    if want("framing") {
        // Framed by the documents: their floor framing, or a floor whose own notes name the
        // joists under its deck (Q6408).
        let joists =
            r.fact("framing.floor_framing").is_some() || !r.is_default("framing.joist_spacing_in") || built.values().any(|b| b.member.is_some());
        let mut framed = 0;
        // The framing layouts the joist documents draw (Q6688).
        let layouts = super::layout::layouts_of(sp);
        // The stairs and hoistways through the floors (plan boxes and the heights they span):
        // open in each floor they cross, its framing and every layer on it (Q6742, Q6974).
        let openings = openings_of(d);
        // The stairs and hoistways each level's plan draws (its circulation), in the model.
        let order: Vec<(String, Option<Vec2>)> =
            levels.iter().map(|l| (l.name.clone(), moves.iter().find(|(n, _)| n.eq_ignore_ascii_case(&l.name)).map(|(_, m)| *m))).collect();
        let drawn_open = plan_openings(&sp.circulation, &order);
        // The stairs as built (Q6864): the members a floor's layout draws over the stair that
        // rises to it are the stair's framing.
        let stair_rule = super::stairframe::Numbers::of_rule();
        let stairs = super::stairframe::stairs_of(d, upf, &stair_rule);
        // The walls the floors bear on: each floor's joists span between the lines of the
        // storey's walls under it that carry them.
        let walls: Vec<super::walls::Wall> = if joists {
            d.model
                .iter()
                .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
                .filter_map(|e| super::walls::read_wall(e))
                .take(MAX_ELEMENTS)
                .collect()
        } else {
            Vec::new()
        };
        for (i, level) in levels.iter().enumerate().skip(1) {
            if super::super::wallgen::roof_level(&sp.levels, &level.name) {
                continue;
            }
            let Some((lv, h, polys, z)) = floors.iter().find(|f| f.0.eq_ignore_ascii_case(&level.name)) else { continue };
            if joists {
                // The storey's walls under the floor (over its plate), else the floor's own.
                let below = levels.get(i.saturating_sub(1)).map(|l| l.name.as_str()).unwrap_or_default();
                let over = |w: &&super::walls::Wall| {
                    bounds_of(polys).is_some_and(|(lo, hi)| {
                        w.ends().iter().any(|p| p.x >= lo.x - upf && p.x <= hi.x + upf && p.y >= lo.y - upf && p.y <= hi.y + upf)
                    })
                };
                let mut under: Vec<&super::walls::Wall> = walls.iter().filter(|w| w.level.eq_ignore_ascii_case(below)).filter(over).collect();
                if under.is_empty() {
                    under = walls.iter().filter(|w| w.level.eq_ignore_ascii_case(lv)).filter(over).collect();
                }
                // The floor's own framing layout, laid on by the walls under it (Q6688).
                let below_top = floors.iter().find(|f| f.0.eq_ignore_ascii_case(below)).map(|f| f.3);
                let drawn = super::layout::layout_for(&layouts, lv).and_then(|l| match super::layout::place(l, polys, &under, upf) {
                    Ok(p) => Some((l, p, below_top)),
                    Err(why) => {
                        batch.notes.push(format!(
                            "{lv}: the framing layout {} was not laid on this floor ({why}): its framing is laid out by the rule",
                            l.source
                        ));
                        None
                    }
                });
                let first = batch.pieces.len();
                framed_floor(
                    lv,
                    *h,
                    polys,
                    *z,
                    built.get(h),
                    &under,
                    sp,
                    r,
                    upf,
                    drawn.as_ref().map(|(l, p, b)| (*l, p, *b)),
                    (&openings, drawn_open.get(&lv.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or_default(), &stairs, &stair_rule),
                    batch,
                );
                // The sections' typical details along the walls of their condition (Q6789).
                super::sections::lay_in(lv, *h, polys, &under, &ctx.rooms, r, first, upf, batch);
                framed += 1;
            }
        }
        if !joists && levels.len() > 1 {
            batch.missing.insert(
                "floor framing".into(),
                "the documents read give no floor framing (no joist or floor truss submittal): the upper floors' framing is not laid out".into(),
            );
        }
        // The roof: one framing system per roof (Q6405). A roof the build framed (its members
        // from the roof plans' notes, bearing, spacing and slope) is framed by those members:
        // the trade's pieces are they, never a second layout over the storey under it.
        let members = roof_members(d, upf);
        if !members.is_empty() {
            framed_roof(d, &members, r, upf, batch);
        } else if r.fact("framing.roof_framing").is_some() || !r.is_default("framing.truss_spacing_in") {
            // Over the top storey, trusses where the documents give them.
            let roof: Vec<(String, Handle, Vec<Vec<Vec2>>, f64)> = d
                .model
                .iter()
                .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("roof"))
                .filter_map(|e| {
                    let EntityKind::Mesh(m) = &e.kind else { return None };
                    let (polys, z) = floor_top(m)?;
                    Some((super::super::bspec::made_level(e).unwrap_or_default(), e.handle, polys, z))
                })
                .take(1000)
                .collect();
            let top_storey = levels.iter().rev().find(|l| !super::super::wallgen::roof_level(&sp.levels, &l.name)).map(|l| l.name.clone());
            let over: Option<(String, Handle, Vec<Vec<Vec2>>, f64)> = top_storey.and_then(|t| {
                let level = sp.level(&t)?;
                let (_, h, polys, z) = floors.iter().find(|f| f.0.eq_ignore_ascii_case(&t))?;
                Some((t.clone(), *h, polys.clone(), z + (level.height_ft - 0.0) * upf))
            });
            match (roof.first().cloned(), over) {
                (_, Some((lv, h, polys, z))) => trusses(&lv, h, &polys, z, r, upf, batch),
                (Some((lv, h, polys, z)), None) => trusses(&lv, h, &polys, z, r, upf, batch),
                (None, None) => {
                    batch.missing.insert("roof framing".into(), "no top storey or roof built to lay the trusses over".into());
                }
            }
        } else {
            batch
                .missing
                .insert("roof framing".into(), "the documents read give no roof trusses or rafters: the roof's framing is not laid out".into());
        }
        let _ = framed;
    }
}

/// A spec concrete element as its pour and its reinforcement and embeds.
fn spec_pour(e: &ConcreteElement, sp: &BuildingSpec, r: &Rules, cr: &super::super::concrete::Rules, upf: f64, batch: &mut Batch) {
    let Some(level) = sp.level(&e.level) else { return };
    let depth = e.depth_in / 12.0 * upf;
    let z1 = (level.elevation_ft + e.top_ft) * upf;
    let z0 = z1 - depth;
    if !(depth > 0.0 && z0.is_finite() && z1.is_finite()) {
        return;
    }
    let lo = Vec2::new(e.min[0].min(e.max[0]), e.min[1].min(e.max[1]));
    let hi = Vec2::new(e.min[0].max(e.max[0]), e.min[1].max(e.max[1]));
    // Sizes no building has (hostile specs): left out and said.
    let span = MAX_ELEMENT_FT * upf;
    if !(lo.is_finite() && hi.is_finite()) || hi.x - lo.x > span || hi.y - lo.y > span || e.depth_in > MAX_ELEMENT_FT * 12.0 {
        batch.notes.push(format!("concrete element {}: its size is out of range, so it has no pieces", e.id.chars().take(40).collect::<String>()));
        return;
    }
    let path: Vec<Vec2> =
        e.path.iter().take(MAX_PER_ELEMENT).filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < 1e12)).map(|p| Vec2::new(p[0], p[1])).collect();
    let width = e.width_in / 12.0 * upf;
    let (plan_area, mut blocks) = if path.len() >= 2 {
        let len: f64 = path.windows(2).map(|w| if let [a, b] = w { a.dist(*b) } else { 0.0 }).sum();
        (len * width, path.windows(2).filter_map(|w| if let [a, b] = w { Some(Block::new(*a, *b, width, z0, z1)) } else { None }).collect::<Vec<_>>())
    } else if e.round {
        let r0 = (hi.x - lo.x).min(hi.y - lo.y) / 2.0;
        let c = (lo + hi) * 0.5;
        (std::f64::consts::PI * r0 * r0, vec![Block::new(Vec2::new(c.x - r0, c.y), Vec2::new(c.x + r0, c.y), 2.0 * r0, z0, z1)])
    } else {
        let cy = (lo.y + hi.y) / 2.0;
        ((hi.x - lo.x) * (hi.y - lo.y), vec![Block::new(Vec2::new(lo.x, cy), Vec2::new(hi.x, cy), hi.y - lo.y, z0, z1)])
    };
    blocks.truncate(MAX_BLOCKS);
    let volume_cf = plan_area * (e.depth_in / 12.0) / (upf * upf);
    let (mix, strength, mix_src) = mix_of(r);
    let src = if e.source.is_empty() {
        Source::from_doc(SourceKind::Print, &format!("concrete element {}", e.id))
    } else {
        Source::from_doc(doc_kind(&e.source), &e.source)
    };
    let mut p = Piece::new("concrete", "pour", format!("concrete {}", e.kind.replace('_', " ")), &e.level, src.clone());
    p.ty = if strength.is_empty() { e.kind.replace('_', " ") } else { strength.clone() };
    p.size = inches_text(e.depth_in);
    p.volume_cf = volume_cf;
    p.area_sf = plan_area / (upf * upf);
    p.blocks = blocks;
    p = p.computed("element", e.id.clone()).computed("placement", e.kind.clone()).with("thickness_in", num_text(e.depth_in), src.clone());
    if !mix.is_empty() {
        p = p.with("mix", mix, mix_src.clone());
    }
    if !strength.is_empty() {
        p = p.with("strength", strength, mix_src);
    }
    if !e.pour.is_empty() {
        p = p.with("pour", e.pour.clone(), src.clone());
    }
    let pour = batch.push(p);
    // Bars.
    for b in e.rebar.iter().take(64) {
        bars(e, b, lo, hi, &path, z0, z1, cr, r, upf, &e.level, pour, batch);
    }
    // Welded wire over the top.
    if !e.mesh.is_empty() && path.len() < 2 && !e.round {
        let cy = (lo.y + hi.y) / 2.0;
        let _ = cy;
        let poly = vec![lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
        mesh_sheets(&[poly], &e.mesh, src.clone(), z1 - depth / 2.0, &e.level, r, upf, pour, batch);
    }
    for em in e.embeds.iter().take(256) {
        let at = em.at.map(|a| Vec2::new(a[0], a[1])).unwrap_or((lo + hi) * 0.5);
        let mut q = Piece::new(
            "concrete",
            "embed",
            format!("{} {}", em.size, em.kind.replace('_', " ")).trim().to_string(),
            &e.level,
            if em.source.is_empty() { src.clone() } else { Source::from_doc(doc_kind(&em.source), &em.source) },
        );
        q.ty = em.kind.clone();
        q.size = em.size.clone();
        q.qty = f64::from(em.count.clamp(1, 10_000));
        q.length_ft = em.length_ft.max(0.0);
        let s = 2.0 / 12.0 * upf;
        q.blocks.push(Block::new(at - Vec2::new(s, 0.0), at + Vec2::new(s, 0.0), 2.0 * s, z0, z1));
        let qi = batch.push(q);
        batch.link(qi, pour);
    }
}

/// One rebar callout of an element as its bars (each run cut to stock with laps) and chairs.
#[allow(clippy::too_many_arguments)]
fn bars(
    e: &ConcreteElement,
    b: &Rebar,
    lo: Vec2,
    hi: Vec2,
    path: &[Vec2],
    z0: f64,
    z1: f64,
    cr: &super::super::concrete::Rules,
    r: &Rules,
    upf: f64,
    level: &str,
    pour: usize,
    batch: &mut Batch,
) {
    let Some((db, lb_ft)) = super::super::concrete::bar(&b.bar) else { return };
    let cover = (if b.cover_in > 0.0 && b.cover_in.is_finite() { b.cover_in } else { cr.cover(&e.kind) }) / 12.0 * upf;
    let lap_ft = if b.lap_in > 0.0 && b.lap_in.is_finite() { b.lap_in / 12.0 } else { cr.lap_db * db / 12.0 };
    let stock = cr.stock_ft.max(lap_ft + 1.0);
    let src = Source::from_doc(doc_kind(&e.source), if e.source.is_empty() { "the element's rebar callout" } else { &e.source });
    let item = format!("{} rebar", b.bar);
    let mut chairs_area = 0.0;
    let made = std::cell::Cell::new(0usize);
    let add_run = |batch: &mut Batch, a: Vec2, c: Vec2, z: f64| {
        if made.get() >= MAX_PER_ELEMENT {
            return;
        }
        let len_ft = a.dist(c) / upf;
        let dir = if a.dist(c) > 1e-9 { (c - a) * (1.0 / a.dist(c)) } else { Vec2::new(1.0, 0.0) };
        let mut at = 0.0;
        let pieces = lapped_pieces(len_ft, stock, lap_ft);
        let n = pieces.len();
        for (i, piece) in pieces.into_iter().enumerate() {
            let (pa, pc) = (a + dir * (at * upf), a + dir * ((at + piece) * upf));
            let mut p = Piece::new("concrete", "rebar", item.clone(), level, src.clone());
            p.size = b.bar.clone();
            p.ty = format!("{} {}", b.direction.replace('_', " "), b.bar);
            p.length_ft = piece;
            p.weight_lb = piece * lb_ft;
            p = p
                .with(
                    "lap_ft",
                    num_text(if i + 1 < n { lap_ft } else { 0.0 }),
                    Source::from_doc(SourceKind::Rule, &format!("lap {} bar diameters (concrete rules lap_db)", cr.lap_db)),
                )
                .with("stock_ft", num_text(stock), r.source("concrete.rebar_stock_ft"));
            let dbu = db / 12.0 * upf;
            p.blocks.push(Block::new(pa, pc, dbu, z - dbu, z));
            let pi = batch.push(p);
            batch.link(pi, pour);
            made.set(made.get() + 1);
            at += piece - lap_ft;
        }
    };
    let layers = b.layers.clamp(1, 4);
    match b.direction.as_str() {
        "x" | "y" | "each_way" if path.len() < 2 && !e.round => {
            let step = b.spacing_in.max(1.0) / 12.0 * upf;
            let (x0, x1, y0, y1) = (lo.x + cover, hi.x - cover, lo.y + cover, hi.y - cover);
            if !(x1 > x0 && y1 > y0) {
                return;
            }
            for layer in 0..layers {
                let z = if layer == 0 { z1 - cover } else { z0 + cover + db / 12.0 * upf };
                let mut n = 0;
                if b.direction != "y" {
                    let mut y = y0;
                    while y <= y1 + 1e-9 && n < MAX_PER_ELEMENT && made.get() < MAX_PER_ELEMENT {
                        add_run(batch, Vec2::new(x0, y), Vec2::new(x1, y), z);
                        y += step;
                        n += 1;
                    }
                }
                if b.direction != "x" {
                    let mut x = x0;
                    while x <= x1 + 1e-9 && n < MAX_PER_ELEMENT && made.get() < MAX_PER_ELEMENT {
                        add_run(batch, Vec2::new(x, y0), Vec2::new(x, y1), z - db / 12.0 * upf);
                        x += step;
                        n += 1;
                    }
                }
                chairs_area += (x1 - x0) * (y1 - y0);
            }
        }
        "long" if path.len() >= 2 => {
            for i in 0..b.count.clamp(1, 64) {
                let z = z0 + cover + f64::from(i % 2) * (z1 - z0 - 2.0 * cover);
                for w in path.windows(2) {
                    if let [a, c] = w {
                        add_run(batch, *a, *c, z);
                    }
                }
            }
        }
        "long" => {
            // A pier's vertical bars.
            let c = (lo + hi) * 0.5;
            for i in 0..b.count.clamp(1, 64) {
                let len_ft = (z1 - z0 - 2.0 * cover) / upf;
                let mut p = Piece::new("concrete", "rebar", item.clone(), level, src.clone());
                p.size = b.bar.clone();
                p.ty = format!("vertical {}", b.bar);
                p.length_ft = len_ft;
                p.weight_lb = len_ft * lb_ft;
                p = p.computed("bar", (i + 1).to_string());
                let dbu = db / 12.0 * upf;
                p.blocks.push(Block::new(c, c + Vec2::new(dbu, 0.0), dbu, z0 + cover, z1 - cover));
                let pi = batch.push(p);
                batch.link(pi, pour);
            }
        }
        "dowels" => {
            let mut p = Piece::new("concrete", "rebar", format!("{} dowel", b.bar), level, src.clone());
            p.size = b.bar.clone();
            p.ty = "dowel".into();
            p.qty = f64::from(b.count.clamp(1, 10_000));
            p.length_ft = b.length_in / 12.0 * p.qty;
            p.weight_lb = p.length_ft * lb_ft;
            let c = (lo + hi) * 0.5;
            p.blocks.push(Block::new(
                c,
                c + Vec2::new(db / 12.0 * upf, 0.0),
                db / 12.0 * upf,
                z1 - b.length_in / 24.0 * upf,
                z1 + b.length_in / 24.0 * upf,
            ));
            let pi = batch.push(p);
            batch.link(pi, pour);
        }
        _ => {}
    }
    if chairs_area > 0.0 {
        let cs = r.num("concrete.chair_spacing_ft", 4.0).max(1.0) * upf;
        let mut p = Piece::new("concrete", "chair", "rebar chair", level, r.source("concrete.chair_spacing_ft"));
        p.qty = (chairs_area / (cs * cs)).ceil().max(1.0);
        let c = (lo + hi) * 0.5;
        p.blocks.push(Block::new(c, c + Vec2::new(2.0 / 12.0 * upf, 0.0), 2.0 / 12.0 * upf, z0, z0 + 2.0 / 12.0 * upf));
        let pi = batch.push(p);
        batch.link(pi, pour);
    }
}

/// Welded wire sheets over polygons: each sheet (its stock size) where it lands, lapped.
#[allow(clippy::too_many_arguments)]
fn mesh_sheets(polys: &[Vec<Vec2>], style: &str, src: Source, z: f64, level: &str, r: &Rules, upf: f64, pour: usize, batch: &mut Batch) {
    let Some((lo, hi)) = bounds_of(polys) else { return };
    let dims = r.nums("concrete.mesh_sheet_ft");
    let (sw, sl) = (dims.first().copied().unwrap_or(8.0), dims.get(1).copied().unwrap_or(20.0));
    let lap = r.num("concrete.mesh_lap_in", 6.0) / 12.0;
    let (step_x, step_y) = ((sl - lap).max(1.0) * upf, (sw - lap).max(1.0) * upf);
    let lb_sf = mesh_lb_sf(r, style);
    let mut y = lo.y;
    let mut n = 0;
    while y < hi.y - 1e-6 && n < MAX_PER_ELEMENT {
        let mut x = lo.x;
        while x < hi.x - 1e-6 && n < MAX_PER_ELEMENT {
            let (a, b) = (Vec2::new(x, y), Vec2::new((x + sl * upf).min(hi.x), (y + sw * upf).min(hi.y)));
            let land: f64 = polys.iter().map(|p| cadaddy_geom::shoelace(&clip_box(p, a, b)).abs()).sum();
            if land > 1e-6 {
                let mut p = Piece::new("concrete", "mesh", format!("welded wire {style}, {}x{}", num_text(sw), num_text(sl)), level, src.clone());
                p.ty = style.to_string();
                p.area_sf = land / (upf * upf);
                if let Some(w) = lb_sf {
                    p.weight_lb = sw * sl * w;
                }
                p = p.with("sheet_ft", format!("{}x{}", num_text(sw), num_text(sl)), r.source("concrete.mesh_sheet_ft")).with(
                    "lap_in",
                    num_text(lap * 12.0),
                    r.source("concrete.mesh_lap_in"),
                );
                let cy = (a.y + b.y) / 2.0;
                p.blocks.push(Block::new(Vec2::new(a.x, cy), Vec2::new(b.x, cy), b.y - a.y, z - 0.1 / 12.0 * upf, z));
                let pi = batch.push(p);
                batch.link(pi, pour);
            }
            x += step_x;
            n += 1;
        }
        y += step_y;
    }
}

/// A pour of the delegated slab design (Q6791): its part of the floor, its drawn tendons, the
/// design's slab thickness.
struct PourDesign<'a> {
    pour: &'a super::super::ptdesign::PlacedPour,
    slab_in: f64,
    slab_source: &'a str,
    /// The design post-tensions the slab (another pour's layout draws tendons).
    pt: bool,
}

/// The lowest level's slab on grade under its built floor (or one pour of it, `design`): the
/// pour, its reinforcement as the documents give it (post-tensioning tendons, welded wire), its
/// vapor barrier, and the MEP pieces that cross it.
#[allow(clippy::too_many_arguments)]
fn slab_on_grade(
    level: &str,
    host: Handle,
    polys: &[Vec<Vec2>],
    top: f64,
    built: Option<(f64, Source)>,
    r: &Rules,
    cr: &super::super::concrete::Rules,
    upf: f64,
    batch: &mut Batch,
    crossers: &[(Handle, String, [f64; 3], [f64; 3])],
    design: Option<&PourDesign>,
) {
    let drawn_tendons = design.is_some_and(|d| d.pour.tendons.iter().any(|t| t.path.len() >= 2));
    let pt = r.fact("concrete.pt").is_some() || design.is_some_and(|d| d.pt);
    // A pour of a PT design with no layout of its own: its tendons are the rule's, said so.
    let filled = design
        .filter(|_| !drawn_tendons)
        .map(|d| format!("pour {}: no tendon layout of its own was read; its tendons are laid at the rule's spacing", d.pour.name));
    // The design's thickness, as its pages print it, before the trade documents' fact.
    let design_thick = design.filter(|d| d.slab_in > 0.0).map(|d| Fact {
        trade: "concrete".into(),
        key: "concrete.slab_thickness_in".into(),
        value: num_text(d.slab_in),
        number: Some(d.slab_in),
        source: d.slab_source.chars().take(200).collect(),
        quote: String::new(),
        scope: String::new(),
    });
    let thick_fact = design_thick.as_ref().or(r.fact("concrete.slab_thickness_in"));
    // One slab, one thickness: the built floor's (its documents', else its default, as the
    // build resolved it). Only a floor built as a default where the trade documents read since
    // give the slab (its thickness, or post-tensioning) takes theirs, the floor's kept beside it;
    // a floor built without one, the trade's.
    let documents_since = thick_fact.is_some() || pt;
    let (from_floor, stale) = match &built {
        Some((_, src)) if src.kind == SourceKind::Default && documents_since => (false, built.clone()),
        Some(_) => (true, None),
        None => (false, None),
    };
    let (thick, t_src) = match built.filter(|_| from_floor).or_else(|| thick_fact.and_then(|f| f.number.map(|n| (n, f.source_of())))) {
        Some(x) => x,
        None if pt => (r.num("concrete.pt_slab_in", 5.0), r.source("concrete.pt_slab_in")),
        None => (r.num("concrete.slab_on_grade_in", 4.0), r.source("concrete.slab_on_grade_in")),
    };
    let thick = thick.clamp(2.0, 48.0);
    let t = thick / 12.0 * upf;
    let area = area_of(polys);
    let (mix, strength, mix_src) = mix_of(r);
    let kind = if pt { "post-tensioned slab on grade" } else { "slab on grade" };
    let mut p = Piece::new("concrete", "pour", format!("concrete {kind}"), level, t_src.clone());
    p.host = Some(host);
    p.ty = if strength.is_empty() { kind.into() } else { strength.clone() };
    p.size = inches_text(thick);
    p.area_sf = area / (upf * upf);
    p.volume_cf = p.area_sf * thick / 12.0;
    p = p.computed("placement", kind).with("thickness_in", num_text(thick), t_src.clone());
    if let Some(d) = design {
        let src = Source::from_doc(doc_kind(&d.pour.source), &d.pour.source);
        p = p.with("pour", d.pour.name.clone(), src).computed("design", super::super::ptdesign::rules().basis.pours.clone());
        p.item = format!("concrete {kind}, pour {}", d.pour.name);
    }
    if from_floor {
        p = p.computed("thickness_of", "the built floor element");
    }
    if let Some((was, _)) = stale.filter(|(was, _)| (was - thick).abs() > 1e-6) {
        p = p
            .computed("floor_built_in", num_text(was))
            .computed("differs", "the floor element was built to a default before the documents gave the slab: build the model again to match it");
    }
    if !mix.is_empty() {
        p = p.with("mix", mix.clone(), mix_src.clone());
    }
    if !strength.is_empty() {
        p = p.with("strength", strength.clone(), mix_src.clone());
    }
    // Under-slab crossings: MEP pieces of the level under or in the slab, inside it.
    let below = top - t - 4.0 * upf;
    let mut crossing: Vec<Handle> = Vec::new();
    for (h, lv, lo, hi) in crossers {
        if !lv.eq_ignore_ascii_case(level) || lo[2] > top + 1e-6 || hi[2] < below {
            continue;
        }
        let c = Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
        if polys.iter().any(|poly| cadaddy_geom::point_in_polygon(poly, c)) && crossing.len() < 2000 {
            crossing.push(*h);
        }
    }
    if !crossing.is_empty() {
        p = p.computed("crossings", crossing.len().to_string());
    }
    p.touches = crossing.iter().copied().take(48).collect();
    let pi = batch.push(p);
    if let Some(last) = batch.pieces.get_mut(pi) {
        last.blocks.clear();
    }
    // The pour's body is the floor's outline, the slab's depth down.
    if let Some(last) = batch.pieces.get_mut(pi) {
        let m = prism(polys, top - t, top);
        last.extra.push(("body", "the built floor's outline".into(), Source::computed()));
        last.custom = Some(m);
    }
    let Some((lo, hi)) = bounds_of(polys) else { return };
    let long_x = hi.x - lo.x >= hi.y - lo.y;
    if let (Some(d), true) = (design, drawn_tendons) {
        // The design's tendons on their drawn lines (Q6791).
        let strand = r.fact("concrete.strand_in").and_then(|f| f.number).unwrap_or_else(|| r.num("concrete.tendon_strand_in", 0.5));
        let tend = Tendons {
            level,
            host,
            z: top - t / 2.0,
            floor: top - t,
            strand,
            lb_ft: strand_lb_ft(r, strand),
            chair: r.num("concrete.chair_spacing_ft", 4.0).max(0.5),
            src: Source::from_doc(doc_kind(&d.pour.source), &format!("{} ({})", d.pour.source, super::super::ptdesign::rules().basis.tendons)),
            pour: pi,
        };
        for td in d.pour.tendons.iter().take(MAX_PER_ELEMENT) {
            let mut extra: Vec<(&'static str, String)> = vec![("tendon", td.number.to_string())];
            if td.derived {
                extra.push((
                    "line",
                    "derived: its line wasn't found on the layout; laid along the nearest drawn tendon's through its identifier".into(),
                ));
            }
            if !td.mark.is_empty() {
                extra.push(("mark", td.mark.clone()));
            }
            if !td.kind.is_empty() {
                extra.push(("tendon_kind", td.kind.clone()));
            }
            for w in td.path.windows(2) {
                if let [a, b] = w {
                    tend.lay(*a, *b, "drawn", &extra, r, upf, batch);
                }
            }
        }
    } else if pt {
        // Tendons each way at their spacing, an anchor at each end, chairs under them.
        let strand = r.fact("concrete.strand_in").and_then(|f| f.number).unwrap_or_else(|| r.num("concrete.tendon_strand_in", 0.5));
        let spacing = r.num("concrete.tendon_spacing_ft", 5.0).clamp(1.0, 50.0) * upf;
        let edge = r.num("concrete.tendon_edge_in", 12.0) / 12.0 * upf;
        let chair = r.num("concrete.chair_spacing_ft", 4.0).max(0.5);
        let lb_ft = strand_lb_ft(r, strand);
        let src_t = r.source("concrete.tendon_spacing_ft");
        let item = format!("{} 7-wire strand tendon", inches_text(strand));
        for (axis, dir) in [
            ("long", if long_x { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) }),
            ("short", if long_x { Vec2::new(0.0, 1.0) } else { Vec2::new(1.0, 0.0) }),
        ] {
            let z = top - t / 2.0;
            for line in lines_across(polys, dir, spacing, edge) {
                for (a, b) in line {
                    let (a, b) = (a + dir * edge, b - dir * edge);
                    let len_ft = a.dist(b) / upf;
                    if len_ft < 1.0 {
                        continue;
                    }
                    let mut q = Piece::new("concrete", "tendon", item.clone(), level, src_t.clone());
                    q.host = Some(host);
                    q.size = inches_text(strand);
                    q.ty = "unbonded 270 ksi".into();
                    q.length_ft = len_ft;
                    q.weight_lb = len_ft * lb_ft;
                    q = q.computed("direction", axis).with(
                        "strand",
                        inches_text(strand),
                        r.fact("concrete.strand_in").map_or_else(|| r.source("concrete.tendon_strand_in"), |f| f.source_of()),
                    );
                    q.blocks.push(Block::new(a, b, strand / 12.0 * upf, z - strand / 24.0 * upf, z + strand / 24.0 * upf));
                    q.inferred.clone_from(&filled);
                    let ti = batch.push(q);
                    batch.link(ti, pi);
                    for (end, at) in [("live", a), ("dead", b)] {
                        let mut an = Piece::new(
                            "concrete",
                            "anchor",
                            format!("tendon anchor, {end} end"),
                            level,
                            Source::from_doc(SourceKind::Rule, "PTI: an anchor at each end of a tendon (stressing and fixed)"),
                        );
                        an.host = Some(host);
                        an.size = inches_text(strand);
                        an.ty = end.into();
                        let s = 3.0 / 12.0 * upf;
                        an.blocks.push(Block::new(at - dir * s, at, 4.0 / 12.0 * upf, z - s, z + s));
                        let ai = batch.push(an);
                        batch.link(ai, ti);
                    }
                    let mut ch = Piece::new(
                        "concrete",
                        "chair",
                        "tendon support chair",
                        level,
                        r.fact("concrete.chair_spacing_ft").map_or_else(|| r.source("concrete.chair_spacing_ft"), |f| f.source_of()),
                    );
                    ch.host = Some(host);
                    ch.qty = (len_ft / chair).ceil().max(1.0);
                    ch.blocks.push(Block::new(a, b, 1.0 / 12.0 * upf, top - t, top - t + 1.0 / 12.0 * upf));
                    let ci = batch.push(ch);
                    batch.link(ci, ti);
                }
            }
        }
    }
    if let Some(style) = r.fact("concrete.mesh").map(|f| (f.value.clone(), f.source_of())) {
        mesh_sheets(polys, &style.0, style.1, top - t / 2.0, level, r, upf, pi, batch);
    }
    // The vapor barrier: strips of its rolls across the slab's long way, lapped.
    let roll = r.nums("concrete.vapor_roll_ft");
    let (rw, rl) = (roll.first().copied().unwrap_or(12.0), roll.get(1).copied().unwrap_or(100.0));
    let lap = r.num("concrete.vapor_lap_in", 6.0) / 12.0;
    let mil = r.fact("concrete.vapor_mil").and_then(|f| f.number).unwrap_or_else(|| r.num("concrete.vapor_barrier_mil", 10.0));
    let v_src = r.fact("concrete.vapor_mil").map_or_else(|| r.source("concrete.vapor_barrier_mil"), |f| f.source_of());
    let dir = if long_x { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
    let across = Vec2::new(-dir.y, dir.x);
    let (a0, a1) = polys.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.dot(across)), h.max(p.dot(across))));
    let d0 = polys.iter().flatten().map(|p| p.dot(dir)).fold(f64::INFINITY, f64::min);
    // Strips side by side across the whole slab, each lapped on the one before; the last cut to
    // the slab's edge. A strip runs as far as the slab does anywhere under it.
    for (b0, b1) in strip_bands(a0, a1, rw * upf, lap * upf) {
        let wide = b1 - b0;
        let mid = (b0 + b1) / 2.0;
        let probes = [b0 + wide * 0.01, mid, b1 - wide * 0.01];
        let runs = geo::merge(probes.iter().flat_map(|a| spans(polys, across * *a + dir * d0, dir)).collect());
        for (t0, t1) in runs {
            let a = across * mid + dir * (d0 + t0);
            let mut at = a;
            let total = (t1 - t0).max(0.0);
            let mut done = 0.0;
            let mut n = 0;
            while done < total - 1e-6 && n < 1000 {
                let len = (total - done).min(rl * upf);
                let end = at + dir * len;
                let mut v = Piece::new("concrete", "vapor_barrier", format!("{} mil vapor barrier", num_text(mil)), level, v_src.clone());
                v.host = Some(host);
                v.size = format!("{} mil", num_text(mil));
                // What it covers of the slab (its laps over the strip before included): the
                // strip's run past a notch in the outline is offcut, not cover.
                let (p, q) = (across * b0 + dir * at.dot(dir), across * b1 + dir * end.dot(dir));
                let (lo, hi) = (Vec2::new(p.x.min(q.x), p.y.min(q.y)), Vec2::new(p.x.max(q.x), p.y.max(q.y)));
                let covers = polys.iter().map(|poly| cadaddy_geom::shoelace(&clip_box(poly, lo, hi)).abs()).sum::<f64>().min(len * wide);
                v.area_sf = covers / (upf * upf);
                v.length_ft = len / upf;
                v = v.with("roll_ft", format!("{}x{}", num_text(rw), num_text(rl)), r.source("concrete.vapor_roll_ft"));
                if wide < rw * upf * 0.999 {
                    v = v.computed("cut_width_ft", num_text(wide / upf));
                }
                v.blocks.push(Block::new(at, end, wide, top - t - 0.1 / 12.0 * upf, top - t));
                let vi = batch.push(v);
                batch.link(vi, pi);
                at = end;
                done += len;
                n += 1;
            }
        }
    }
    // The granular base under the slab and its vapor barrier, as its notes give it (none where
    // nothing does).
    if let Some(f) = r.fact("concrete.base_in")
        && let Some(b) = f.number.filter(|b| b.is_finite() && *b > 0.0 && *b <= 48.0)
    {
        let what = f.value.split_once("\" ").map_or("granular base", |(_, w)| w).to_string();
        let mut g = Piece::new("concrete", "base", format!("{} {what} under the slab", inches_text(b)), level, f.source_of());
        g.host = Some(host);
        g.size = inches_text(b);
        g.area_sf = area / (upf * upf);
        g.volume_cf = g.area_sf * b / 12.0;
        g = g.with("thickness_in", num_text(b), f.source_of());
        let gi = batch.push(g);
        if let Some(last) = batch.pieces.get_mut(gi) {
            last.extra.push(("body", "the built floor's outline".into(), Source::computed()));
            last.custom = Some(prism(polys, top - t - b / 12.0 * upf, top - t));
        }
        batch.link(gi, pi);
    }
    let _ = cr;
}

/// Tendons laid along drawn lines (Q6791): what every one of a pour's shares.
struct Tendons<'a> {
    level: &'a str,
    host: Handle,
    /// The strand's height, and the slab's underside (the chairs stand on it).
    z: f64,
    floor: f64,
    strand: f64,
    lb_ft: f64,
    chair: f64,
    src: Source,
    pour: usize,
}

impl Tendons<'_> {
    /// One tendon from `a` to `b`: the strand, an anchor at each end, its chairs.
    #[allow(clippy::too_many_arguments)]
    fn lay(&self, a: Vec2, b: Vec2, direction: &str, extra: &[(&'static str, String)], r: &Rules, upf: f64, batch: &mut Batch) {
        let len = a.dist(b);
        let len_ft = len / upf;
        if !(len_ft >= 1.0 && len_ft.is_finite()) {
            return;
        }
        let dir = (b - a) * (1.0 / len);
        let item = format!("{} 7-wire strand tendon", inches_text(self.strand));
        let mut q = Piece::new("concrete", "tendon", item, self.level, self.src.clone());
        q.host = Some(self.host);
        q.size = inches_text(self.strand);
        q.ty = "unbonded 270 ksi".into();
        q.length_ft = len_ft;
        q.weight_lb = len_ft * self.lb_ft;
        q = q.computed("direction", direction).with(
            "strand",
            inches_text(self.strand),
            r.fact("concrete.strand_in").map_or_else(|| r.source("concrete.tendon_strand_in"), |f| f.source_of()),
        );
        for (k, v) in extra {
            q = q.with(k, v.clone(), self.src.clone());
        }
        let s = self.strand / 24.0 * upf;
        q.blocks.push(Block::new(a, b, self.strand / 12.0 * upf, self.z - s, self.z + s));
        let ti = batch.push(q);
        batch.link(ti, self.pour);
        for (end, at, out) in [("live", a, dir * -1.0), ("dead", b, dir)] {
            let mut an = Piece::new(
                "concrete",
                "anchor",
                format!("tendon anchor, {end} end"),
                self.level,
                Source::from_doc(SourceKind::Rule, "PTI: an anchor at each end of a tendon (stressing and fixed)"),
            );
            an.host = Some(self.host);
            an.size = inches_text(self.strand);
            an.ty = end.into();
            let s = 3.0 / 12.0 * upf;
            an.blocks.push(Block::new(at - out * s, at, 4.0 / 12.0 * upf, self.z - s, self.z + s));
            let ai = batch.push(an);
            batch.link(ai, ti);
        }
        let mut ch = Piece::new(
            "concrete",
            "chair",
            "tendon support chair",
            self.level,
            r.fact("concrete.chair_spacing_ft").map_or_else(|| r.source("concrete.chair_spacing_ft"), |f| f.source_of()),
        );
        ch.host = Some(self.host);
        ch.qty = (len_ft / self.chair).ceil().max(1.0);
        ch.blocks.push(Block::new(a, b, 1.0 / 12.0 * upf, self.floor, self.floor + 1.0 / 12.0 * upf));
        let ci = batch.push(ch);
        batch.link(ci, ti);
    }
}

/// How one floor is framed: its members, their depth, spacing and series, each with where it came
/// from. The floor's own (a joist layout's level heading, its framing plan's note) comes first;
/// else the documents' value for the building, else the rules' default, marked as not given for
/// the level.
struct FloorJoists {
    member: String,
    depth: f64,
    depth_src: Source,
    /// `level`, `building` or `default`: whether the documents give this floor its depth.
    depth_from: &'static str,
    /// Another document's depth for the floor (the framing plan's note beside a joist
    /// submittal's): the design value kept beside the one built.
    design_depth: Option<(f64, Source)>,
    spacing: f64,
    spacing_src: Source,
    series: String,
    src: Source,
}

fn floor_joists(r: &Rules, level: &str) -> FloorJoists {
    let mine = |key: &'static str| r.facts.iter().filter(move |f| f.key == key && docs::scope_level(f).is_some_and(|c| docs::same_level(c, level)));
    let by_level = |key: &'static str| r.facts.iter().any(|f| f.key == key && docs::scope_level(f).is_some());
    let depths: Vec<(f64, Source)> = mine("framing.joist_depth_in").filter_map(|f| f.number.map(|n| (n, f.source_of()))).collect();
    let building_depth = r.num("framing.joist_depth_in", 11.875);
    let (depth, depth_src, depth_from) = match depths.first() {
        Some((n, s)) => (*n, s.clone(), key::LEVEL),
        None if r.is_default("framing.joist_depth_in") => (building_depth, r.source("framing.joist_depth_in"), "default"),
        // The documents give depths by level, but none for this one: the building's is a default
        // here.
        None if by_level("framing.joist_depth_in") => (building_depth, r.source("framing.joist_depth_in"), "default"),
        None => (building_depth, r.source("framing.joist_depth_in"), "building"),
    };
    let design_depth = depths.iter().skip(1).find(|(n, _)| (n - depth).abs() > 1e-6).cloned();
    let (spacing, spacing_src) = match mine("framing.joist_spacing_in").find_map(|f| f.number.map(|n| (n, f.source_of()))) {
        Some(x) => x,
        None => (r.num("framing.joist_spacing_in", 16.0), r.source("framing.joist_spacing_in")),
    };
    let building_series = || {
        let same_depth = depth_from != key::LEVEL || (building_depth - depth).abs() < 1e-6;
        r.facts.iter().find(|f| f.key == "framing.joist_series" && docs::scope_level(f).is_none()).filter(|_| same_depth).map(|f| f.value.clone())
    };
    let series = mine("framing.joist_series").map(|f| f.value.clone()).next().or_else(building_series).unwrap_or_default();
    let member = mine("framing.floor_member").map(|f| f.value.clone()).next().unwrap_or_else(|| "joist".into());
    let src = mine("framing.floor_framing")
        .next()
        .or_else(|| r.facts.iter().find(|f| f.key == "framing.floor_framing" && docs::scope_level(f).is_none()))
        .map_or_else(|| r.source("framing.joist_spacing_in"), |f| f.source_of());
    FloorJoists {
        member,
        depth: depth.clamp(4.0, 48.0),
        depth_src,
        depth_from,
        design_depth,
        spacing: spacing.clamp(8.0, 48.0),
        spacing_src,
        series,
        src,
    }
}

/// The joist bearing rule's data ([`BEARING_RULE`] in `tradepractice.json`).
const BEARING_RULE: &str = "S-FLOOR-JOIST-BEARING";

/// A line inside a floor its joists bear on: `at` along the joists, from `lo` to `hi` across
/// them, and what it is.
#[derive(Clone, Debug)]
struct Bearing {
    at: f64,
    lo: f64,
    hi: f64,
    what: String,
}

/// The lines a floor's joists bear on between its outside walls ([`BEARING_RULE`]): the walls under
/// it that run across the joists and carry them — one its type calls bearing, or a line of walls
/// running most of the floor's length (a double-loaded corridor's walls, a bearing line with its
/// doors) — never one its type calls non-bearing. A partition legend's stud material doesn't
/// decide it: the structure's notes govern what bears (a wood-framed floor's corridor walls are
/// framed to carry it whatever the legend reads), and a short partition never makes a line.
fn bearing_lines(walls: &[&super::walls::Wall], sp: &BuildingSpec, dir: Vec2, polys: &[Vec<Vec2>], upf: f64) -> (Vec<Bearing>, BearingLook) {
    let mut look = BearingLook { walls: walls.len(), ..BearingLook::default() };
    let Some((lo, hi)) = bounds_of(polys) else { return (Vec::new(), look) };
    let rule = super::super::provenance::rule_data(BEARING_RULE);
    let num = |k: &str, d: f64| rule.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(d);
    let words = |k: &str| -> Vec<String> {
        rule.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(64).collect())
            .unwrap_or_default()
    };
    let (bearing_words, non_words) = (words("bearing_words"), words("non_bearing_words"));
    let fraction = num("line_fraction", 0.75).clamp(0.05, 1.0);
    let tol = num("line_tol_in", 6.0) / 12.0 * upf;
    let skew = num("angle_tol_deg", 10.0).clamp(0.0, 45.0).to_radians().sin();
    let across = Vec2::new(-dir.y, dir.x);
    let corners = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    let (a0, a1) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(m, x), c| (m.min(c.dot(across)), x.max(c.dot(across))));
    let length = a1 - a0;
    if !(length.is_finite() && length > 0.0) {
        return (Vec::new(), look);
    }
    let mut out: Vec<Bearing> = Vec::new();
    // (at, lo, hi) of the walls that may make a bearing line.
    let mut lines: Vec<(f64, f64, f64, &str)> = Vec::new();
    for w in walls.iter().take(MAX_ELEMENTS) {
        if w.u.dot(dir).abs() > skew {
            continue;
        }
        let [p, q] = w.ends();
        let (s0, s1) = (p.dot(across).min(q.dot(across)).max(a0), p.dot(across).max(q.dot(across)).min(a1));
        if s1 <= s0 {
            continue;
        }
        look.across += 1;
        let at = (p.dot(dir) + q.dot(dir)) / 2.0;
        let wt = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type));
        let text = wt.map(|t| {
            let mut x = t.name.to_ascii_uppercase();
            if let Some(a) = &t.assembly {
                x.push(' ');
                x.push_str(&a.tag.to_ascii_uppercase());
                x.push(' ');
                x.push_str(&a.description.to_ascii_uppercase());
                for l in a.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS) {
                    if l.category.eq_ignore_ascii_case("framing") {
                        x.push(' ');
                        x.push_str(&l.material.to_ascii_uppercase());
                    }
                }
            }
            x
        });
        let text = text.unwrap_or_default();
        if non_words.iter().any(|n| text.contains(n.as_str())) {
            look.not_bearing += 1;
            continue;
        }
        if bearing_words.iter().any(|b| text.contains(b.as_str())) {
            out.push(Bearing { at, lo: s0 - tol, hi: s1 + tol, what: format!("bearing wall type {}", w.wall_type) });
            continue;
        }
        lines.push((at, s0, s1, w.wall_type.as_str()));
    }
    // The other walls' lines: the walls on one line (within the tolerance), and the share of the
    // floor's length they run.
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut i = 0usize;
    while i < lines.len() {
        let first = lines.get(i).map_or(0.0, |l| l.0);
        let group: Vec<(f64, f64, f64, &str)> = lines.iter().skip(i).take_while(|l| l.0 - first <= tol).copied().collect();
        i += group.len().max(1);
        let mut spans: Vec<(f64, f64)> = group.iter().map(|g| (g.1, g.2)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut run = 0.0;
        let mut cur: Option<(f64, f64)> = None;
        for (s0, s1) in spans {
            cur = match cur {
                Some((c0, c1)) if s0 <= c1 => Some((c0, c1.max(s1))),
                Some((c0, c1)) => {
                    run += c1 - c0;
                    Some((s0, s1))
                }
                None => Some((s0, s1)),
            };
        }
        if let Some((c0, c1)) = cur {
            run += c1 - c0;
        }
        let share = run / length;
        look.longest = look.longest.max(share);
        if share + 1e-9 >= fraction {
            let n = group.len() as f64;
            let at = group.iter().map(|g| g.0).sum::<f64>() / n;
            let (glo, ghi) = group.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(m, x), g| (m.min(g.1), x.max(g.2)));
            // Its ends reach the walls it meets.
            out.push(Bearing {
                at,
                lo: glo - tol,
                hi: ghi + tol,
                what: format!("a wall line running {}% of the floor's length{}", (share * 100.0).round(), types_of(&group)),
            });
        }
    }
    out.truncate(1000);
    look.fraction = fraction;
    (out, look)
}

/// The wall types of a line of walls, the longest run first (`: types B6A, A5A`).
fn types_of(group: &[(f64, f64, f64, &str)]) -> String {
    let mut by: Vec<(&str, f64)> = Vec::new();
    for g in group.iter().filter(|g| !g.3.is_empty()) {
        match by.iter_mut().find(|b| b.0 == g.3) {
            Some(b) => b.1 += g.2 - g.1,
            None => by.push((g.3, g.2 - g.1)),
        }
    }
    by.sort_by(|a, b| b.1.total_cmp(&a.1));
    if by.is_empty() { String::new() } else { format!(": types {}", by.iter().take(3).map(|b| b.0).collect::<Vec<_>>().join(", ")) }
}

/// What [`bearing_lines`] looked at: the walls under the floor, those across its joists, those
/// their types keep from bearing, the longest line's share of the floor's length and the share a
/// bearing line needs.
#[derive(Clone, Copy, Debug, Default)]
struct BearingLook {
    walls: usize,
    across: usize,
    not_bearing: usize,
    longest: f64,
    fraction: f64,
}

/// The pieces a joist line from `a` to `b` (along `dir`, `x` across) is cut into at the bearing
/// lines it crosses, each piece's ends: no cut closer than `min_span` to another, nor than `end`
/// to the line's ends (a bearing that near the floor's edge is the joists' end bearing: they run
/// on over it to the edge, a cantilever of one piece).
fn joist_spans(a: Vec2, b: Vec2, dir: Vec2, x: f64, bearings: &[Bearing], min_span: f64, end: f64) -> Vec<(Vec2, Vec2, Option<String>)> {
    let (ta, tb) = (a.dot(dir), b.dot(dir));
    let (ta, tb, a, b) = if ta <= tb { (ta, tb, a, b) } else { (tb, ta, b, a) };
    let eps = 1e-6 * (1.0 + x.abs());
    let end = end.max(min_span);
    let mut cuts: Vec<(f64, &str)> = bearings
        .iter()
        .filter(|g| g.lo - eps <= x && x <= g.hi + eps && g.at > ta + end && g.at < tb - end)
        .map(|g| (g.at, g.what.as_str()))
        .collect();
    cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut kept: Vec<(f64, &str)> = Vec::new();
    for c in cuts {
        if kept.last().is_none_or(|k| c.0 - k.0 >= min_span) {
            kept.push(c);
        }
    }
    if kept.is_empty() {
        return vec![(a, b, None)];
    }
    let at = |t: f64| a + dir * (t - ta);
    let mut out = Vec::new();
    let mut from = (ta, None::<&str>);
    for (t, what) in kept.iter().copied().chain(std::iter::once((tb, ""))) {
        let ends: Vec<&str> = [from.1, (!what.is_empty()).then_some(what)].into_iter().flatten().collect();
        out.push((at(from.0), at(t), Some(ends.join("; "))));
        from = (t, Some(what));
    }
    out
}

/// The roof's members over a storey (Q6690): the lines the storey's walls under the roof bear
/// them on ([`bearing_lines`]: a bearing wall type, or a line of walls running most of the roof's
/// length), its walls moved by `shift` onto the roof's plan, for members running along `dir`; and
/// each of `lines` (members laid at the spacing rule) cut into its spans between them, each span
/// with what it bears on. The bearing lines as segments, plan units.
#[allow(clippy::type_complexity)]
pub(crate) fn roof_spans(
    d: &Drawing,
    sp: &BuildingSpec,
    storey: &str,
    shift: Vec2,
    poly: &[Vec2],
    dir: Vec2,
    lines: &[(Vec2, Vec2)],
    upf: f64,
) -> (Vec<(Vec2, Vec2, Option<String>)>, Vec<(Vec2, Vec2)>) {
    let walls: Vec<super::walls::Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| super::walls::read_wall(e))
        .filter(|w| w.level.eq_ignore_ascii_case(storey))
        .map(|mut w| {
            w.o += shift;
            w
        })
        .take(MAX_ELEMENTS)
        .collect();
    let refs: Vec<&super::walls::Wall> = walls.iter().collect();
    let len = dir.len();
    if !(len.is_finite() && len > 1e-12) {
        return (lines.iter().map(|(a, b)| (*a, *b, None)).collect(), Vec::new());
    }
    let dir = dir * (1.0 / len);
    let polys = vec![poly.to_vec()];
    let (bearings, _) = bearing_lines(&refs, sp, dir, &polys, upf);
    let rule_ft = |k: &str, d: f64| {
        super::super::provenance::rule_data(BEARING_RULE).get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d) * upf
    };
    let (min_span, end) = (rule_ft("min_span_ft", 2.0), rule_ft("end_bearing_ft", 4.0));
    let across = Vec2::new(-dir.y, dir.x);
    let mut spans = Vec::new();
    for (a, b) in lines.iter().take(MAX_PER_ELEMENT) {
        spans.extend(joist_spans(*a, *b, dir, a.dot(across), &bearings, min_span, end));
    }
    let segs = bearings.iter().map(|g| (dir * g.at + across * g.lo, dir * g.at + across * g.hi)).collect();
    (spans, segs)
}

/// A floor framed with joists across its shorter span, each line cut into pieces at the bearing
/// lines under it (counted per span), rim board round it, subfloor panels and the documents'
/// underlayment.
#[allow(clippy::too_many_arguments)]
fn framed_floor(
    level: &str,
    host: Handle,
    polys: &[Vec<Vec2>],
    top: f64,
    built: Option<&super::super::floorasm::Built>,
    walls: &[&super::walls::Wall],
    sp: &BuildingSpec,
    r: &Rules,
    upf: f64,
    drawn: Option<(&super::layout::Layout, &super::layout::Placed, Option<f64>)>,
    (openings, drawn_open, stairs, stair_rule): (&[Opening], &[(Vec2, Vec2)], &[super::stairframe::Stair], &super::stairframe::Numbers),
    batch: &mut Batch,
) {
    if bounds_of(polys).is_none() {
        return;
    }
    let mut fj = floor_joists(r, level);
    // A floor whose own notes give its joists' depth, where the documents' framing gives none
    // for it (Q6408).
    if fj.depth_from == "default"
        && let Some((d, member)) = built.and_then(|b| b.member.clone()).filter(|(d, _)| (4.0..=48.0).contains(d))
    {
        let src = Source::from_doc(SourceKind::Note, built.map_or("", |b| b.basis.as_str()));
        fj.depth = d;
        fj.depth_src = src.clone();
        fj.depth_from = key::LEVEL;
        fj.member = member;
        if r.fact("framing.floor_framing").is_none() {
            fj.src = src;
        }
    }
    let depth = fj.depth;
    // The floor element is the floor's topping and deck, its top the finished floor (Q6408): the
    // underlayment and the subfloor are its layers and the joists stand under them. A floor the
    // build gave no build-up has the rules' subfloor and the documents' underlayment.
    let (built_topping, built_deck) = built.map_or((None, None), |b| (b.topping_in, b.deck_in));
    let underlayment = match (built, built_topping) {
        (Some(b), Some(t)) => Some((
            t,
            r.fact("concrete.underlayment_in")
                .filter(|f| f.number == Some(t))
                .map_or_else(|| Source::from_doc(SourceKind::Note, &b.basis), |f| f.source_of()),
        )),
        (Some(_), None) => None,
        (None, _) => r.fact("concrete.underlayment_in").and_then(|f| f.number.map(|n| (n, f.source_of()))),
    };
    let sub_in = built_deck.unwrap_or_else(|| r.num("framing.subfloor_in", 0.75));
    let top_t = underlayment.as_ref().map_or(0.0, |u| u.0) / 12.0 * upf;
    let sub_t = sub_in / 12.0 * upf;
    let dz = depth / 12.0 * upf;
    let deck_top = top - top_t;
    let (z1, z0) = (deck_top - sub_t, deck_top - sub_t - dz);
    // The stairs and hoistways through this floor (Q6974): open in its framing and in every
    // layer laid on it, the subfloor and underlayment cut at their edges.
    let reach = (top - stair_rule.top_reach_in / 12.0 * upf).min(z0);
    let mut here = through(openings, polys, z0, reach, upf);
    if let Some((lo, hi)) = bounds_of(polys) {
        here.extend(drawn_open.iter().filter(|(a, b)| a.x < hi.x && b.x > lo.x && a.y < hi.y && b.y > lo.y).take(MAX_OPENINGS).copied());
    }
    let open = less_openings(polys, &here);
    if let Some((l, placed, below_top)) = drawn {
        // The stair rising to the floor (Q6864): its members laid under its flights and landings,
        // the floor's build-up over its framing their finish.
        let to_floor: Vec<&super::stairframe::Stair> = stairs.iter().filter(|s| s.rises_to(top, upf, stair_rule)).collect();
        drawn_framing(level, host, l, placed, below_top, fj.depth, z1, upf, (&to_floor, stairs, stair_rule, top - z1), batch);
        // What the layout leaves out of the floor, framed by the engineer's plans (Q6742).
        let members: Vec<(Vec2, Vec2, f64)> = placed.members.iter().map(|m| (m.a, m.b, m.w)).collect();
        let area_members = sp.floor_framing_of(level).map(|f| f.area_members.as_slice()).unwrap_or_default();
        frame_the_gaps(level, host, polys, &members, &here, area_members, &fj, z1, upf, batch);
    } else {
        rule_joists(level, host, (polys, &open), walls, sp, r, &fj, (z0, z1), upf, batch);
    }
    let left_open = (area_of(polys) - area_of(&open)) / (upf * upf);
    if left_open > 0.5 {
        batch.notes.push(format!(
            "{level}: {} stair or hoistway opening(s) through it ({} sf) left open in its framing, subfloor and underlayment, cut at their edges ({OPENING_RULE})",
            here.len(),
            left_open.round()
        ));
    }
    let first = batch.pieces.len();
    panels(
        &open,
        "framing",
        "sheathing",
        &format!("{} subfloor panel", inches_text(sub_in)),
        r,
        "framing.subfloor_in",
        level,
        host,
        &|_, _| (z1, deck_top),
        upf,
        batch,
    );
    if built_deck.is_some_and(|d| (d - r.num("framing.subfloor_in", 0.75)).abs() > 1e-9) {
        for p in batch.pieces.iter_mut().skip(first) {
            p.size = inches_text(sub_in);
        }
    }
    if let Some(u) = underlayment {
        let area = area_of(&open) / (upf * upf);
        let mut p = Piece::new("concrete", "underlayment", format!("{} gypsum cement underlayment", inches_text(u.0)), level, u.1);
        p.host = Some(host);
        p.size = inches_text(u.0);
        p.area_sf = area;
        p.volume_cf = area * u.0 / 12.0;
        p.custom = Some(prism(&open, deck_top, top));
        batch.push(p);
    }
}

/// The rule a floor's openings are left open in its layers by (`tradepractice.json`).
const OPENING_RULE: &str = "S-FLOOR-OPENING-LAYERS";
/// Most openings read from a model, and cut out of one polygon.
const MAX_OPENINGS: usize = 10_000;
const MAX_OPENINGS_PER_POLY: usize = 200;

/// A built element that opens the floors it crosses (a stair, a hoistway): its plan box and the
/// heights its body spans (sheet units).
#[derive(Clone, Copy, Debug)]
pub(super) struct Opening {
    lo: Vec2,
    hi: Vec2,
    z0: f64,
    z1: f64,
}

/// The model's elements of the opening kinds ([`OPENING_RULE`]'s `kinds`, else stairs and
/// hoistways), each as its box, and each elevator shaft its pit and overrun give (`shaft_parts`).
fn openings_of(d: &Drawing) -> Vec<Opening> {
    let data = super::super::provenance::rule_data(OPENING_RULE);
    let mut kinds: Vec<String> = data
        .get("kinds")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).take(50).map(str::to_ascii_lowercase).collect())
        .unwrap_or_default();
    if kinds.is_empty() {
        kinds = vec!["stair".into(), "hoistway".into()];
    }
    let part_words = |k: &str, d: &str| -> Vec<String> {
        data.get("shaft_parts")
            .and_then(|v| v.get(k))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).take(20).map(str::to_ascii_lowercase).collect())
            .unwrap_or_else(|| vec![d.to_string()])
    };
    let (bottoms, tops) = (part_words("bottom", "hoistway-pit"), part_words("top", "elevator-overrun"));
    let boxed = |e: &cadaddy_doc::Entity| {
        super::super::fieldview::mesh_box(e)
            .filter(|(lo, hi)| lo.iter().zip(hi).all(|(l, h)| l.is_finite() && h.is_finite() && h >= l))
            .map(|([x0, y0, z0], [x1, y1, z1])| Opening { lo: Vec2::new(x0, y0), hi: Vec2::new(x1, y1), z0, z1 })
    };
    let of = |words: &[String]| -> Vec<Opening> {
        d.model
            .iter()
            .filter(|e| super::super::wallgen::made_as(e).is_some_and(|k| words.iter().any(|w| w.eq_ignore_ascii_case(&k))))
            .filter_map(|e| boxed(e.as_ref()))
            .take(MAX_OPENINGS)
            .collect()
    };
    let mut out = of(&kinds);
    // An elevator's shaft by its pit and overrun: the pit's plan from its floor up to the top of
    // the overrun over it (all the way up with none); an overrun with no pit under it, its plan
    // all the way down.
    let (pits, overruns) = (of(&bottoms), of(&tops));
    let over = |a: &Opening, b: &Opening| a.lo.x < b.hi.x && a.hi.x > b.lo.x && a.lo.y < b.hi.y && a.hi.y > b.lo.y;
    for p in &pits {
        let top = overruns.iter().filter(|o| over(p, o) && o.z1 > p.z1).map(|o| o.z1).fold(f64::NAN, f64::max);
        out.push(Opening { z1: if top.is_nan() { f64::MAX } else { top }, ..*p });
    }
    for o in overruns.iter().filter(|o| !pits.iter().any(|p| over(p, o))) {
        out.push(Opening { z0: f64::MIN, ..*o });
    }
    out.truncate(MAX_OPENINGS);
    out
}

/// The stairs and hoistways each level's plan draws (its circulation outlines of
/// [`OPENING_RULE`]'s `plan_kinds`), by level (lower case), moved into the model by the level's
/// stacking move (`order`: the levels from the lowest, each with its move; a level with none
/// built is skipped). A kind in `plan_open_every_level` (a hoistway: a shaft) is open on every
/// level that draws it; another (a stair) only where the level under draws one over it too: the
/// flight below rises through that floor.
fn plan_openings(circulation: &[cadaddy_walk3d::Circulation], order: &[(String, Option<Vec2>)]) -> HashMap<String, Vec<(Vec2, Vec2)>> {
    let data = super::super::provenance::rule_data(OPENING_RULE);
    let words = |k: &str, d: &[&str]| -> Vec<String> {
        data.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).take(20).map(str::to_ascii_lowercase).collect())
            .unwrap_or_else(|| d.iter().map(|w| (*w).to_string()).collect())
    };
    let kinds = words("plan_kinds", &["stair", "hoistway"]);
    let every = words("plan_open_every_level", &["hoistway"]);
    let kind_of = |c: &cadaddy_walk3d::Circulation| match c.kind {
        cadaddy_walk3d::CirculationKind::Stair => "stair",
        cadaddy_walk3d::CirculationKind::Hoistway => "hoistway",
        cadaddy_walk3d::CirculationKind::Corridor => "corridor",
    };
    // Each level's drawn outlines of each kind, in the model.
    let rects_on = |level: &str, off: Vec2, kind: &str| -> Vec<(Vec2, Vec2)> {
        circulation
            .iter()
            .take(MAX_OPENINGS)
            .filter(|c| c.level.eq_ignore_ascii_case(level) && kind_of(c) == kind)
            .flat_map(|c| c.rects.iter().take(MAX_OPENINGS_PER_POLY))
            .map(|[a, b]| (Vec2::new(a[0].min(b[0]), a[1].min(b[1])) + off, Vec2::new(a[0].max(b[0]), a[1].max(b[1])) + off))
            .filter(|(a, b)| a.is_finite() && b.is_finite() && b.x > a.x && b.y > a.y)
            .collect()
    };
    let mut out: HashMap<String, Vec<(Vec2, Vec2)>> = HashMap::new();
    for (i, (level, off)) in order.iter().enumerate() {
        let Some(off) = off else { continue };
        let under = i.checked_sub(1).and_then(|j| order.get(j)).and_then(|(n, o)| o.map(|o| (n.as_str(), o)));
        for kind in &kinds {
            let mine = rects_on(level, *off, kind);
            let below = under.map(|(n, o)| rects_on(n, o, kind)).unwrap_or_default();
            let open = mine
                .into_iter()
                .filter(|(a, b)| every.contains(kind) || below.iter().any(|(c, d)| c.x.max(a.x) < d.x.min(b.x) && c.y.max(a.y) < d.y.min(b.y)));
            out.entry(level.to_ascii_lowercase()).or_default().extend(open);
        }
    }
    out
}

/// The openings through a floor whose framing's underside is at `z0`: those over its polygons
/// whose body starts under the framing and reaches up past `reach` (the lower of that underside
/// and the stair rule's reach under the floor's surface): a stair rising to the floor, a stair or
/// hoistway running on through it. A stair that starts on the floor is none of its.
fn through(openings: &[Opening], polys: &[Vec<Vec2>], z0: f64, reach: f64, upf: f64) -> Vec<(Vec2, Vec2)> {
    let Some((lo, hi)) = bounds_of(polys) else { return Vec::new() };
    let tol = 0.01 * upf / 12.0;
    openings
        .iter()
        .filter(|o| o.z0 < z0 - tol && o.z1 > reach + tol)
        .filter(|o| o.hi.x - o.lo.x > tol && o.hi.y - o.lo.y > tol)
        .filter(|o| o.lo.x < hi.x && o.hi.x > lo.x && o.lo.y < hi.y && o.hi.y > lo.y)
        .map(|o| (o.lo, o.hi))
        .collect()
}

/// Polygons less the plan boxes `openings` (Q6974): each polygon a box reaches is split into
/// the parts of it outside every box (its extents less the boxes cut into rectangles, row by
/// row, the polygon clipped to each); a polygon no box reaches is kept whole.
pub(super) fn less_openings(polys: &[Vec<Vec2>], openings: &[(Vec2, Vec2)]) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    for poly in polys.iter().take(10_000) {
        let Some((lo, hi)) = bounds_of(std::slice::from_ref(poly)) else {
            out.push(poly.clone());
            continue;
        };
        let hits: Vec<(Vec2, Vec2)> =
            openings.iter().filter(|(a, b)| a.x < hi.x && b.x > lo.x && a.y < hi.y && b.y > lo.y).take(MAX_OPENINGS_PER_POLY).copied().collect();
        if hits.is_empty() {
            out.push(poly.clone());
            continue;
        }
        let cuts = |from: f64, to: f64, at: &dyn Fn(&(Vec2, Vec2)) -> [f64; 2]| {
            let mut v = vec![from, to];
            v.extend(hits.iter().flat_map(at).filter(|c| *c > from && *c < to));
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            v
        };
        let xs = cuts(lo.x, hi.x, &|(a, b)| [a.x, b.x]);
        let ys = cuts(lo.y, hi.y, &|(a, b)| [a.y, b.y]);
        let mut keep = |x0: f64, x1: f64, y0: f64, y1: f64| {
            let c = clip_box(poly, Vec2::new(x0, y0), Vec2::new(x1, y1));
            if c.len() >= 3 && cadaddy_geom::shoelace(&c).abs() > 1e-9 {
                out.push(c);
            }
        };
        for row in ys.windows(2) {
            let [y0, y1] = row else { continue };
            let cy = (y0 + y1) / 2.0;
            let mut start: Option<f64> = None;
            for col in xs.windows(2) {
                let [x0, x1] = col else { continue };
                let cx = (x0 + x1) / 2.0;
                let open = hits.iter().any(|(a, b)| cx > a.x && cx < b.x && cy > a.y && cy < b.y);
                match (open, start) {
                    (false, None) => start = Some(*x0),
                    (true, Some(s)) => {
                        keep(s, *x0, *y0, *y1);
                        start = None;
                    }
                    _ => {}
                }
            }
            if let Some(s) = start {
                keep(s, hi.x, *y0, *y1);
            }
        }
    }
    out
}

/// The longest span between a floor's edges and the bearing lines across `dir` (drawing units).
fn longest_span(polys: &[Vec<Vec2>], dir: Vec2, bearings: &[Bearing]) -> f64 {
    let (d0, d1) = polys.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.dot(dir)), hi.max(p.dot(dir))));
    let mut at: Vec<f64> = bearings.iter().map(|g| g.at).filter(|t| *t > d0 && *t < d1).collect();
    at.sort_by(f64::total_cmp);
    let mut prev = d0;
    let mut longest = 0.0f64;
    for t in at.into_iter().chain(std::iter::once(d1)) {
        longest = longest.max(t - prev);
        prev = t;
    }
    longest
}

/// A floor's joists by the rule where no layout draws them ([`BEARING_RULE`]): they span the short
/// way between the lines that bear them (across the floor's shorter side, unless the other way's
/// longest span between its edges and the bearing lines across it is at most the rule's
/// `turn_span_share` of this way's), at the documents' spacing, each line cut at the bearing lines it
/// crosses; rim board round the outline. Each piece is marked inferred, with the rule.
#[allow(clippy::too_many_arguments)]
fn rule_joists(
    level: &str,
    host: Handle,
    (polys, open): (&[Vec<Vec2>], &[Vec<Vec2>]),
    walls: &[&super::walls::Wall],
    sp: &BuildingSpec,
    r: &Rules,
    fj: &FloorJoists,
    (z0, z1): (f64, f64),
    upf: f64,
    batch: &mut Batch,
) {
    let (spacing, depth, series) = (fj.spacing, fj.depth, fj.series.clone());
    let j_src = fj.src.clone();
    let (y_lines, y_look) = bearing_lines(walls, sp, Vec2::new(0.0, 1.0), polys, upf);
    let (x_lines, x_look) = bearing_lines(walls, sp, Vec2::new(1.0, 0.0), polys, upf);
    let (sy, sx) = (longest_span(polys, Vec2::new(0.0, 1.0), &y_lines), longest_span(polys, Vec2::new(1.0, 0.0), &x_lines));
    // Across the floor's shorter side, unless the other way's longest span is markedly shorter.
    let share = super::super::provenance::rule_data(BEARING_RULE)
        .get("turn_span_share")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.75)
        .clamp(0.1, 1.0);
    let usual_y = bounds_of(polys).is_none_or(|(lo, hi)| hi.x - lo.x >= hi.y - lo.y);
    let take_y = if usual_y { sx > share * sy } else { sy <= share * sx };
    let (dir, bearings, look) = if take_y { (Vec2::new(0.0, 1.0), y_lines, y_look) } else { (Vec2::new(1.0, 0.0), x_lines, x_look) };
    let truss = fj.member == "truss";
    let kind_name = if truss { "floor truss" } else { "I-joist" };
    let item = if series.is_empty() { format!("{} {kind_name}", inches_text(depth)) } else { format!("{} {series} {kind_name}", inches_text(depth)) };
    let w = 2.5 / 12.0 * upf;
    let basis = format!(
        "no framing layout draws this floor's members: joists at the documents' spacing spanning the short way between the lines that bear them ({BEARING_RULE}, longest span {})",
        cadaddy_walk3d::feet(if take_y { sy } else { sx } / upf)
    );
    let pct = |v: f64| (v * 100.0).round();
    batch.notes.push(if bearings.is_empty() {
        format!(
            "{level}: the joists span the floor in one piece: no bearing line under it ({} walls, {} across the joists, {} kept from bearing by their type; the longest line of the others runs {}% of the floor's length, a bearing line {}%)",
            look.walls,
            look.across,
            look.not_bearing,
            pct(look.longest),
            pct(look.fraction)
        )
    } else {
        let d0 = polys.iter().flatten().map(|p| p.dot(dir)).fold(f64::INFINITY, f64::min);
        let lines: Vec<String> = bearings.iter().take(12).map(|g| format!("{} ({})", cadaddy_walk3d::feet((g.at - d0) / upf), g.what)).collect();
        format!(
            "{level}: the joists span between the outside walls and {} bearing lines under the floor ({BEARING_RULE}): {}",
            bearings.len(),
            lines.join(", ")
        )
    });
    let rule = super::super::provenance::rule(BEARING_RULE);
    let rule_ft = |k: &str, d: f64| {
        super::super::provenance::rule_data(BEARING_RULE).get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d) * upf
    };
    let (min_span, end) = (rule_ft("min_span_ft", 2.0), rule_ft("end_bearing_ft", 4.0));
    let across = Vec2::new(-dir.y, dir.x);
    if fj.depth_from == "default" {
        batch.notes.push(format!(
            "{level}: the documents give no joist depth for this floor, so its joists are the default {} ({})",
            inches_text(depth),
            fj.depth_src.doc.as_deref().unwrap_or_default().chars().take(120).collect::<String>()
        ));
    }
    if let Some((d, s)) = &fj.design_depth {
        batch.notes.push(format!(
            "{level}: joists built {} as the joist layout gives them; the design value {} ({}) is kept beside them",
            inches_text(depth),
            inches_text(*d),
            s.doc.as_deref().unwrap_or_default().chars().take(120).collect::<String>()
        ));
    }
    // Each joist line over the floor less its openings: a joist stops at a stair or hoistway's
    // edge (Q6974).
    for line in lines_across(open, dir, spacing / 12.0 * upf, w) {
        for (a, b) in line {
            let x = a.dot(across);
            for (pa, pb, bears) in joist_spans(a, b, dir, x, &bearings, min_span, end) {
                let mut p = Piece::new("framing", "joist", item.clone(), level, j_src.clone());
                p.host = Some(host);
                p.size = inches_text(depth);
                p.ty = if !series.is_empty() {
                    series.clone()
                } else if truss {
                    "floor truss".into()
                } else {
                    "I-joist".into()
                };
                p.length_ft = pa.dist(pb) / upf;
                p = p.with("spacing_in", num_text(spacing), fj.spacing_src.clone()).with("depth_in", num_text(depth), fj.depth_src.clone());
                if fj.depth_from != key::LEVEL {
                    p = p.computed(
                        "depth_from",
                        if fj.depth_from == "default" { "default: not given for this floor" } else { "the documents' depth for the building" },
                    );
                }
                if let Some((d, s)) = &fj.design_depth {
                    p = p.with("design_depth_in", num_text(*d), s.clone());
                }
                if let Some(bears) = bears {
                    p = p.with("bears_on", bears, Source::from_doc(SourceKind::Rule, &rule.basis_for("")));
                }
                p.inferred = Some(basis.clone());
                p.blocks.push(Block::new(pa, pb, w, z0, z1));
                batch.push(p);
            }
        }
    }
    // Rim board round the outline: one piece per straight run of its edge.
    for (a, b) in outline_runs(polys, upf * 1e-3) {
        let mut p = Piece::new("framing", "rim", format!("{} {}", inches_text(depth), r.text("framing.rim_item")), level, j_src.clone());
        p.host = Some(host);
        p.size = inches_text(depth);
        p.length_ft = a.dist(b) / upf;
        p.inferred = Some("no framing layout draws this floor's rim: rim board round the floor's outline".into());
        p.blocks.push(Block::new(a, b, 1.25 / 12.0 * upf, z0, z1));
        batch.push(p);
    }
}

/// A floor framed as its framing layout draws it (Q6688): each drawn member one piece of its
/// table row's kind, depth, product and plies at its drawn place, length and turn (a rim board
/// longer than its stock cut to it); a column from the floor under up to the member it carries.
/// Each label's pieces are checked against the table's count. A member over the stair rising to
/// the floor (`to_floor`) that would stand in its headroom is laid as the stair's framing, under
/// its flights and landings less the floor's `finish` (Q6864); a member left in the clear
/// headroom over any of the `stairs` is said.
#[allow(clippy::too_many_arguments)]
fn drawn_framing(
    level: &str,
    host: Handle,
    l: &super::layout::Layout,
    placed: &super::layout::Placed,
    below_top: Option<f64>,
    default_depth: f64,
    z1: f64,
    upf: f64,
    (to_floor, stairs, stair_rule, finish): (&[&super::stairframe::Stair], &[super::stairframe::Stair], &super::stairframe::Numbers, f64),
    batch: &mut Batch,
) {
    let kind_of = |k: &str| -> &'static str {
        match k {
            "blocking" => "blocking",
            "rim" => "rim",
            "beam" => "beam",
            "column" => "column",
            _ => "joist",
        }
    };
    // A member left to others whose label gives only its thickness (`2X BY OTHERS`) is the
    // deepest of that lumber the floor's framing takes, flush with it (Q6742).
    let depth_of = |row: &super::layout::Row| {
        if row.depth_in > 0.0 {
            row.depth_in
        } else if row.by_others {
            let thick = row.description.split_once(['X', 'x']).and_then(|(t, _)| t.trim().parse::<u32>().ok()).unwrap_or(2);
            super::super::elementadd::lumber_sizes(thick)
                .iter()
                .map(|s| s[1])
                .filter(|d| *d <= default_depth + 1e-9)
                .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.max(d))))
                .unwrap_or(default_depth)
        } else {
            default_depth
        }
    };
    // The members a column carries: the deepest beam or joist over it.
    let carried = |c: Vec2, w: f64| {
        placed
            .members
            .iter()
            .filter_map(|m| l.rows.get(m.row).filter(|r| r.kind == "beam" || r.kind == "joist").map(|r| (m, depth_of(r))))
            .filter(|(m, _)| {
                let d = m.b - m.a;
                let l2 = d.len2();
                let t = if l2 > 0.0 { ((c - m.a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
                c.dist(m.a + d * t) <= (w + m.w) / 2.0 + 0.25 * upf
            })
            .map(|(_, d)| d)
            .fold(0.0f64, f64::max)
    };
    let mut drawn: BTreeMap<String, f64> = BTreeMap::new();
    let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
    // The stair framing laid (by part, and the stairs), and each member's body for the headroom
    // check: its label, plan line, width and its underside and top at each end.
    let mut stair_parts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut stair_names: BTreeSet<String> = BTreeSet::new();
    let mut bodies: Vec<(String, Vec2, Vec2, f64, [f64; 4])> = Vec::new();
    for m in &placed.members {
        let Some(row) = l.rows.get(m.row) else { continue };
        let kind = kind_of(&row.kind);
        let depth = depth_of(row);
        let plies = row.plies.max(1.0);
        let what = if row.description.is_empty() { row.section.clone() } else { row.description.clone() };
        let item =
            if plies > 1.0 { format!("{} {what}, {}-ply", inches_text(depth), num_text(plies)) } else { format!("{} {what}", inches_text(depth)) };
        let src = Source::from_doc(doc_kind(&l.source), &format!("{} (the layout draws {})", l.source, row.label));
        let piece = |length_ft: f64| {
            let mut p = Piece::new("framing", kind, item.clone(), level, src.clone());
            p.host = Some(host);
            p.size = inches_text(depth);
            p.ty = what.clone();
            p.length_ft = length_ft;
            if plies > 1.0 {
                p.qty = plies;
            }
            p = p.with("label", row.label.clone(), src.clone()).with("depth_in", num_text(depth), src.clone());
            if plies > 1.0 {
                p = p.with("plies", num_text(plies), src.clone());
            }
            if row.by_others {
                p = p.with("scope", "by others", src.clone());
            }
            p
        };
        // A member of the stair rising to the floor: under its flight or landing (Q6864).
        let dz = depth / 12.0 * upf;
        if kind != "column"
            && let Some(laid) = to_floor.iter().find_map(|s| s.lay(m.a, m.b, m.w, z1, dz, finish, upf, stair_rule))
        {
            let plan = m.a.dist(m.b);
            let end = if plan > 1e-9 { m.b } else { m.a + Vec2::new(m.w, 0.0) };
            let slope = if plan > 1e-9 { (laid.zb - laid.za) / plan } else { 0.0 };
            let stretch = (1.0 + slope * slope).sqrt();
            let mesh = super::stairframe::sloped_box(m.a, end, m.w, (laid.za, laid.zb), dz * stretch, (laid.floor_a, laid.floor_b));
            let z = |i: usize| mesh.vertices.get(i).map_or(f64::NAN, |v| v.z);
            let (ba, bb, ta, tb) = (z(0), z(1), z(4), z(5));
            if ![ba, bb, ta, tb].iter().all(|v| v.is_finite()) {
                continue;
            }
            let what_part = match laid.part {
                "stringer" => "a stringer along its flight, its top on the line through the flight's nosings less the finish",
                "flight" => "framing across its flight, its top on the line through the flight's nosings less the finish",
                _ => "its landing's framing, its top the landing's surface less the finish",
            };
            let mut p = piece(plan * stretch / upf).with("stair", laid.stair.clone(), src.clone()).computed("stair_part", laid.part).computed(
                "body",
                format!("{}'s {what_part}: the finish is the floor's build-up over its framing, {}", laid.stair, inches_text(finish / upf * 12.0)),
            );
            p.derived = Some(format!("{}: the member it draws over {}, laid as {what_part} ({})", l.source, laid.stair, super::stairframe::RULE));
            p.blocks.push(Block::new(m.a, end, m.w, ba.min(bb), ta.max(tb)));
            p.custom = Some(mesh);
            batch.push(p);
            bodies.push((row.label.clone(), m.a, end, m.w, [ba, bb, ta, tb]));
            *drawn.entry(row.label.clone()).or_default() += plies;
            *by_kind.entry(kind).or_default() += 1;
            *stair_parts.entry(laid.part).or_default() += 1;
            stair_names.insert(laid.stair);
            continue;
        }
        let (zb, zt) = if kind == "column" {
            let over = carried(m.a.mid(m.b), m.w);
            // A post under the stair's landing stops under the landing's framing (Q6864).
            let landing = to_floor.iter().find_map(|s| s.lay(m.a, m.b, m.w, z1, dz, finish, upf, stair_rule)).filter(|l| l.part == "landing");
            let top = match landing {
                Some(l) => {
                    *stair_parts.entry("landing post").or_default() += 1;
                    stair_names.insert(l.stair);
                    l.za - if over > 0.0 { over } else { default_depth } / 12.0 * upf
                }
                None => z1 - over.max(default_depth) / 12.0 * upf,
            };
            (below_top.unwrap_or(top - 9.0 * upf), top)
        } else {
            (z1 - depth / 12.0 * upf, z1)
        };
        if zt.is_nan() || zb.is_nan() || zt <= zb {
            continue;
        }
        // A rim board's run is cut to its stock lengths.
        let len_ft = m.a.dist(m.b) / upf;
        let cuts = match row.length_ft.filter(|s| kind == "rim" && *s > 1.0 && len_ft > *s * 1.02) {
            Some(stock) => lapped_pieces(len_ft, stock, 0.0),
            None => vec![len_ft],
        };
        let dir = if len_ft > 0.0 { (m.b - m.a) / (len_ft * upf) } else { Vec2::new(1.0, 0.0) };
        let mut at = m.a;
        for cut in cuts {
            let end = at + dir * (cut * upf);
            let mut p = piece(if kind == "column" { (zt - zb) / upf } else { cut });
            let to = if end.dist(at) > 1e-9 { end } else { at + dir * m.w };
            p.blocks.push(Block::new(at, to, m.w, zb, zt));
            batch.push(p);
            if kind != "column" {
                bodies.push((row.label.clone(), at, to, m.w, [zb, zb, zt, zt]));
            }
            *drawn.entry(row.label.clone()).or_default() += plies;
            *by_kind.entry(kind).or_default() += 1;
            at = end;
        }
    }
    let kinds = by_kind.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
    batch
        .notes
        .push(format!("{level}: framed as its framing layout draws it ({}; scale from {}; laid on {}): {kinds}", l.source, l.scale_from, placed.how));
    if !stair_parts.is_empty() {
        let n: usize = stair_parts.values().sum();
        let parts = stair_parts.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
        let names = stair_names.into_iter().collect::<Vec<_>>().join(", ");
        batch.notes.push(format!(
            "{level}: {n} members the layout draws over {names} laid as the stair's framing, not the floor's ({parts}; {})",
            super::stairframe::RULE
        ));
    }
    // A member left in the clear headroom over a stair's flight or landing.
    let mut in_headroom: BTreeMap<String, usize> = BTreeMap::new();
    for (label, a, b, w, [ba, bb, ta, tb]) in &bodies {
        let bottom = |t: f64| ba + (bb - ba) * t;
        let top = |t: f64| ta + (tb - ta) * t;
        if stairs.iter().any(|s| !s.clashes(*a, *b, *w, &bottom, &top, upf, stair_rule).is_empty()) {
            *in_headroom.entry(label.clone()).or_default() += 1;
        }
    }
    if !in_headroom.is_empty() {
        let n: usize = in_headroom.values().sum();
        let labels = in_headroom.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
        batch.notes.push(format!(
            "{level}: {n} members the layout draws stand in the {}\" clear headroom over a stair ({labels}): laid as drawn; check them against the stair ({})",
            num_text(stair_rule.headroom_in),
            super::stairframe::RULE
        ));
    }
    // Each label's pieces against the table's count.
    let mut checks = Vec::new();
    let mut off = Vec::new();
    for row in l.rows.iter().filter(|r| r.kind != "hardware") {
        let Some(want) = row.pcs.filter(|n| *n > 0.0) else { continue };
        let got = drawn.get(&row.label).copied().unwrap_or(0.0);
        checks.push(format!("{} {}/{}", row.label, num_text(got), num_text(want)));
        if (got - want).abs() > 0.5 {
            off.push(format!("{} {} drawn, {} listed", row.label, num_text(got), num_text(want)));
        }
    }
    if !checks.is_empty() {
        batch.notes.push(format!("{level}: the layout's pieces against its table (drawn/listed): {}", checks.join(", ")));
    }
    if !off.is_empty() {
        batch.notes.push(format!("{level}: the layout draws other counts than its table lists: {}", off.join("; ")));
    }
}

/// The rule that frames a floor's area its framing layout leaves out ([`GAP_RULE`] in
/// `tradepractice.json`, Q6742).
const GAP_RULE: &str = "S-FLOOR-FRAMING-GAP";
/// Most cells a floor's coverage grid has (its cells grow on a bigger floor).
const MAX_GAP_CELLS: f64 = 4_000_000.0;
/// Most areas framed on one floor.
const MAX_GAPS: usize = 2_000;

/// A member a gap is framed with: what it is, how wide and deep (inches), its spacing, its source
/// and how it was made (derived from a framing plan's note, else inferred by the rule).
struct GapMember {
    item: String,
    size: String,
    ty: String,
    width_in: f64,
    depth_in: f64,
    plies: f64,
    spacing_in: f64,
    src: Source,
    derived: Option<String>,
    inferred: Option<String>,
}

/// One area of the floor no member of its layout covers, as grid cells.
struct Gap {
    cells: Vec<usize>,
    lo: (usize, usize),
    hi: (usize, usize),
}

/// The cells of a grid (`nx` by `ny`, 1 = uncovered) left by opening it with a square of
/// `2r + 1` cells: those inside a fully uncovered square of that size (eroded), grown back by it.
fn opened(cell: &[u8], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    let n = nx * ny;
    // Summed-area table of a mask: `(nx + 1) * (ny + 1)`.
    let table = |on: &dyn Fn(usize) -> bool| -> Vec<u32> {
        let w = nx + 1;
        let mut t = vec![0u32; w * (ny + 1)];
        for j in 0..ny {
            let mut row = 0u32;
            for i in 0..nx {
                row += u32::from(on(j * nx + i));
                let above = t.get(j * w + i + 1).copied().unwrap_or(0);
                if let Some(v) = t.get_mut((j + 1) * w + i + 1) {
                    *v = above + row;
                }
            }
        }
        t
    };
    // Cells set in the box `i0..=i1`, `j0..=j1`.
    let count = |t: &[u32], i0: usize, j0: usize, i1: usize, j1: usize| -> u32 {
        let w = nx + 1;
        let at = |i: usize, j: usize| t.get(j * w + i).copied().unwrap_or(0);
        (at(i1 + 1, j1 + 1) + at(i0, j0)).saturating_sub(at(i0, j1 + 1) + at(i1 + 1, j0))
    };
    let open = |k: usize| cell.get(k) == Some(&1);
    let full = u32::try_from((2 * r + 1) * (2 * r + 1)).unwrap_or(u32::MAX);
    let t1 = table(&open);
    let eroded: Vec<bool> = (0..n)
        .map(|k| {
            let (i, j) = (k % nx, k / nx);
            open(k) && i >= r && j >= r && i + r < nx && j + r < ny && count(&t1, i - r, j - r, i + r, j + r) == full
        })
        .collect();
    let t2 = table(&|k| eroded.get(k).copied().unwrap_or(false));
    (0..n)
        .map(|k| {
            let (i, j) = (k % nx, k / nx);
            open(k) && count(&t2, i.saturating_sub(r), j.saturating_sub(r), (i + r).min(nx - 1), (j + r).min(ny - 1)) > 0
        })
        .collect()
}

/// The floor's area a framing layout draws no member over, framed (Q6742): the floor is the
/// union of its supplier's layout and the engineer's framing plans. A grid over the floor marks
/// each cell within reach (half a usual bay) of a laid member; the cells left, joined into areas,
/// are framed where an area is wider and larger than the rule's least (a strip along a wall is
/// not a gap); a stair or hoistway the model has through the floor stays open. Each area is framed the short way at its spacing, flush with the
/// layout's members, with the member the floor's framing plans label over an area (`2X8 @ 16"
/// O.C.`, derived from that note), else the floor's own joists (inferred by the rule).
#[allow(clippy::too_many_arguments)]
fn frame_the_gaps(
    level: &str,
    host: Handle,
    polys: &[Vec<Vec2>],
    members: &[(Vec2, Vec2, f64)],
    openings: &[(Vec2, Vec2)],
    area_members: &[cadaddy_walk3d::AreaMember],
    fj: &FloorJoists,
    z1: f64,
    upf: f64,
    batch: &mut Batch,
) {
    let Some((lo, hi)) = bounds_of(polys) else { return };
    let data = super::super::provenance::rule_data(GAP_RULE);
    let num = |k: &str, d: f64| data.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d);
    let reach = num("reach_in", 14.0) / 12.0 * upf;
    let end_reach = num("end_reach_in", 3.0) / 12.0 * upf;
    let min_width = num("min_width_ft", 2.0) * upf;
    let min_area = num("min_area_sf", 16.0) * upf * upf;
    let min_len = num("min_length_ft", 1.0) * upf;
    let mut g = num("cell_in", 3.0).max(0.5) / 12.0 * upf;
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w.is_finite() && h.is_finite() && g > 0.0) {
        return;
    }
    let want = (w / g).ceil() * (h / g).ceil();
    if want > MAX_GAP_CELLS {
        g *= (want / MAX_GAP_CELLS).sqrt();
    }
    let nx = ((w / g).ceil() as usize).max(1);
    let ny = ((h / g).ceil() as usize).max(1);
    let Some(n) = nx.checked_mul(ny).filter(|n| (*n as f64) <= MAX_GAP_CELLS * 1.1) else { return };
    let centre = |i: usize, j: usize| Vec2::new(lo.x + (i as f64 + 0.5) * g, lo.y + (j as f64 + 0.5) * g);
    // 0 off the floor, 1 on it and uncovered, 2 covered by a member.
    let mut cell = vec![0u8; n];
    for j in 0..ny {
        let y = lo.y + (j as f64 + 0.5) * g;
        let origin = Vec2::new(lo.x - g, y);
        for (t0, t1) in spans(polys, origin, Vec2::new(1.0, 0.0)) {
            let (x0, x1) = (origin.x + t0, origin.x + t1);
            let i0 = (((x0 - lo.x) / g - 0.5).ceil().max(0.0)) as usize;
            let i1 = (((x1 - lo.x) / g - 0.5).floor().max(-1.0) + 1.0) as usize;
            for i in i0..i1.min(nx) {
                if let Some(c) = cell.get_mut(j * nx + i) {
                    *c = 1;
                }
            }
        }
    }
    // A stair or hoistway through the floor is open: no member is laid over it.
    for (olo, ohi) in openings.iter().take(10_000) {
        let ci = |x: f64| (((x - lo.x) / g).floor().max(0.0) as usize).min(nx);
        let cj = |y: f64| (((y - lo.y) / g).floor().max(0.0) as usize).min(ny);
        for j in cj(olo.y)..cj(ohi.y) {
            for i in ci(olo.x)..ci(ohi.x) {
                if let Some(c) = cell.get_mut(j * nx + i) {
                    *c = 0;
                }
            }
        }
    }
    for (a, b, mw) in members.iter().take(MAX_PER_ELEMENT * 4) {
        let len = a.dist(*b);
        let dir = if len > 1e-9 { (*b - *a) / len } else { Vec2::new(1.0, 0.0) };
        let (side, ends) = (mw / 2.0 + reach, mw / 2.0 + end_reach);
        let pad = side.max(ends);
        let (bx0, bx1) = (a.x.min(b.x) - pad, a.x.max(b.x) + pad);
        let (by0, by1) = (a.y.min(b.y) - pad, a.y.max(b.y) + pad);
        let ci = |x: f64| (((x - lo.x) / g).floor().max(0.0) as usize).min(nx);
        let cj = |y: f64| (((y - lo.y) / g).floor().max(0.0) as usize).min(ny);
        for j in cj(by0)..(cj(by1) + 1).min(ny) {
            for i in ci(bx0)..(ci(bx1) + 1).min(nx) {
                let p = centre(i, j) - *a;
                let t = p.dot(dir);
                let off = (p.x * dir.y - p.y * dir.x).abs();
                if t >= -ends
                    && t <= len + ends
                    && off <= side
                    && let Some(c) = cell.get_mut(j * nx + i).filter(|c| **c == 1)
                {
                    *c = 2;
                }
            }
        }
    }
    // The uncovered cells joined into areas, a strip narrower than the least gap (along a wall,
    // past the members' ends) left out so it joins none.
    let r = ((min_width / 2.0) / g).floor().clamp(0.0, 1000.0) as usize;
    let wide = opened(&cell, nx, ny, r);
    let is_gap = |k: usize| wide.get(k).copied().unwrap_or(false);
    let mut seen = vec![false; n];
    let mut gaps: Vec<Gap> = Vec::new();
    for start in 0..n {
        if !is_gap(start) || seen.get(start).copied().unwrap_or(true) || gaps.len() >= MAX_GAPS {
            continue;
        }
        let mut gap = Gap { cells: Vec::new(), lo: (start % nx, start / nx), hi: (start % nx, start / nx) };
        let mut stack = vec![start];
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        while let Some(k) = stack.pop() {
            let (i, j) = (k % nx, k / nx);
            gap.cells.push(k);
            gap.lo = (gap.lo.0.min(i), gap.lo.1.min(j));
            gap.hi = (gap.hi.0.max(i), gap.hi.1.max(j));
            let near = [
                (i.checked_sub(1), Some(j)),
                (Some(i + 1).filter(|x| *x < nx), Some(j)),
                (Some(i), j.checked_sub(1)),
                (Some(i), Some(j + 1).filter(|y| *y < ny)),
            ];
            for (a, b) in near {
                let Some(m) = a.zip(b).map(|(a, b)| b * nx + a) else { continue };
                if is_gap(m) && !seen.get(m).copied().unwrap_or(true) {
                    if let Some(s) = seen.get_mut(m) {
                        *s = true;
                    }
                    stack.push(m);
                }
            }
        }
        gaps.push(gap);
    }
    // The member the gaps are framed with.
    let usable: Vec<&cadaddy_walk3d::AreaMember> = area_members
        .iter()
        .filter(|m| m.depth_in.is_finite() && (2.0..=48.0).contains(&m.depth_in) && m.width_in > 0.0 && (4.0..=48.0).contains(&m.spacing_in))
        .collect();
    let gm = match usable.first() {
        Some(m) => {
            let plies = m.plies.clamp(1.0, 6.0);
            GapMember {
                item: format!("{} {} joist", inches_text(m.depth_in), m.size),
                size: m.size.clone(),
                ty: m.size.clone(),
                width_in: m.width_in * plies,
                depth_in: m.depth_in,
                plies,
                spacing_in: m.spacing_in,
                src: Source::from_doc(SourceKind::Note, &m.source),
                derived: Some(format!("{}: the framing plan's members where the layout draws none ({GAP_RULE})", m.source)),
                inferred: None,
            }
        }
        None => {
            let kind_name = if fj.member == "truss" { "floor truss" } else { "I-joist" };
            let item = if fj.series.is_empty() {
                format!("{} {kind_name}", inches_text(fj.depth))
            } else {
                format!("{} {} {kind_name}", inches_text(fj.depth), fj.series)
            };
            GapMember {
                item,
                size: inches_text(fj.depth),
                ty: if fj.series.is_empty() { kind_name.to_string() } else { fj.series.clone() },
                width_in: 2.5,
                depth_in: fj.depth,
                plies: 1.0,
                spacing_in: fj.spacing,
                src: fj.src.clone(),
                derived: None,
                inferred: Some(format!(
                    "no document labels members where the framing layout draws none: the floor's joists at its spacing, the short way across the area ({GAP_RULE})"
                )),
            }
        }
    };
    let step = gm.spacing_in / 12.0 * upf;
    let mw = gm.width_in / 12.0 * upf;
    let (zb, zt) = (z1 - gm.depth_in / 12.0 * upf, z1);
    if !(step > 0.0 && zt > zb) {
        return;
    }
    let mut label = vec![u32::MAX; n];
    let (mut built, mut areas, mut area_sf) = (0usize, 0usize, 0.0f64);
    for (gi, gap) in gaps.iter().enumerate() {
        let area = gap.cells.len() as f64 * g * g;
        let (bw, bh) = ((gap.hi.0 - gap.lo.0 + 1) as f64 * g, (gap.hi.1 - gap.lo.1 + 1) as f64 * g);
        let long = bw.max(bh);
        if area < min_area || long <= 0.0 || area / long < min_width {
            continue;
        }
        let (x0, y0) = (lo.x + gap.lo.0 as f64 * g, lo.y + gap.lo.1 as f64 * g);
        let (x1, y1) = (x0 + bw, y0 + bh);
        for k in &gap.cells {
            if let Some(l) = label.get_mut(*k) {
                *l = u32::try_from(gi).unwrap_or(u32::MAX - 1);
            }
        }
        let tag = u32::try_from(gi).unwrap_or(u32::MAX - 1);
        // The short way: members run along y in an area longer along x.
        let along_y = bw >= bh;
        let (a0, a1) = if along_y { (x0, x1) } else { (y0, y1) };
        let mut at = a0 + step / 2.0;
        let mut made = 0usize;
        while at < a1 && made < MAX_PER_ELEMENT {
            // The cells of this line, along the members' way.
            let (fixed, run_lo, run_hi) = if along_y {
                (((at - lo.x) / g).floor().max(0.0) as usize, gap.lo.1, gap.hi.1)
            } else {
                (((at - lo.y) / g).floor().max(0.0) as usize, gap.lo.0, gap.hi.0)
            };
            let idx = |k: usize| if along_y { k * nx + fixed } else { fixed * nx + k };
            let mut k = run_lo;
            while k <= run_hi {
                if label.get(idx(k)) != Some(&tag) {
                    k += 1;
                    continue;
                }
                let s0 = k;
                while k <= run_hi && label.get(idx(k)) == Some(&tag) {
                    k += 1;
                }
                let (t0, t1) = (s0 as f64 * g, k as f64 * g);
                if t1 - t0 < min_len {
                    continue;
                }
                let (pa, pb) =
                    if along_y { (Vec2::new(at, lo.y + t0), Vec2::new(at, lo.y + t1)) } else { (Vec2::new(lo.x + t0, at), Vec2::new(lo.x + t1, at)) };
                let mut p = Piece::new("framing", "joist", gm.item.clone(), level, gm.src.clone());
                p.host = Some(host);
                p.size = inches_text(gm.depth_in);
                p.ty = gm.ty.clone();
                p.length_ft = pa.dist(pb) / upf;
                if gm.plies > 1.0 {
                    p.qty = gm.plies;
                }
                p = p
                    .with("spacing_in", num_text(gm.spacing_in), gm.src.clone())
                    .with("depth_in", num_text(gm.depth_in), gm.src.clone())
                    .with("nominal", gm.size.clone(), gm.src.clone())
                    .computed("framed_as", "where the framing layout draws no member");
                p.derived = gm.derived.clone();
                p.inferred = gm.inferred.clone();
                p.blocks.push(Block::new(pa, pb, mw, zb, zt));
                batch.push(p);
                made += 1;
            }
            at += step;
        }
        if made > 0 {
            built += made;
            areas += 1;
            area_sf += area / (upf * upf);
        }
    }
    if built > 0 {
        let from = match (&gm.derived, usable.len()) {
            (Some(_), 1) => {
                format!("the framing plan's {} @ {}\" o.c. ({})", gm.size, num_text(gm.spacing_in), gm.src.doc.as_deref().unwrap_or_default())
            }
            (Some(_), k) => format!(
                "the framing plan's {} @ {}\" o.c. ({}), the first of the {k} it labels over areas",
                gm.size,
                num_text(gm.spacing_in),
                gm.src.doc.as_deref().unwrap_or_default()
            ),
            (None, _) => format!("the floor's joists by the rule, no framing plan labelling other members ({GAP_RULE})"),
        };
        batch
            .notes
            .push(format!("{level}: {built} members framed where its framing layout draws none ({areas} areas, {} sf; {from})", area_sf.round()));
    }
}

/// Panels (subfloor, roof sheathing) over polygons, each where it lands; `z` gives a panel's
/// underside and top from its corners (a roof's sheathing lies on the members under it).
#[allow(clippy::too_many_arguments)]
fn panels(
    polys: &[Vec<Vec2>],
    trade: &'static str,
    kind: &'static str,
    item: &str,
    r: &Rules,
    thick_path: &str,
    level: &str,
    host: Handle,
    z: &dyn Fn(Vec2, Vec2) -> (f64, f64),
    upf: f64,
    batch: &mut Batch,
) {
    let Some((lo, hi)) = bounds_of(polys) else { return };
    let dims = r.nums("framing.panel_ft");
    let (pw, pl) = (dims.first().copied().unwrap_or(4.0) * upf, dims.get(1).copied().unwrap_or(8.0) * upf);
    let mut y = lo.y;
    let mut n = 0;
    while y < hi.y - 1e-6 && n < MAX_PER_ELEMENT * 4 {
        let mut x = lo.x;
        while x < hi.x - 1e-6 && n < MAX_PER_ELEMENT * 4 {
            let (a, b) = (Vec2::new(x, y), Vec2::new((x + pl).min(hi.x), (y + pw).min(hi.y)));
            let cut: Vec<Vec<Vec2>> = polys.iter().map(|p| clip_box(p, a, b)).filter(|c| c.len() >= 3).collect();
            let land: f64 = cut.iter().map(|c| cadaddy_geom::shoelace(c).abs()).sum();
            if land > 0.01 * upf * upf {
                let mut p = Piece::new(trade, kind, format!("{item}, {}x{}", num_text(pw / upf), num_text(pl / upf)), level, r.source(thick_path));
                p.host = Some(host);
                p.size = inches_text(r.num(thick_path, 0.75));
                p.area_sf = land / (upf * upf);
                p = p.computed("cut", if land < pw * pl * 0.999 { "true" } else { "false" }).with(
                    "sheet_ft",
                    format!("{}x{}", num_text(pw / upf), num_text(pl / upf)),
                    r.source("framing.panel_ft"),
                );
                let cy = (a.y + b.y) / 2.0;
                let (z0, z1) = z(a, b);
                p.blocks.push(Block::new(Vec2::new(a.x, cy), Vec2::new(b.x, cy), b.y - a.y, z0, z1));
                // A panel the outline cuts is the part of the sheet inside it, never the whole
                // sheet past the floor's or roof's edge (Q6845).
                if land < pw * pl * 0.999 {
                    p.custom = Some(prism(&cut, z0, z1));
                }
                batch.push(p);
            }
            x += pl;
            n += 1;
        }
        y += pw;
    }
}

/// A framing member the roof build made over a roof (`exterior::ROOF_MEMBER`): its element,
/// level, member kind (`truss`, `joist`), body, and the values it was laid out with.
struct RoofMember {
    handle: Handle,
    level: String,
    kind: &'static str,
    mesh: Mesh,
    block: Block,
    lf: f64,
    depth_in: f64,
    spacing_in: f64,
    /// A truss the layout draws (Q6690): its label, type and plies.
    mark: String,
    truss_type: String,
    ply: u32,
    basis: String,
}

/// Most roof members a build takes.
const MAX_ROOF_MEMBERS: usize = 50_000;

/// The roof's framing members the roof build made, in model order.
fn roof_members(d: &Drawing, upf: f64) -> Vec<RoofMember> {
    let num = |e: &cadaddy_doc::Entity, k: &str| super::super::bimlook::made_tag(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    d.model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some(super::super::exterior::ROOF_MEMBER))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let block = member_block(m)?;
            let kind = match super::super::bimlook::made_tag(e, key::KIND) {
                Some(k) if k.eq_ignore_ascii_case("joist") => "joist",
                _ => "truss",
            };
            Some(RoofMember {
                handle: e.handle,
                level: super::super::bspec::made_level(e).unwrap_or_default(),
                kind,
                mesh: m.clone(),
                lf: num(e, "lf").filter(|v| *v > 0.0).unwrap_or(block.a.dist(block.b) / upf),
                depth_in: num(e, "depth_in").unwrap_or(0.0),
                spacing_in: num(e, "spacing_in").unwrap_or(0.0),
                mark: super::super::bimlook::made_tag(e, "mark").unwrap_or_default().chars().take(24).collect(),
                truss_type: super::super::bimlook::made_tag(e, "truss_type").unwrap_or_default().chars().take(24).collect(),
                ply: num(e, "ply").filter(|v| (1.0..=8.0).contains(v)).map_or(1, |v| v.round() as u32),
                basis: super::super::bimlook::made_tag(e, super::super::exterior::DRAWN_ON).unwrap_or_default().chars().take(400).collect(),
                block,
            })
        })
        .take(MAX_ROOF_MEMBERS)
        .collect()
}

/// A member's body as a block: the box `wallgen::add_box` makes (its first four corners at the
/// bottom, `a - n`, `b - n`, `b + n`, `a + n`, the next four over them), else its extents along
/// their longer side.
pub(super) fn member_block(m: &Mesh) -> Option<Block> {
    if !m.vertices.iter().all(|v| v.is_finite()) {
        return None;
    }
    if let [v0, v1, v2, v3, v4, ..] = m.vertices.as_slice()
        && m.vertices.len() == 8
    {
        let p = |v: &Vec3| Vec2::new(v.x, v.y);
        let b = Block::new((p(v0) + p(v3)) * 0.5, (p(v1) + p(v2)) * 0.5, p(v0).dist(p(v3)), v0.z, v4.z);
        if b.ok() && b.a.dist(b.b) > 1e-9 {
            return Some(b);
        }
    }
    let big = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let (lo, hi) = m.vertices.iter().fold((big, -big), |(lo, hi), v| {
        (Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z)), Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z)))
    });
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let c = Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
    let b = if w >= h {
        Block::new(Vec2::new(lo.x, c.y), Vec2::new(hi.x, c.y), h, lo.z, hi.z)
    } else {
        Block::new(Vec2::new(c.x, lo.y), Vec2::new(c.x, hi.y), w, lo.z, hi.z)
    };
    (b.ok() && b.a.dist(b.b) > 1e-9).then_some(b)
}

/// A built roof's top faces (its upward faces, in plan): where its sheathing lies.
fn roof_top(m: &Mesh) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    for f in m.faces.iter().take(200_000) {
        let pts: Vec<Vec3> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize).copied()).collect();
        if pts.len() < 3 || !pts.iter().all(|p| p.is_finite()) {
            continue;
        }
        // Newell's normal: up-facing and more level than steep.
        let n = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .fold(Vec3::ZERO, |n, (a, b)| n + Vec3::new((a.y - b.y) * (a.z + b.z), (a.z - b.z) * (a.x + b.x), (a.x - b.x) * (a.y + b.y)));
        let len = n.len();
        if !(len > 1e-12 && n.z / len > 0.5) {
            continue;
        }
        out.push(pts.iter().map(|p| Vec2::new(p.x, p.y)).collect());
    }
    out
}

/// A roof the build framed, as the framing trade's pieces: each of its members one piece (a
/// truss or a rafter joist), hosted on the member with its body, as the roof plans' notes and
/// the framing rule laid it out (bearing, spacing, depth, the roof's slope); and the roof's
/// sheathing panels on the members, hosted on the roof (Q6405: one framing system per roof).
fn framed_roof(d: &Drawing, members: &[RoofMember], r: &Rules, upf: f64, batch: &mut Batch) {
    let src = r.fact("framing.roof_framing").map_or_else(|| r.source("framing.truss_spacing_in"), |f| f.source_of());
    for m in members {
        let item = if m.kind == "joist" { "roof joist" } else { "roof truss" };
        let mut p = Piece::new("framing", m.kind, item, &m.level, src.clone());
        p.host = Some(m.handle);
        p.length_ft = m.lf;
        p.size = format!("{}' span", num_text(m.lf.round()));
        if m.spacing_in > 0.0 {
            p = p.with("spacing_in", num_text(m.spacing_in), src.clone());
        }
        if m.depth_in > 0.0 {
            p = p.with("depth_in", num_text(m.depth_in), src.clone());
        }
        // A truss the layout draws: its label, type and plies, as the layout gives them.
        if !m.mark.is_empty() {
            let from = Source::from_doc(SourceKind::Submittal, &m.basis);
            p.ty = m.mark.clone();
            p = p.with("mark", m.mark.clone(), from.clone()).with("ply", m.ply.to_string(), from.clone());
            if !m.truss_type.is_empty() {
                p = p.with("truss_type", m.truss_type.clone(), from);
            }
        }
        p = p.computed("body", "the roof's member as the roof is framed: its bearing, spacing and depth, up to the deck as the roof slopes");
        p.blocks.push(m.block);
        p.custom = Some(m.mesh.clone());
        batch.push(p);
    }
    // The sheathing over each framed roof, on the members under each panel.
    let levels: BTreeSet<&str> = members.iter().map(|m| m.level.as_str()).collect();
    let th = r.num("framing.roof_sheathing_in", 0.625);
    let rt = th / 12.0 * upf;
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("roof")).take(1000) {
        let level = super::super::bspec::made_level(e).unwrap_or_default();
        if !levels.contains(level.as_str()) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let polys = roof_top(m);
        if polys.is_empty() {
            continue;
        }
        let under: Vec<&RoofMember> = members.iter().filter(|m| m.level == level).collect();
        // On the highest member under the panel (its tops follow the roof up), else the nearest.
        let on = |a: Vec2, b: Vec2| {
            let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
            let crosses = |k: &Block| {
                let (p, q) = (Vec2::new(k.a.x.min(k.b.x), k.a.y.min(k.b.y)), Vec2::new(k.a.x.max(k.b.x), k.a.y.max(k.b.y)));
                p.x <= hi.x && q.x >= lo.x && p.y <= hi.y && q.y >= lo.y
            };
            let c = (lo + hi) * 0.5;
            let z = under.iter().filter(|m| crosses(&m.block)).map(|m| m.block.z1).fold(f64::NEG_INFINITY, f64::max);
            let z = if z.is_finite() {
                z
            } else {
                under
                    .iter()
                    .min_by(|x, y| x.block.a.lerp(x.block.b, 0.5).dist(c).total_cmp(&y.block.a.lerp(y.block.b, 0.5).dist(c)))
                    .map_or(0.0, |m| m.block.z1)
            };
            (z, z + rt)
        };
        panels(
            &polys,
            "framing",
            "sheathing",
            &format!("{} roof sheathing panel", inches_text(th)),
            r,
            "framing.roof_sheathing_in",
            &level,
            e.handle,
            &on,
            upf,
            batch,
        );
    }
}

/// Roof trusses over a footprint at their spacing across its shorter span, and its sheathing.
fn trusses(level: &str, host: Handle, polys: &[Vec<Vec2>], z: f64, r: &Rules, upf: f64, batch: &mut Batch) {
    let Some((lo, hi)) = bounds_of(polys) else { return };
    let spacing = r.num("framing.truss_spacing_in", 24.0).clamp(12.0, 96.0);
    let src = r.fact("framing.roof_framing").map_or_else(|| r.source("framing.truss_spacing_in"), |f| f.source_of());
    let along_x = hi.x - lo.x >= hi.y - lo.y;
    let dir = if along_x { Vec2::new(0.0, 1.0) } else { Vec2::new(1.0, 0.0) };
    let w = 1.5 / 12.0 * upf;
    // A truss's body: its span at the bearing height, 2' deep (its profile is the submittal's).
    let depth = 2.0 * upf;
    for line in lines_across(polys, dir, spacing / 12.0 * upf, w) {
        for (a, b) in line {
            let span = a.dist(b) / upf;
            let mut p = Piece::new("framing", "truss", "roof truss", level, src.clone());
            p.host = Some(host);
            p.length_ft = span;
            p.size = format!("{}' span", num_text(span.round()));
            p = p
                .with("spacing_in", num_text(spacing), r.source("framing.truss_spacing_in"))
                .computed("body", "span at the bearing, 2' deep (the profile is the truss submittal's)");
            p.blocks.push(Block::new(a, b, w, z, z + depth));
            batch.push(p);
        }
    }
    let rt = r.num("framing.roof_sheathing_in", 0.625) / 12.0 * upf;
    panels(
        polys,
        "framing",
        "sheathing",
        &format!("{} roof sheathing panel", inches_text(r.num("framing.roof_sheathing_in", 0.625))),
        r,
        "framing.roof_sheathing_in",
        level,
        host,
        &|_, _| (z + depth, z + depth + rt),
        upf,
        batch,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6742: a floor 40' x 21' (1 unit an inch) whose layout frames a south and a north bay
    /// (joists along x every 24") and leaves a corridor between them. The corridor is framed
    /// the short way (along y) at the area member's spacing, flush with the layout's top, derived
    /// from its note; a stair box in it stays open; the narrow strip the layout leaves along the
    /// north wall is no gap. With no area member, the floor's joists frame it, inferred by the rule.
    #[test]
    fn the_area_a_layout_leaves_out_is_framed_the_short_way() {
        let upf = 12.0;
        let polys = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(480.0, 0.0), Vec2::new(480.0, 252.0), Vec2::new(0.0, 252.0)]];
        let mut members = Vec::new();
        // South bay: joists at y 12..84; north bay at y 168..216 (the strip their reach leaves
        // along the north edge, about 21", is narrower than a gap).
        for y in (12..=96).step_by(24).chain((168..=228).step_by(24)) {
            members.push((Vec2::new(1.0, y as f64), Vec2::new(479.0, y as f64), 2.5));
        }
        let fj = FloorJoists {
            member: "joist".into(),
            depth: 14.0,
            depth_src: Source::computed(),
            depth_from: "level",
            design_depth: None,
            spacing: 24.0,
            spacing_src: Source::computed(),
            series: String::new(),
            src: Source::computed(),
        };
        let area = vec![cadaddy_walk3d::AreaMember {
            size: "2X8".into(),
            width_in: 1.5,
            depth_in: 7.25,
            spacing_in: 16.0,
            plies: 1.0,
            source: "S-2: 2X8 @ 16\" O.C.".into(),
        }];
        // A stair 10' along the corridor's middle.
        let stair = vec![(Vec2::new(200.0, 100.0), Vec2::new(320.0, 170.0))];
        let mut batch = Batch::default();
        frame_the_gaps("2", Handle(1), &polys, &members, &stair, &area, &fj, 100.0, upf, &mut batch);
        let ps = &batch.pieces;
        assert!(!ps.is_empty(), "{:?}", batch.notes);
        for p in ps {
            let b = p.blocks.first().expect("a body");
            assert!((b.a.x - b.b.x).abs() < 1e-9, "along y: {:?}", (b.a, b.b));
            let (y0, y1) = (b.a.y.min(b.b.y), b.a.y.max(b.b.y));
            assert!(y0 > 96.0 && y1 < 168.0, "inside the corridor: {y0} {y1}");
            assert!(b.a.x < 200.0 || b.a.x > 320.0, "none over the stair: {}", b.a.x);
            assert!((b.z1 - 100.0).abs() < 1e-9 && (b.z0 - (100.0 - 7.25)).abs() < 1e-9, "flush, 7 1/4\" deep");
            assert_eq!(p.item, "7 1/4\" 2X8 joist");
            assert!(p.derived.as_deref().is_some_and(|d| d.starts_with("S-2: 2X8 @ 16")) && p.inferred.is_none());
        }
        // 480" at 16" o.c. is 30 lines, less the stair's 120" (7 or 8 lines).
        assert!((21..=24).contains(&ps.len()), "{} members: {:?}", ps.len(), batch.notes);
        assert!(batch.notes.iter().any(|n| n.contains("2X8 @ 16")), "{:?}", batch.notes);
        // No area member: the floor's 14" joists at 24", inferred.
        let mut batch = Batch::default();
        frame_the_gaps("2", Handle(1), &polys, &members, &[], &[], &fj, 100.0, upf, &mut batch);
        assert_eq!(batch.pieces.len(), 20, "480\" at 24\" o.c.: {:?}", batch.notes);
        assert!(batch.pieces.iter().all(|p| p.inferred.is_some() && p.derived.is_none() && p.size == "14\""));
        // A floor the layout covers everywhere has no gap.
        let mut full = members.clone();
        for y in (120..=144).step_by(24) {
            full.push((Vec2::new(1.0, y as f64), Vec2::new(479.0, y as f64), 2.5));
        }
        let mut batch = Batch::default();
        frame_the_gaps("2", Handle(1), &polys, &full, &[], &area, &fj, 100.0, upf, &mut batch);
        assert!(batch.pieces.is_empty(), "{:?}", batch.notes);
    }

    /// A stair or hoistway opens the floor it rises into or runs through (Q6974), never the
    /// floor it starts on or one it stays under.
    #[test]
    fn a_floor_is_opened_by_what_rises_into_it_not_by_what_starts_on_it() {
        let upf = 12.0;
        let floor = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(480.0, 0.0), Vec2::new(480.0, 360.0), Vec2::new(0.0, 360.0)]];
        // The floor's top at 120", its framing's underside 14" under it.
        let (top, z0) = (120.0, 106.0);
        let reach = (top - 12.0f64).min(z0);
        let o = |x: f64, z0: f64, z1: f64| Opening { lo: Vec2::new(x, 40.0), hi: Vec2::new(x + 92.0, 172.0), z0, z1 };
        let openings = [
            // Rises from the floor under it to 7" under this one.
            o(20.0, 0.0, 113.0),
            // Starts on this floor and rises to the next.
            o(140.0, 120.0, 233.0),
            // A hoistway from the pit to the roof.
            o(260.0, -48.0, 400.0),
            // A short stair down into a sunken area of the storey under it.
            o(380.0, 30.0, 60.0),
        ];
        let here = through(&openings, &floor, z0, reach, upf);
        let xs: Vec<f64> = here.iter().map(|(lo, _)| lo.x).collect();
        assert_eq!(xs, vec![20.0, 260.0], "{here:?}");
        // A stair whose top tread is 7" under the floor still opens a floor framed only 6" deep.
        let shallow = through(&openings, &floor, 113.5, (top - 12.0f64).min(113.5), upf);
        assert!(shallow.iter().any(|(lo, _)| lo.x == 20.0), "{shallow:?}");
        // Off the floor's plan: none.
        assert!(
            through(&[Opening { lo: Vec2::new(600.0, 0.0), hi: Vec2::new(700.0, 100.0), z0: 0.0, z1: 113.0 }], &floor, z0, reach, upf).is_empty()
        );
    }

    /// The stairs and hoistways the plans draw (Q6974): a hoistway opens every level that draws
    /// it; a stair only a level whose storey under draws one over it; each moved into the model.
    #[test]
    fn a_drawn_stair_opens_a_floor_only_over_the_one_below_and_a_hoistway_every_floor() {
        use cadaddy_walk3d::{Circulation, CirculationKind};
        let c = |kind: CirculationKind, level: &str, ox: f64, r: [[f64; 2]; 2]| Circulation {
            kind,
            level: level.into(),
            name: "X".into(),
            at: [0.0, 0.0],
            rects: vec![[[r[0][0] + ox, r[0][1]], [r[1][0] + ox, r[1][1]]]],
        };
        let circ = vec![
            // A stair drawn on all three plans (each drawn 1000" east of the one under it).
            c(CirculationKind::Stair, "1", 0.0, [[100.0, 100.0], [208.0, 181.0]]),
            c(CirculationKind::Stair, "2", 1000.0, [[100.0, 100.0], [208.0, 181.0]]),
            c(CirculationKind::Stair, "3", 2000.0, [[100.0, 100.0], [208.0, 181.0]]),
            // A stair only the top plan draws (to the roof): nothing rises to it.
            c(CirculationKind::Stair, "3", 2000.0, [[400.0, 100.0], [500.0, 180.0]]),
            // A hoistway the first plan's trace missed: open on every plan that draws it.
            c(CirculationKind::Hoistway, "2", 1000.0, [[300.0, 100.0], [387.0, 181.0]]),
            c(CirculationKind::Hoistway, "3", 2000.0, [[300.0, 100.0], [387.0, 181.0]]),
            c(CirculationKind::Corridor, "2", 1000.0, [[0.0, 200.0], [600.0, 260.0]]),
        ];
        let order = vec![
            ("1".to_string(), Some(Vec2::ZERO)),
            ("2".to_string(), Some(Vec2::new(-1000.0, 0.0))),
            ("3".to_string(), Some(Vec2::new(-2000.0, 0.0))),
        ];
        let open = plan_openings(&circ, &order);
        let at = |l: &str| {
            let mut v: Vec<(f64, f64, f64, f64)> = open.get(l).map(|v| v.iter().map(|(a, b)| (a.x, a.y, b.x, b.y)).collect()).unwrap_or_default();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        assert_eq!(at("1"), vec![], "the lowest level: nothing under it");
        assert_eq!(at("2"), vec![(100.0, 100.0, 208.0, 181.0), (300.0, 100.0, 387.0, 181.0)]);
        assert_eq!(at("3"), vec![(100.0, 100.0, 208.0, 181.0), (300.0, 100.0, 387.0, 181.0)]);
        // A level with no built floor (no move) has none.
        let order = vec![("1".to_string(), Some(Vec2::ZERO)), ("2".to_string(), None), ("3".to_string(), Some(Vec2::new(-2000.0, 0.0)))];
        let open = plan_openings(&circ, &order);
        assert!(open.get("2").is_none_or(Vec::is_empty) && open.get("3").is_some_and(|v| v.len() == 1), "{open:?}");
    }

    /// A floor less its openings keeps every part of it outside them (Q6974).
    #[test]
    fn a_floor_less_its_openings_keeps_the_rest_of_it() {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        // An L: 480" x 240" with a 240" x 240" leg, two openings, one across its inside corner.
        let l = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(480.0, 0.0),
            Vec2::new(480.0, 240.0),
            Vec2::new(240.0, 240.0),
            Vec2::new(240.0, 480.0),
            Vec2::new(0.0, 480.0),
        ];
        let holes = [(Vec2::new(40.0, 40.0), Vec2::new(132.0, 172.0)), (Vec2::new(200.0, 200.0), Vec2::new(300.0, 300.0))];
        let left = less_openings(std::slice::from_ref(&l), &holes);
        let a = area_of(&left);
        // The L's area less the first hole and the part of the second inside the L.
        let want = area_of(std::slice::from_ref(&l)) - 92.0 * 132.0 - (100.0 * 100.0 - 60.0 * 60.0);
        assert!((a - want).abs() < 1e-6, "{a} vs {want}");
        // Nothing left over a hole.
        for (lo, hi) in &holes {
            let inside: f64 = left.iter().map(|p| cadaddy_geom::shoelace(&clip_box(p, *lo, *hi)).abs()).sum();
            assert!(inside < 1e-6, "{inside} left over {lo:?}");
        }
        // A polygon no opening reaches is kept as it is.
        let far = rect(1000.0, 0.0, 1100.0, 100.0);
        assert_eq!(less_openings(std::slice::from_ref(&far), &holes), vec![far]);
    }

    #[test]
    fn strips_cover_the_whole_width_lapped_the_last_cut() {
        // 19' across, 12' strips lapped 6": two, the second cut to 7.5'.
        assert_eq!(strip_bands(0.0, 19.0, 12.0, 0.5), vec![(0.0, 12.0), (11.5, 19.0)]);
        // Narrower than a strip: one, cut to it.
        assert_eq!(strip_bands(0.0, 8.0, 12.0, 0.5), vec![(0.0, 8.0)]);
        // Exactly two strips' cover.
        assert_eq!(strip_bands(0.0, 23.5, 12.0, 0.5), vec![(0.0, 12.0), (11.5, 23.5)]);
        // Hostile: nothing, never a hang.
        for (a0, a1, w, lap) in [(0.0, f64::INFINITY, 12.0, 0.5), (0.0, 10.0, 12.0, 12.0), (5.0, 1.0, 12.0, 0.5), (0.0, 1e12, 1.0, 0.0)] {
            assert!(strip_bands(a0, a1, w, lap).is_empty(), "{a0} {a1} {w} {lap}");
        }
    }

    /// A wall from `a` to `b` (12 units a foot) of type `ty` on level 1.
    fn wall(a: Vec2, b: Vec2, ty: &str) -> super::super::walls::Wall {
        let len = a.dist(b);
        let u = (b - a) * (1.0 / len);
        super::super::walls::Wall {
            handle: Handle::default(),
            level: "1".into(),
            wall_type: ty.into(),
            o: a,
            u,
            n: u.perp(),
            s0: 0.0,
            s1: len,
            t: 5.5,
            zf: 0.0,
            zt: 120.0,
            holes: Vec::new(),
        }
    }

    #[test]
    fn joists_bear_on_long_wall_lines_and_bearing_types_never_on_non_bearing_or_short_walls() {
        let plate = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(960.0, 0.0), Vec2::new(960.0, 744.0), Vec2::new(0.0, 744.0)]];
        let dir = Vec2::new(0.0, 1.0);
        let mut sp = BuildingSpec::default();
        let asm = |tag: &str, description: &str, material: &str| cadaddy_walk3d::Assembly {
            tag: tag.into(),
            description: description.into(),
            layers: vec![cadaddy_walk3d::AssemblyLayer { material: material.into(), category: "framing".into(), ..Default::default() }],
            ..Default::default()
        };
        for (name, a) in [
            ("NB", asm("NB", "NON-BEARING PARTITION", "2x4 wood studs")),
            ("LB", asm("LB", "LOAD BEARING WALL", "2x6 wood studs")),
            ("MS", asm("MS", "PARTITION", "3 5/8\" 20 ga metal studs")),
        ] {
            sp.wall_types.push(cadaddy_walk3d::WallType {
                name: name.into(),
                height_ft: None,
                thickness_in: 5.5,
                from: cadaddy_walk3d::WallFrom::Pairs,
                assembly: Some(a),
            });
        }
        let walls = [
            // A corridor wall the whole length in two pieces (a door's gap between).
            wall(Vec2::new(7.0, 336.0), Vec2::new(450.0, 336.0), ""),
            wall(Vec2::new(486.0, 336.0), Vec2::new(953.0, 336.0), ""),
            // A short closet wall across the joists, and one along them: no bearing line.
            wall(Vec2::new(120.0, 120.0), Vec2::new(216.0, 120.0), ""),
            wall(Vec2::new(240.0, 7.0), Vec2::new(240.0, 330.0), ""),
            // A short wall its type calls bearing bears; a long one typed non-bearing doesn't; a long
            // line of a type the legend reads as steel studs does (the legend's material doesn't
            // decide what bears).
            wall(Vec2::new(600.0, 600.0), Vec2::new(700.0, 600.0), "LB"),
            wall(Vec2::new(7.0, 500.0), Vec2::new(953.0, 500.0), "NB"),
            wall(Vec2::new(7.0, 560.0), Vec2::new(953.0, 560.0), "MS"),
        ];
        let refs: Vec<&super::super::walls::Wall> = walls.iter().collect();
        let (mut got, look) = bearing_lines(&refs, &sp, dir, &plate, 12.0);
        assert_eq!((look.walls, look.across, look.not_bearing), (7, 6, 1), "{look:?}");
        got.sort_by(|a, b| a.at.total_cmp(&b.at));
        let at: Vec<f64> = got.iter().map(|b| b.at).collect();
        assert_eq!(at, vec![336.0, 560.0, 600.0], "{got:?}");
        // Across the joists the line runs the whole plate (`across` is -x here).
        assert!(got.first().is_some_and(|b| b.lo <= -957.5 && b.hi >= -2.5 && b.what.contains("wall line")), "{got:?}");
        // A joist line crossing the two long lines: three spans; one under the bearing wall too: four.
        let spans = joist_spans(Vec2::new(26.5, 0.0), Vec2::new(26.5, 744.0), dir, -26.5, &got, 24.0, 48.0);
        assert_eq!(spans.len(), 3, "{spans:?}");
        assert!((spans.first().map_or(0.0, |s| s.0.dist(s.1)) - 336.0).abs() < 1e-9);
        assert!(spans.iter().all(|s| s.2.as_deref().is_some_and(|w| w.contains("wall line"))));
        let x = 650.0;
        assert_eq!(joist_spans(Vec2::new(x, 0.0), Vec2::new(x, 744.0), dir, -x, &got, 24.0, 48.0).len(), 4);
        // A bearing nearer an end than the end bearing's reach is no cut (the joist cantilevers).
        let near = [Bearing { at: 10.0, lo: -1e9, hi: 1e9, what: "x".into() }];
        assert_eq!(joist_spans(Vec2::new(0.0, 0.0), Vec2::new(0.0, 744.0), dir, 0.0, &near, 24.0, 48.0).len(), 1);
        // Hostile input never panics.
        let nan = [Bearing { at: f64::NAN, lo: f64::NAN, hi: f64::NAN, what: String::new() }];
        let _ = joist_spans(Vec2::new(0.0, 0.0), Vec2::new(0.0, f64::INFINITY), dir, 0.0, &nan, 24.0, 48.0);
        let _ = bearing_lines(&refs, &sp, dir, &[], 12.0);
    }

    #[test]
    fn laps_and_clips() {
        // A 50' bar of 20' stock lapped 2': 20 + 20 + 14 = 54' bought, 3 pieces.
        let p = lapped_pieces(50.0, 20.0, 2.0);
        assert_eq!(p.len(), 3);
        assert!((p.iter().sum::<f64>() - 54.0).abs() < 1e-9, "{p:?}");
        assert_eq!(lapped_pieces(15.0, 20.0, 2.0), vec![15.0]);
        assert!(lapped_pieces(f64::NAN, 20.0, 2.0).is_empty());
        let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
        let c = clip_box(&sq, Vec2::new(5.0, 5.0), Vec2::new(20.0, 20.0));
        assert!((cadaddy_geom::shoelace(&c).abs() - 25.0).abs() < 1e-9);
        let lines = lines_across(std::slice::from_ref(&sq), Vec2::new(1.0, 0.0), 2.0, 1.0);
        assert_eq!(lines.len(), 5);
        // A plate cut in three strips: its outline is four runs.
        let strip = |y0: f64, y1: f64| vec![Vec2::new(0.0, y0), Vec2::new(10.0, y0), Vec2::new(10.0, y1), Vec2::new(0.0, y1)];
        let runs = outline_runs(&[strip(0.0, 1.0), strip(1.0, 9.0), strip(9.0, 10.0)], 1e-6);
        assert_eq!(runs.len(), 4, "{runs:?}");
        assert!((runs.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() - 40.0).abs() < 1e-9);
        let r = Rules::default();
        assert!((strand_lb_ft(&r, 0.5) - 0.52).abs() < 1e-9);
        assert_eq!(mesh_lb_sf(&r, "6x6-W2.9xW2.9"), Some(0.42));
        assert_eq!(mesh_lb_sf(&r, "6X6 W2.9XW2.9"), Some(0.42));
        assert_eq!(mesh_lb_sf(&r, "nothing"), None);
    }
}
