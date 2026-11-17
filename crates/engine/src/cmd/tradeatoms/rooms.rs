//! The rooms' pieces: flooring by each room's finish (pieces by the product's size the
//! documents give), base by length round the room less its doors, each ceiling's boards (with
//! their tape, compound, screws and paint) or its tiles, mains, tees and wall angle, and the
//! toilet accessories the submittals list, in the rooms they name.

use super::*;

mod membrane;

/// Most rooms and ceilings laid out.
const MAX_ROOMS: usize = 100_000;

/// A polygon's perimeter.
fn perimeter(poly: &[Vec2]) -> f64 {
    let n = poly.len();
    (0..n).filter_map(|i| Some(poly.get(i)?.dist(*poly.get((i + 1) % n)?))).sum()
}

/// A thin plate over a polygon at `z` (`t` thick, up).
fn plate(poly: &[Vec2], z: f64, t: f64) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    let n = poly.len();
    if n < 3 || t.is_nan() || t <= 0.0 {
        return m;
    }
    for p in poly {
        m.vertices.push(Vec3::new(p.x, p.y, z));
    }
    for p in poly {
        m.vertices.push(Vec3::new(p.x, p.y, z + t));
    }
    let n32 = u32::try_from(n).unwrap_or(0);
    m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).rev().collect(), hidden: 0 });
    m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).map(|i| n32 + i).collect(), hidden: 0 });
    for i in 0..n32 {
        let j = (i + 1) % n32;
        m.faces.push(cadaddy_doc::MeshFace { v: vec![i, j, n32 + j, n32 + i], hidden: 0 });
    }
    m
}

/// A marker box at a point (an accessory, a bag of screws): `s` across, from `z` up `h`.
fn marker(c: Vec2, s: f64, z: f64, h: f64) -> Block {
    Block::new(c - Vec2::new(s / 2.0, 0.0), c + Vec2::new(s / 2.0, 0.0), s, z, z + h)
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f64;
    let s = poly.iter().fold(Vec2::ZERO, |a, p| a + *p);
    s * (1.0 / n)
}

pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let upf = ctx.upf;
    let k = upf / 12.0;
    // Doors by level: their plan centre and width (their leaves' extents).
    let doors: Vec<(String, Vec2, f64)> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("door"))
        .filter_map(|e| {
            let (lo, hi) = super::super::fieldview::mesh_box(e)?;
            let w = (hi[0] - lo[0]).max(hi[1] - lo[1]);
            Some((super::super::bspec::made_level(e).unwrap_or_default(), Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0), w))
        })
        .take(MAX_ELEMENTS)
        .collect();
    if want("finishes") {
        let piece_sf = r.facts_of("finishes.flooring_piece_sf").filter_map(|f| f.number.map(|n| (f.clone(), n))).collect::<Vec<_>>();
        for rm in ctx.rooms.iter().take(MAX_ROOMS) {
            let label = Ctx::room_label(rm);
            let area_sf = cadaddy_geom::shoelace(&rm.outline).abs() / (upf * upf);
            if area_sf < 1.0 {
                continue;
            }
            // Flooring by the room's finish; its pieces by the product the documents size.
            let finish = rm.finish.trim().to_string();
            let code = finish.to_ascii_uppercase();
            let named = piece_sf
                .iter()
                .find(|(f, _)| !code.is_empty() && (f.value.to_ascii_uppercase().contains(&code) || f.quote.to_ascii_uppercase().contains(&code)));
            let product = named.or_else(|| (piece_sf.len() == 1).then(|| piece_sf.first()).flatten());
            let (item, src) = match (&finish, product) {
                (f, Some(_)) if !f.is_empty() => (format!("flooring {f}"), Source::from_doc(SourceKind::Print, "the room's finish code on the plan")),
                (f, None) if !f.is_empty() => (format!("flooring {f}"), Source::from_doc(SourceKind::Print, "the room's finish code on the plan")),
                (_, Some((fact, _))) => {
                    (format!("flooring: {} (the only flooring the documents size; no finish on the plan)", fact.value), fact.source_of())
                }
                _ => {
                    ("flooring (no finish given)".into(), Source::from_doc(SourceKind::Default, "no finish code in the room or finish schedule read"))
                }
            };
            let mut p = Piece::new("finishes", "flooring", item, &rm.level, src);
            p.host = Some(rm.handle);
            p.room = label.clone();
            p.ty = finish.clone();
            p.area_sf = area_sf;
            if let Some((fact, sf)) = product.filter(|(_, sf)| *sf > 0.01) {
                p.qty = (area_sf / sf).ceil();
                p = p.with("piece_sf", num_text(*sf), fact.source_of()).with("product", fact.value.clone(), fact.source_of());
                if named.is_none() {
                    p = p.computed("product_match", "the only flooring the documents size (its finish code not in them)");
                }
            }
            p.custom = Some(plate(&rm.outline, rm.z, 0.25 * k));
            batch.push(p);
            // Base round the room, less its doors.
            let per = perimeter(&rm.outline);
            let mut cut = 0.0;
            for (lv, c, w) in &doors {
                if !lv.eq_ignore_ascii_case(&rm.level) {
                    continue;
                }
                let near = rm.outline.iter().enumerate().any(|(i, a)| {
                    let b = rm.outline.get((i + 1) % rm.outline.len()).copied().unwrap_or(*a);
                    seg_dist(*c, *a, b) < 1.0 * upf
                });
                if near {
                    cut += w;
                }
            }
            let len = ((per - cut) / upf).max(0.0);
            if len > 0.5 {
                let base_item = sp
                    .rooms
                    .iter()
                    .find(|x| x.name.eq_ignore_ascii_case(&rm.name) && x.number.as_deref().unwrap_or("") == rm.number)
                    .and_then(|x| x.base.clone());
                let (item, src) = match base_item {
                    Some(b) => (b, Source::from_doc(SourceKind::Schedule, "the room finish schedule's base")),
                    None => (
                        format!("{} {}", inches_text(r.num("finishes.base_height_in", 4.0)), r.text("finishes.base_item")),
                        r.source("finishes.base_height_in"),
                    ),
                };
                let mut b = Piece::new("finishes", "base", item, &rm.level, src);
                b.host = Some(rm.handle);
                b.room = label.clone();
                b.length_ft = len;
                b = b.computed("doors_less_ft", num_text(cut / upf));
                let c = centroid(&rm.outline);
                b.blocks.push(marker(c, 2.0 * k, rm.z, 4.0 * k));
                batch.push(b);
            }
        }
    }
    if want("drywall") || want("finishes") || want("framing") {
        ceilings(d, sp, r, ctx, batch, want, upf, k);
    }
    if want("specialties") {
        accessories(sp, r, ctx, batch, upf, k);
    }
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * t)
}

/// Each built ceiling as its boards (gypsum) or tiles and grid.
#[allow(clippy::too_many_arguments)]
fn ceilings(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool, upf: f64, k: f64) {
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("ceiling")).take(MAX_ROOMS) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let level = super::super::bspec::made_level(e).unwrap_or_default();
        let polys: Vec<(Vec<Vec2>, f64)> = geo::flat_faces(m);
        let Some(z) = polys.iter().map(|p| p.1).reduce(f64::min) else { continue };
        let polys: Vec<Vec<Vec2>> = polys.into_iter().filter(|p| (p.1 - z).abs() < 1e-6).map(|p| p.0).collect();
        let area = polys.iter().map(|p| cadaddy_geom::shoelace(p).abs()).sum::<f64>() / (upf * upf);
        if area < 1.0 {
            continue;
        }
        let room = super::super::bimlook::made_tag(e, "room").map(str::to_string).filter(|x| !x.is_empty()).or_else(|| {
            let c = polys.first().map(|p| centroid(p))?;
            ctx.room_at(&level, c).map(Ctx::room_label)
        });
        let room = room.unwrap_or_default();
        let room_spec = super::super::ceilings::spec_room_of(sp, &level, &room);
        // Its type: the built ceiling's (the reflected ceiling plan's, or the one given its room),
        // else the one given its room since it was built.
        let tagged = super::super::bimlook::made_tag(e, "type").unwrap_or_default().to_string();
        let (ty_name, given_by) = if tagged.is_empty() {
            match room_spec.and_then(|r| Some((r.ceiling_type.clone()?, r.ceiling_type_source.clone()))) {
                Some((t, by)) => (t, Some(by.unwrap_or_else(|| "the room's ceiling type".into()))),
                None => (String::new(), None),
            }
        } else {
            (tagged, super::super::bimlook::made_tag(e, "type_source").map(str::to_string))
        };
        let ct = sp.ceiling_types.iter().find(|t| !ty_name.is_empty() && t.name.trim().eq_ignore_ascii_case(ty_name.trim()));
        let grid = matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Grid));
        if matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Open)) {
            continue;
        }
        let per: f64 = polys.iter().map(|p| perimeter(p)).sum::<f64>() / upf;
        let c0 = polys.first().map(|p| centroid(p)).unwrap_or(Vec2::ZERO);
        if grid {
            if !want("finishes") {
                continue;
            }
            let tile = ct.and_then(|t| t.grid_in).unwrap_or_else(|| {
                let v = r.nums("finishes.act_tile_in");
                [v.first().copied().unwrap_or(24.0), v.get(1).copied().unwrap_or(24.0)]
            });
            let t_src = if ct.and_then(|t| t.grid_in).is_some() {
                Source::from_doc(SourceKind::Legend, &format!("ceiling type {ty_name}"))
            } else {
                r.source("finishes.act_tile_in")
            };
            let tile_sf = (tile[0] * tile[1] / 144.0).max(0.1);
            let mut p =
                Piece::new("finishes", "tile", format!("acoustical ceiling tile {}x{}", num_text(tile[0]), num_text(tile[1])), &level, t_src.clone());
            p.host = Some(e.handle);
            p.room = room.clone();
            p.area_sf = area;
            p.qty = (area / tile_sf).ceil();
            p.ty = ty_name.clone();
            p.custom = Some(plate(polys.first().map(Vec::as_slice).unwrap_or(&[]), z - 0.75 * k, 0.75 * k));
            let ti = batch.push(p);
            let mains = area / r.num("finishes.grid_main_spacing_ft", 4.0).max(1.0);
            let short = tile[0].min(tile[1]) / 12.0;
            let tees = area / short.max(0.5);
            for (kind, item, len) in [
                ("grid_main", "ceiling grid main runner", mains),
                ("grid_tee", "ceiling grid cross tee", tees),
                ("wall_angle", "ceiling wall angle", per),
            ] {
                let mut g = Piece::new("finishes", kind, item, &level, r.source("finishes.grid_main_spacing_ft"));
                g.host = Some(e.handle);
                g.room = room.clone();
                g.length_ft = len;
                g.blocks.push(marker(c0, 1.0 * k, z - 2.0 * k, 1.0 * k));
                let gi = batch.push(g);
                batch.link(gi, ti);
            }
            continue;
        }
        // Gypsum: its board layers: the ceiling type's; with no type, the membrane of the rated
        // assembly over the level (an assumption, with its basis); else the rules' default.
        let typed = ct.filter(|t| t.layers.iter().any(is_board)).map(|t| {
            let src = match &given_by {
                Some(by) => Source::from_doc(SourceKind::User, &format!("ceiling type {} given for the room ({by})", t.name)),
                None => Source::from_doc(SourceKind::Legend, &format!("ceiling type {}", t.name)),
            };
            (t, src)
        });
        let membrane = if ct.is_none() { rated_membrane(sp, r, &level, room_spec) } else { None };
        let rated = typed.as_ref().is_some_and(|(t, _)| rating_of(t).is_some()) || membrane.is_some();
        let bu = match typed.or_else(|| membrane.map(|(t, why)| (t, Source::from_doc(SourceKind::Rule, &why)))) {
            Some((t, src)) => membrane::BuildUp::of_type(t, &src, r),
            None => {
                let (board, th, n) = default_ceiling(r);
                membrane::BuildUp::of_boards(
                    (0..n).map(|_| membrane::Board { material: board.clone(), th_in: th, src: r.source("drywall.ceiling_board") }).collect(),
                )
            }
        };
        // Where it hangs (Q6776): fastened to the framing over it, stacked from that framing's
        // underside down (its channel, then layer 1, layer 2…); suspended or with no framing
        // near: its last layer's underside at the room's ceiling height.
        let floor = sp.level(&level).map(|l| l.elevation_ft * upf).filter(|v| v.is_finite()).unwrap_or(0.0);
        let over = ctx.over(d, sp);
        let hang = membrane::hang(&polys, z, floor, &bu, rated, over, r, k);
        let face = hang.face();
        let change_in = (face - z) / k;
        let design_src = room_spec
            .and_then(|x| x.ceiling_source.as_deref())
            .map(super::super::mepatoms::rule_source)
            .unwrap_or_else(|| Source::from_doc(SourceKind::Print, "the built ceiling's height (the room's ceiling height)"));
        let mut extra: Vec<(&'static str, String, Source)> = vec![("hung_from", hang.why.clone(), hang.src.clone())];
        if change_in.abs() > 1.0 / 32.0 {
            extra.push(("ceiling_height_design", membrane::ft_in((z - floor) / k), design_src));
            extra.push(("ceiling_height_built", membrane::ft_in((face - floor) / k), Source::computed()));
            extra.push(("ceiling_height_change_in", num_text(change_in), Source::computed()));
        }
        tally_hang(batch, &hang, change_in, &level, &room, z, face, floor, k);
        if want("framing") {
            membrane::channel(&polys, &bu, &hang, r, &level, &room, e.handle, upf, batch);
        }
        if want("drywall") {
            let lengths = r.nums("drywall.sheet_lengths_ft");
            let sl = lengths.iter().copied().fold(8.0f64, f64::max);
            let sw = r.num("drywall.sheet_width_ft", 4.0);
            let mut sheets_n = 0usize;
            let mut above_in = 0.0;
            let top = |a: Vec2, c: Vec2| hang.top_at(over, &polys, a, c);
            for (li, b) in bu.boards.iter().enumerate() {
                let ty = super::walls::board_type(r, &b.material);
                // One layout over the whole ceiling: its faces (a triangulated panel) are one
                // surface, never each its own. Each sheet under the layers installed before it.
                let at = Under { top: &top, above_in, k };
                sheets_n +=
                    ceiling_sheets(&polys, &b.material, &ty, b.th_in, &b.src, &level, &room, e.handle, &at, &extra, sw, sl, upf, li + 1, r, batch);
                above_in += b.th_in;
            }
            // Its face's tape, compound and screws (the joints its layout makes: 4' and the
            // sheet length apart).
            let joints = area / sw + area / sl;
            let mut tp = Piece::new("drywall", "tape", r.text("drywall.tape_item"), &level, r.source("drywall.tape_item"));
            tp.host = Some(e.handle);
            tp.room = room.clone();
            tp.length_ft = joints + per;
            tp = tp.computed("at", "the ceiling sheets' joints and its edges");
            tp.blocks.push(marker(c0, 1.0 * k, face - 3.0 * k, 1.0 * k));
            batch.push(tp);
            let mut mud = Piece::new("drywall", "compound", r.text("drywall.compound_item"), &level, r.source("drywall.compound_lb_per_sf"));
            mud.host = Some(e.handle);
            mud.room = room.clone();
            mud.weight_lb = area * r.num("drywall.compound_lb_per_sf", 0.14);
            mud.extra.push(("finished_sf", num_text(area), Source::computed()));
            mud.blocks.push(marker(c0 + Vec2::new(3.0 * k, 0.0), 1.0 * k, face - 3.0 * k, 1.0 * k));
            batch.push(mud);
            let mut sc = Piece::new("drywall", "screws", r.text("drywall.screw_item"), &level, r.source("drywall.screws_per_sf"));
            sc.host = Some(e.handle);
            sc.room = room.clone();
            sc.qty = (area * bu.boards.len() as f64 * r.num("drywall.screws_per_sf", 1.0)).round().max(1.0);
            sc.blocks.push(marker(c0 - Vec2::new(3.0 * k, 0.0), 1.0 * k, face - 3.0 * k, 1.0 * k));
            batch.push(sc);
            let _ = sheets_n;
        }
        if want("finishes") && !room.is_empty() {
            let coats = r.num("finishes.paint_coats", 2.0).clamp(0.0, 6.0).round() as usize;
            for coat in 1..=coats {
                let mut p = Piece::new("finishes", "paint", r.text("finishes.paint_item"), &level, r.source("finishes.paint_coats"));
                p.host = Some(e.handle);
                p.room = room.clone();
                p.ty = if coat == 1 && coats > 1 { "primer".into() } else { "finish coat".into() };
                p.area_sf = area;
                p = p.computed("coat", coat.to_string()).computed("face", "ceiling");
                p.custom = Some(plate(polys.first().map(Vec::as_slice).unwrap_or(&[]), face - 0.02 * k * (coat as f64 + 1.0), 0.02 * k));
                batch.push(p);
            }
        }
    }
}

/// Where a ceiling layer's sheets go: layer 1's top over a sheet's plan box (sheet units), the
/// boards installed before this layer (inches), sheet units per inch.
struct Under<'a> {
    top: &'a dyn Fn(Vec2, Vec2) -> f64,
    above_in: f64,
    k: f64,
}

/// Most ceilings listed in the check whose ceiling height and stacked finish disagree.
const MAX_LISTED: usize = 40;

/// Count how a ceiling hangs for the build's check (`ceilingMembranes`): stacked under the
/// framing or hung at its height, and where the room's ceiling height and the finish as stacked
/// disagree (each listed with both).
#[allow(clippy::too_many_arguments)]
fn tally_hang(batch: &mut Batch, hang: &membrane::Hang, change_in: f64, level: &str, room: &str, z: f64, face: f64, floor: f64, k: f64) {
    let c = batch.checks.entry("ceilingMembranes".to_string()).or_insert_with(|| {
        json!({"rule": "drywall.ceiling_under_framing", "stackedUnderFraming": 0, "hungAtCeilingHeight": 0, "heightChanged": 0, "maxChangeIn": 0.0, "changed": []})
    });
    let bump = |c: &mut Value, key: &str| {
        let n = c.get(key).and_then(Value::as_u64).unwrap_or(0);
        c[key] = json!(n + 1);
    };
    bump(c, if hang.under.is_some() { "stackedUnderFraming" } else { "hungAtCeilingHeight" });
    if change_in.abs() > 1.0 / 32.0 {
        bump(c, "heightChanged");
        let most = c.get("maxChangeIn").and_then(Value::as_f64).unwrap_or(0.0);
        if change_in.abs() > most.abs() {
            c["maxChangeIn"] = json!((change_in * 1000.0).round() / 1000.0);
        }
        if let Some(list) = c.get_mut("changed").and_then(Value::as_array_mut)
            && list.len() < MAX_LISTED
        {
            list.push(json!({
                "level": level,
                "room": room,
                "design": membrane::ft_in((z - floor) / k),
                "built": membrane::ft_in((face - floor) / k),
                "changeIn": (change_in * 1000.0).round() / 1000.0,
                "why": hang.why,
            }));
        }
    }
}

/// The ceiling fastened under the framing over a room (Q6776): its channel and boards, inches,
/// and what it is: the room's ceiling type, else the membrane of the rated assembly over its
/// level. None where that ceiling is suspended, tile or open, or no type is known. The trade
/// rules' data (a project's own trade rules come in at the build).
pub(super) fn under_framing_in(sp: &BuildingSpec, room: &cadaddy_walk3d::SpecRoom, level: &str) -> Option<(f64, String)> {
    let r = Rules::default();
    let named = room.ceiling_type.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let (t, why) = match named {
        Some(n) => (sp.ceiling_types.iter().take(500).find(|t| t.name.trim().eq_ignore_ascii_case(n))?, "the room's ceiling type"),
        None => (rated_membrane(sp, &r, level, Some(room))?.0, "the membrane of the rated assembly over it"),
    };
    if t.kind != cadaddy_walk3d::CeilingKind::Gypsum || !t.layers.iter().any(is_board) {
        return None;
    }
    let bu = membrane::BuildUp::of_type(t, &Source::computed(), &r);
    if bu.suspended.is_some() {
        return None;
    }
    let total = bu.spacer_in() + bu.boards_in();
    let channel = bu.spacer.as_ref().map(|s| format!("{} {} and ", inches_text(s.depth_in), s.material)).unwrap_or_default();
    let n = bu.boards.len();
    Some((total, format!("{why}, {}: {channel}{n} board layer{}", t.name, if n == 1 { "" } else { "s" })))
}

/// A board layer of a ceiling build-up.
fn is_board(l: &cadaddy_walk3d::AssemblyLayer) -> bool {
    l.category == "board" || l.material.to_ascii_uppercase().contains("GYP")
}

/// The rules' ceiling with no type: its board, thickness (inches) and number of layers.
fn default_ceiling(r: &Rules) -> (String, f64, usize) {
    let board = Some(r.text("drywall.ceiling_board")).filter(|b| !b.trim().is_empty()).unwrap_or_else(|| "gypsum board ceiling".into());
    let th = r.num("drywall.ceiling_board_in", 0.625).clamp(0.25, 2.0);
    let n = r.num("drywall.ceiling_layers", 1.0).round().clamp(1.0, 6.0) as usize;
    (board, th, n)
}

/// A rated ceiling type's fire rating, when it has one (`1 HR`; not `NR`, `0 HR`).
fn rating_of(t: &cadaddy_walk3d::CeilingType) -> Option<&str> {
    t.fire_rating.as_deref().map(str::trim).filter(|f| f.chars().any(|c| ('1'..='9').contains(&c)))
}

/// What an untyped ceiling of `level` is when the documents rate the assembly over the level:
/// over the top storey the roof/ceiling assembly, over any other the floor/ceiling assembly; its
/// membrane is a rated gypsum ceiling type of the ceiling legend: the one the room's ceiling
/// height comes from, else the one named for that assembly (rule words), else one named for
/// neither. The type and why (an assumption, the alternative said).
pub(super) fn rated_membrane<'a>(
    sp: &'a BuildingSpec,
    r: &Rules,
    level: &str,
    room: Option<&cadaddy_walk3d::SpecRoom>,
) -> Option<(&'a cadaddy_walk3d::CeilingType, String)> {
    let lv = sp.level(level)?;
    let rated: Vec<&cadaddy_walk3d::CeilingType> = sp
        .ceiling_types
        .iter()
        .take(500)
        .filter(|t| t.kind == cadaddy_walk3d::CeilingKind::Gypsum && rating_of(t).is_some() && t.layers.iter().any(is_board))
        .collect();
    if rated.is_empty() {
        return None;
    }
    let storey = |name: &str| !super::super::wallgen::roof_level(&sp.levels, name);
    let roof_over = !sp
        .levels
        .iter()
        .any(|o| storey(&o.name) && o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6);
    let (kind, words, other) = if roof_over {
        ("roof", r.words("drywall.roof_ceiling_words"), r.words("drywall.floor_ceiling_words"))
    } else {
        ("floor", r.words("drywall.floor_ceiling_words"), r.words("drywall.roof_ceiling_words"))
    };
    let words_of = |t: &str| -> Vec<String> {
        t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '-').filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let says = |t: &cadaddy_walk3d::CeilingType, ws: &[String]| {
        let have = words_of(&format!("{} {}", t.name, t.description));
        let have: Vec<String> = have.iter().flat_map(|w| w.split('-').map(str::to_string).collect::<Vec<_>>()).collect();
        ws.iter().any(|w| have.iter().any(|h| h == w))
    };
    let basis_words = room.and_then(|x| x.ceiling_source.as_deref()).map(words_of).unwrap_or_default();
    let from_basis: Vec<_> = rated.iter().copied().filter(|t| basis_words.iter().any(|w| w.eq_ignore_ascii_case(t.name.trim()))).collect();
    let named: Vec<_> = rated.iter().copied().filter(|t| says(t, &words)).collect();
    let neither: Vec<_> = rated.iter().copied().filter(|t| !says(t, &words) && !says(t, &other)).collect();
    let (tier, why) = if !from_basis.is_empty() {
        (from_basis, "the room's ceiling height is worked out from it".to_string())
    } else if !named.is_empty() {
        (named, format!("the type the legend names for the {kind}/ceiling assembly"))
    } else if !neither.is_empty() {
        let n = neither.len();
        (neither, if n == 1 { "the legend's only rated gypsum ceiling".into() } else { "the legend's first rated gypsum ceiling".into() })
    } else {
        return None;
    };
    let t = tier.first().copied()?;
    let others: Vec<&str> = tier.iter().skip(1).take(6).map(|x| x.name.as_str()).collect();
    let boards = t.layers.iter().filter(|l| is_board(l)).count();
    let desc = if t.description.trim().is_empty() { String::new() } else { format!(" ({})", t.description.trim()) };
    let (board, _, n) = default_ceiling(r);
    let mut text = format!(
        "assumed: no ceiling type given; the {kind}/ceiling assembly over level {} is rated ({}), so this ceiling is its membrane: ceiling type {}{desc} of the ceiling legend, {boards} board layer{} ({why})",
        lv.name,
        rating_of(t).unwrap_or_default(),
        t.name,
        if boards == 1 { "" } else { "s" },
    );
    if !others.is_empty() {
        text.push_str(&format!("; other rated types: {}", others.join(", ")));
    }
    text.push_str(&format!(
        "; alternative: {n} layer{} of {board} where this ceiling is not that assembly's membrane",
        if n == 1 { "" } else { "s" }
    ));
    Some((t, text))
}

/// A ceiling's sheets laid over all its faces at once (one grid from the corner of their
/// extents, each sheet where it lands, its area what it covers of them, a sheet at an edge or
/// round a corner cut): the count is the sheets bought. How many.
#[allow(clippy::too_many_arguments)]
fn ceiling_sheets(
    polys: &[Vec<Vec2>],
    material: &str,
    ty: &str,
    th: f64,
    src: &Source,
    level: &str,
    room: &str,
    host: Handle,
    at: &Under,
    extra: &[(&'static str, String, Source)],
    sw: f64,
    sl: f64,
    upf: f64,
    layer: usize,
    r: &Rules,
    batch: &mut Batch,
) -> usize {
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flatten().copied());
    if b.is_empty() || !(sw > 0.0 && sl > 0.0 && upf > 0.0) {
        return 0;
    }
    let (lo, hi) = (b.min, b.max);
    let long_x = hi.x - lo.x >= hi.y - lo.y;
    let (dx, dy) = if long_x { (sl * upf, sw * upf) } else { (sw * upf, sl * upf) };
    let mut n = 0usize;
    let mut y = lo.y;
    while y < hi.y - 1e-6 && n < 20_000 {
        let mut x = lo.x;
        while x < hi.x - 1e-6 && n < 20_000 {
            let (a, c) = (Vec2::new(x, y), Vec2::new((x + dx).min(hi.x), (y + dy).min(hi.y)));
            // Faces drawn twice cover the sheet once.
            let land = polys.iter().map(|poly| cadaddy_geom::shoelace(&super::floors::clip_box(poly, a, c)).abs()).sum::<f64>().min(dx * dy);
            if land > 0.01 * upf * upf {
                let mut p = Piece::new("drywall", "sheet", format!("{material}, {}x{}", num_text(sw), num_text(sl)), level, src.clone());
                p.host = Some(host);
                p.room = room.to_string();
                p.ty = ty.to_string();
                p.size = inches_text(th);
                p.area_sf = land / (upf * upf);
                p = p
                    .with("sheet_ft", format!("{}x{}", num_text(sw), num_text(sl)), r.source("drywall.sheet_lengths_ft"))
                    .computed("cut", if land < dx * dy * 0.999 { "true" } else { "false" })
                    .computed("face", "ceiling")
                    .computed("layer", layer.to_string());
                for (key, v, src) in extra {
                    p = p.with(key, v.clone(), src.clone());
                }
                let cy = (a.y + c.y) / 2.0;
                // Under the layers installed before it, under the framing (or its ceiling) here.
                let top = (at.top)(a, c) - at.above_in * at.k;
                p.blocks.push(Block::new(Vec2::new(a.x, cy), Vec2::new(c.x, cy), c.y - a.y, top - th * at.k, top));
                batch.push(p);
                n += 1;
            }
            x += dx;
        }
        y += dy;
    }
    n
}

/// The rooms of unit types (guest rooms): the room elements whose number a unit instance has.
fn unit_rooms<'a>(sp: &BuildingSpec, ctx: &'a Ctx) -> Vec<(&'a RoomEl, String)> {
    let units: Vec<(String, String, String)> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .take(50_000)
        .filter_map(|u| {
            let t = |k: &str| u.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
            let number = t("number");
            (!number.is_empty()).then(|| (t("level"), number, if t("unit_type").is_empty() { t("type") } else { t("unit_type") }))
        })
        .collect();
    let mut out = Vec::new();
    for rm in &ctx.rooms {
        if rm.number.trim().is_empty() {
            continue;
        }
        if let Some((_, _, ty)) =
            units.iter().find(|(lv, n, _)| n.eq_ignore_ascii_case(rm.number.trim()) && (lv.is_empty() || lv.eq_ignore_ascii_case(&rm.level)))
        {
            out.push((rm, ty.clone()));
        }
    }
    out
}

/// The toilet accessories the submittals list, in the rooms their titles name: a unit's rooms
/// (guest rooms) or the public toilets. Each room in scope takes its share of the listed
/// quantity; a quantity smaller than the rooms goes to the accessible units first.
fn accessories(sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, upf: f64, k: f64) {
    let items: Vec<&Fact> = r.facts_of("specialties.accessory").collect();
    if items.is_empty() {
        batch.missing.insert("toilet accessories".into(), "no toilet accessory submittal read (bim.atoms.docs)".into());
        return;
    }
    let units = unit_rooms(sp, ctx);
    let public_words = r.words("specialties.public_room_words");
    // A public toilet by its name's words (whole words: `RR`, not the `RR` in a corridor).
    let public: Vec<&RoomEl> = ctx
        .rooms
        .iter()
        .filter(|rm| {
            let name = rm.name.to_ascii_uppercase();
            let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
            public_words.iter().any(|w| if w.contains(' ') { name.contains(w.as_str()) } else { words.contains(&w.as_str()) })
        })
        .collect();
    let accessible = |ty: &str| {
        let u = ty.to_ascii_uppercase();
        u.contains("ADA") || u.contains("ACCESSIBLE") || u.contains("HC")
    };
    let mut unplaced = 0.0;
    for f in items {
        let Some(n) = f.number.filter(|n| *n >= 1.0) else { continue };
        let scope: Vec<(&RoomEl, bool)> = if f.scope.contains("unit rooms") {
            units.iter().map(|(rm, ty)| (*rm, accessible(ty))).collect()
        } else if f.scope.contains("public") {
            public.iter().map(|rm| (*rm, false)).collect()
        } else {
            Vec::new()
        };
        if scope.is_empty() {
            unplaced += n;
            continue;
        }
        let rooms: Vec<&RoomEl> = if n < scope.len() as f64 && scope.iter().any(|(_, a)| *a) {
            scope.iter().filter(|(_, a)| *a).map(|(rm, _)| *rm).collect()
        } else {
            scope.iter().map(|(rm, _)| *rm).collect()
        };
        let per = (n / rooms.len() as f64).round().max(1.0);
        let mut left = n;
        for rm in rooms.iter() {
            if left < 1.0 {
                break;
            }
            let q = per.min(left);
            left -= q;
            let mut p = Piece::new("specialties", "accessory", f.value.clone(), &rm.level, f.source_of());
            p.host = Some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = q;
            p = p.computed("position", "the room's centre: the documents give no position").computed("rooms", f.scope.clone());
            let c = centroid(&rm.outline);
            p.blocks.push(marker(c, 4.0 * k, rm.z + 4.0 * upf, 4.0 * k));
            batch.push(p);
        }
        unplaced += left.max(0.0);
    }
    if unplaced > 0.0 {
        batch.notes.push(format!("{unplaced} toilet accessories listed for rooms the model has none of (no unit rooms or public toilets matched)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perimeters_and_plates() {
        let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
        assert!((perimeter(&sq) - 40.0).abs() < 1e-9);
        assert_eq!(plate(&sq, 0.0, 1.0).faces.len(), 6);
        assert!(plate(&sq[..2], 0.0, 1.0).faces.is_empty());
        assert!((seg_dist(Vec2::new(5.0, 3.0), Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)) - 3.0).abs() < 1e-9);
    }
}
