//! A raceway joins another at a box, a conduit body or a fitting, never inside a stick (Q6819).
//!
//! A raceway end left inside another raceway's stick (a person's copy laid as a branch, an end
//! left behind when its box moved) is a tee no one can install. After every command, and once
//! over a model laid out before this:
//!
//! - **An end with its own fitting near** (the connector, bushing or coupling it was cut with,
//!   within a few feet) was left there by mistake: it is laid again to that fitting, square.
//! - **A bare end** is a branch: the run is cut where the branch meets it and a junction box
//!   (the rules' `junction`) joins the three there, each with its connector and locknut, the run's
//!   far piece a stick of its own. The box is inferred, says what was drawn (`design:join`) and
//!   why, and is bought like any other.

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use cadaddy_mepfix::key;

use super::super::propfill::WithNote;
use super::follow::{path_len, restate_ends, segments, square_leg, tubes};
use super::{ATOM_KEY, rules};

/// The rule every change here cites.
pub(crate) const RULE: &str = "a raceway joins another at a box, a conduit body or a fitting, never inside a stick: a branch meeting a run inside a stick is joined there by a junction box (NEC 314.16, 4\" square); an end left inside another raceway goes back to its own fitting (Q6819)";
/// How far (feet) an end's own fitting may stand for the end to be laid back to it.
const OWN_FITTING_FT: f64 = 3.0;
/// Most joins corrected in one command (hostile models).
const MAX_JOINS: usize = 20_000;

/// A raceway end inside another raceway's stick: the stick, the end, the host stick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inside {
    pub stick: Handle,
    pub at: Vec3,
    pub host: Handle,
}

/// What the corrections did.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Joined {
    pub ends_relaid: usize,
    pub junctions: usize,
    /// Further branches joined into a junction box made for another.
    pub junctions_joined: usize,
}

impl Joined {
    pub(crate) fn any(&self) -> bool {
        self.ends_relaid + self.junctions + self.junctions_joined > 0
    }
    #[cfg(test)]
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::json!({"endsRelaid": self.ends_relaid, "junctionBoxes": self.junctions, "intoThoseBoxes": self.junctions_joined, "rule": RULE})
    }
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn handles(t: &str) -> Vec<Handle> {
    t.split([',', ' ']).filter_map(|x| Handle::parse_hex(x.trim())).take(64).collect()
}

fn hexes(hs: &[Handle]) -> String {
    hs.iter().map(|h| h.hex()).collect::<Vec<_>>().join(",")
}

fn mesh_of(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

fn middle(e: &Entity) -> Option<Vec3> {
    let m = mesh_of(e)?;
    if m.vertices.is_empty() {
        return None;
    }
    let s = m.vertices.iter().fold(Vec3 { x: 0.0, y: 0.0, z: 0.0 }, |a, v| a + *v);
    let c = s * (1.0 / m.vertices.len() as f64);
    c.is_finite().then_some(c)
}

fn feet(v: f64) -> String {
    format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Correct each end found inside another's stick (module doc). Returns what was done and the
/// sticks laid again or made (their raceways' supports follow).
pub(crate) fn fix(d: &mut Drawing, found: &[Inside], upf: f64) -> (Joined, Vec<Handle>) {
    let mut done = Joined::default();
    let mut changed: Vec<Handle> = Vec::new();
    // A host cut before: the pieces it became, to find the one an end is in now.
    let mut cut_into: std::collections::HashMap<Handle, Vec<Handle>> = std::collections::HashMap::new();
    // The boxes made: each, its middle and half width.
    let mut made: Vec<(Handle, Vec3, f64)> = Vec::new();
    for f in found.iter().take(MAX_JOINS) {
        if relay_to_own(d, f, upf) {
            done.ends_relaid += 1;
            changed.push(f.stick);
            continue;
        }
        // An end in a box made here for another branch: into that box.
        if let Some((bx, _, _)) = made.iter().find(|(_, c, half)| (*c - f.at).len() <= *half * 1.5)
            && into_box(d, f.stick, f.at, *bx, upf)
        {
            done.junctions_joined += 1;
            changed.push(f.stick);
            continue;
        }
        let pieces: Vec<Handle> = std::iter::once(f.host).chain(cut_into.get(&f.host).into_iter().flatten().copied()).collect();
        let Some(host) = pieces.into_iter().find(|h| inside(d, *h, f.at, upf).is_some()) else { continue };
        if let Some((far, bx, c, half)) = junction(d, f.stick, f.at, host, upf) {
            done.junctions += 1;
            cut_into.entry(f.host).or_default().push(far);
            made.push((bx, c, half));
            changed.extend([host, far, f.stick]);
        }
    }
    (done, changed)
}

/// Where in stick `h` point `p` lies inside its body (away from its tubes' ends): the tube and
/// how far along it (0..1).
fn inside(d: &Drawing, h: Handle, p: Vec3, upf: f64) -> Option<(usize, f64)> {
    let (segs, r, _) = segments(mesh_of(d.model.get(h)?)?)?;
    let quarter = upf / 48.0;
    segs.iter().enumerate().find_map(|(k, (a, b))| {
        let (dd, t) = super::supportfollow::to_segment(p, *a, *b);
        let len = (*b - *a).len();
        (dd <= r + quarter && t * len > r * 2.0 + quarter && (1.0 - t) * len > r * 2.0 + quarter).then_some((k, t))
    })
}

/// An end with its own fitting near: laid again to it, square. Whether it was.
fn relay_to_own(d: &mut Drawing, f: &Inside, upf: f64) -> bool {
    let Some(e) = d.model.get(f.stick) else { return false };
    let Some((segs, r, sides)) = mesh_of(e).and_then(segments) else { return false };
    let ps = props::read(&e.common.xdata);
    let own: Option<Vec3> = handles(&text(&ps, key::CONNECTS))
        .into_iter()
        .filter_map(|c| d.model.get(c))
        .filter(|c| matches!(text(&props::read(&c.common.xdata), ATOM_KEY).as_str(), "connector" | "bushing" | "coupling"))
        .filter_map(|c| middle(c))
        .map(|q| ((q - f.at).len(), q))
        .filter(|(x, _)| *x > upf / 2.0 && *x <= OWN_FITTING_FT * upf)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1);
    let Some(to) = own else { return false };
    let eps = upf / 12.0 / 32.0;
    let (Some(first), Some(last)) = (segs.first().map(|s| s.0), segs.last().map(|s| s.1)) else { return false };
    let mut out = segs.clone();
    if (first - f.at).len() <= (last - f.at).len() {
        let leg: Vec<(Vec3, Vec3)> = square_leg(first, to, eps).into_iter().rev().map(|(a, b)| (b, a)).collect();
        out = leg.into_iter().chain(out).collect();
    } else {
        out.extend(square_leg(last, to, eps));
    }
    let added = path_len(&out) - path_len(&segs);
    let mut p = ps.clone();
    restate_ends(&mut p, &out, upf);
    if let Some(l) = p.get("length_ft").map(Prop::text).and_then(|t| t.parse::<f64>().ok()) {
        p.set("length_ft", Prop::new(feet((l + added / upf).max(0.0)), Source::computed()).with_unit("ft"));
    }
    p.set(
        "relaid",
        Prop::new(
            format!("its end laid again to its own fitting: it was left inside another raceway's stick ({:.1} in added)", added / upf * 12.0),
            super::rule_source(RULE),
        ),
    );
    let m = tubes(&out, r, sides);
    d.modify_entity(f.stick, |e| {
        e.kind = EntityKind::Mesh(m);
        let x = props::write(&e.common.xdata, &p);
        e.common.xdata = x.into();
    })
    .is_ok()
}

/// A fitting's body and props, made from template `t`'s tags: kind, item, size, where.
#[allow(clippy::too_many_arguments)]
fn new_piece(
    d: &mut Drawing,
    t: &Entity,
    kind: &'static str,
    item: &str,
    ty: &str,
    size: &str,
    body: Mesh,
    connects: &[Handle],
    source: &str,
    extra: &[(&str, String)],
) -> Handle {
    let h = d.new_handle();
    let tp = props::read(&t.common.xdata);
    let mut ps = Props::default();
    ps.set(ATOM_KEY, Prop::new(kind, Source::computed()));
    ps.set("item", Prop::new(item.to_string(), super::rule_source(source)));
    ps.set("type", Prop::new(ty.to_string(), super::rule_source(source)));
    if !size.is_empty() {
        ps.set("size", Prop::new(size.to_string(), super::rule_source(source)));
    }
    for k in [key::LEVEL, key::SYSTEM, "run", "circuit", "circuits", "panel", "room", "feeder"] {
        if let Some(v) = tp.get(k) {
            ps.set(k, v.clone());
        }
    }
    ps.set("source_rule", Prop::new(source.to_string(), super::rule_source(source)));
    for (k, v) in extra {
        ps.set(k, Prop::new(v.clone(), super::rule_source(RULE)));
    }
    ps.set(key::CONNECTS, Prop::new(hexes(connects), Source::computed()));
    let mut e = t.clone();
    e.handle = h;
    e.kind = EntityKind::Mesh(body);
    let x = super::supportfollow::retag_piece(props::write(&e.common.xdata, &ps), kind, item);
    e.common.xdata = super::follow::inferred(x, h, RULE).into();
    d.model.push(e);
    h
}

/// Add `add` to (and take `drop` from) the pieces piece `h` names.
fn relink(d: &mut Drawing, h: Handle, add: &[Handle], drop: &[Handle]) {
    let _ = d.modify_entity(h, |e| {
        let mut ps = props::read(&e.common.xdata);
        let mut cn: Vec<Handle> = handles(&text(&ps, key::CONNECTS)).into_iter().filter(|x| !drop.contains(x)).collect();
        for a in add {
            if !cn.contains(a) {
                cn.push(*a);
            }
        }
        ps.set(key::CONNECTS, Prop::new(hexes(&cn), Source::computed()));
        let x = props::write(&e.common.xdata, &ps);
        e.common.xdata = x.into();
    });
}

/// A branch `branch` meeting run stick `host` at `at` inside it: the run cut there, a junction
/// box joining the three. The run's far piece (a new stick), the box, its middle and half width;
/// `None` when nothing was done.
fn junction(d: &mut Drawing, branch: Handle, at: Vec3, host: Handle, upf: f64) -> Option<(Handle, Handle, Vec3, f64)> {
    let rl = rules();
    let br = rl.boxes.get("junction")?;
    let he = d.model.get(host)?.as_ref().clone();
    let (segs, r, sides) = segments(mesh_of(&he)?)?;
    let (k, t) = inside(d, host, at, upf)?;
    let (a, b) = *segs.get(k)?;
    let dir = b - a;
    let len = dir.len();
    if len <= 1e-9 {
        return None;
    }
    let u = dir * (1.0 / len);
    let half = (br.dims_in[0].max(1.0) / 2.0) / 12.0 * upf;
    // Room for the box on both sides of the join along the run's tube: a join near the tube's
    // end slides the box along it, still holding the branch's end.
    let room = half + r + upf / 48.0;
    if len < 2.0 * room {
        return None;
    }
    let along = (t * len).clamp(room, len - room);
    if (along - t * len).abs() > half {
        return None;
    }
    let p = a + u * along;
    let (ea, eb) = (p - u * half, p + u * half);
    let near: Vec<(Vec3, Vec3)> = segs.iter().take(k).copied().chain(std::iter::once((a, ea))).collect();
    let far: Vec<(Vec3, Vec3)> = std::iter::once((eb, b)).chain(segs.iter().skip(k + 1).copied()).collect();
    let hps = props::read(&he.common.xdata);
    let ty = text(&hps, "type");
    let rw = rl.raceways.get(ty.as_str());
    let size = text(&hps, "size");
    let size_in = text(&hps, "body_in").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.5);
    let total_ft = text(&hps, "length_ft").parse::<f64>().ok();
    let (near_ft, far_ft) = (path_len(&near) / upf, path_len(&far) / upf);
    // The run's far piece: its own stick, with the fittings on that side.
    let fh = d.new_handle();
    let gap = |q: Vec3, path: &[(Vec3, Vec3)]| path.iter().map(|(x, y)| super::supportfollow::to_segment(q, *x, *y).0).fold(f64::INFINITY, f64::min);
    let on_far: Vec<Handle> = handles(&text(&hps, key::CONNECTS))
        .into_iter()
        .filter(|c| d.model.get(*c).and_then(|e| middle(e)).is_some_and(|q| gap(q, &far) < gap(q, &near)))
        .collect();
    let mut fps = hps.clone();
    restate_ends(&mut fps, &far, upf);
    fps.set("length_ft", Prop::new(feet(far_ft), Source::computed()).with_unit("ft"));
    fps.set("cut", Prop::new("true", Source::computed()));
    fps.set(key::CONNECTS, Prop::new(hexes(&on_far), Source::computed()));
    fps.remove("relaid");
    let mut fe = he.clone();
    fe.handle = fh;
    fe.kind = EntityKind::Mesh(tubes(&far, r, sides));
    let x = props::write(&fe.common.xdata, &fps);
    fe.common.xdata = super::follow::inferred(x, fh, RULE).into();
    d.model.push(fe);
    for c in &on_far {
        relink(d, *c, &[fh], &[host]);
    }
    // The run's near piece: the host, cut back to the box.
    let mut nps = hps.clone();
    restate_ends(&mut nps, &near, upf);
    nps.set("length_ft", Prop::new(feet(near_ft), Source::computed()).with_unit("ft"));
    nps.set("cut", Prop::new("true", Source::computed()));
    if let Some(t) = total_ft {
        nps.set(
            "design:length_ft",
            Prop::new(feet(t), Source::computed()).with_note("the stick as it was laid, before the branch's junction box cut it"),
        );
    }
    let keep: Vec<Handle> = handles(&text(&hps, key::CONNECTS)).into_iter().filter(|c| !on_far.contains(c)).collect();
    nps.set(key::CONNECTS, Prop::new(hexes(&keep), Source::computed()));
    let nm = tubes(&near, r, sides);
    let _ = d.modify_entity(host, |e| {
        e.kind = EntityKind::Mesh(nm);
        let x = props::write(&e.common.xdata, &nps);
        e.common.xdata = x.into();
    });
    // The box, along the run, and a connector (and locknut) for each of the three.
    let mut body = super::super::wallgen::empty_mesh();
    let w = br.dims_in[0].max(1.0) / 12.0 * upf;
    let h = br.dims_in[1].max(1.0) / 12.0 * upf;
    let deep = br.dims_in[2].max(0.5) / 12.0 * upf;
    let along = cadaddy_geom::Vec2::new(u.x, u.y);
    let along = if along.len() > 1e-6 { along } else { cadaddy_geom::Vec2::new(1.0, 0.0) };
    let half_along = along * (1.0 / along.len()) * (w / 2.0);
    let c2 = cadaddy_geom::Vec2::new(p.x, p.y);
    super::super::wallgen::add_box(&mut body, c2 - half_along, c2 + half_along, h, p.z - deep / 2.0, p.z + deep / 2.0);
    let design = "a branch drawn into the run's stick, with no box or fitting there";
    let bx = new_piece(
        d,
        &he,
        "box",
        &br.item,
        &br.size,
        &br.size,
        body,
        &[],
        &br.source,
        &[
            ("junction", "3".into()),
            ("cubic_in", format!("{}", br.cubic_in)),
            ("depth_in", format!("{}", br.depth_in)),
            ("material", br.material.clone()),
            ("design:join", design.into()),
        ],
    );
    let (conn_item, conn_src, no_nut) =
        rw.map_or(("Connector".to_string(), RULE.to_string(), false), |w| (w.connector.clone(), w.stock_source.clone(), w.no_locknut));
    let branch_end = {
        let be = d.model.get(branch)?;
        let (bs, ..) = segments(mesh_of(be)?)?;
        let (f, l) = (bs.first()?.0, bs.last()?.1);
        if (f - at).len() <= (l - at).len() { (f, bs.first().map(|s| s.0 - s.1)?) } else { (l, bs.last().map(|s| s.1 - s.0)?) }
    };
    let mut conns = Vec::new();
    for (stick, spot, way) in [(host, ea, u * -1.0), (fh, eb, u), (branch, branch_end.0, branch_end.1)] {
        let a = super::Atom::fitting("connector", conn_item.clone(), &ty, &size, spot, way, size_in * 1.3, &conn_src);
        let c = new_piece(d, &he, "connector", &conn_item, &ty, &size, super::build::body(&a, upf), &[stick, bx], &conn_src, &[]);
        if !no_nut && !rl.locknut_item.is_empty() {
            let n = super::Atom::fitting("locknut", rl.locknut_item.clone(), &ty, &size, spot, way, size_in * 1.6, &rl.locknut_source);
            let nh = new_piece(d, &he, "locknut", &rl.locknut_item, &ty, &size, super::build::body(&n, upf), &[c], &rl.locknut_source, &[]);
            relink(d, c, &[nh], &[]);
        }
        relink(d, stick, &[c], &[]);
        conns.push(c);
    }
    relink(d, bx, &conns, &[]);
    Some((fh, bx, p, half))
}

/// A branch ending inside a junction box made here: its connector (and locknut) into it.
fn into_box(d: &mut Drawing, branch: Handle, at: Vec3, bx: Handle, upf: f64) -> bool {
    let rl = rules();
    let Some(be) = d.model.get(branch).map(|e| e.as_ref().clone()) else { return false };
    let Some((bs, ..)) = mesh_of(&be).and_then(segments) else { return false };
    let (Some(f), Some(l)) = (bs.first().copied(), bs.last().copied()) else { return false };
    let (spot, way) = if (f.0 - at).len() <= (l.1 - at).len() { (f.0, f.0 - f.1) } else { (l.1, l.1 - l.0) };
    let ps = props::read(&be.common.xdata);
    let (ty, size) = (text(&ps, "type"), text(&ps, "size"));
    let size_in = text(&ps, "body_in").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.5);
    let rw = rl.raceways.get(ty.as_str());
    let (item, src, no_nut) =
        rw.map_or(("Connector".to_string(), RULE.to_string(), false), |w| (w.connector.clone(), w.stock_source.clone(), w.no_locknut));
    let a = super::Atom::fitting("connector", item.clone(), &ty, &size, spot, way, size_in * 1.3, &src);
    let c = new_piece(d, &be, "connector", &item, &ty, &size, super::build::body(&a, upf), &[branch, bx], &src, &[]);
    if !no_nut && !rl.locknut_item.is_empty() {
        let n = super::Atom::fitting("locknut", rl.locknut_item.clone(), &ty, &size, spot, way, size_in * 1.6, &rl.locknut_source);
        let nh = new_piece(d, &be, "locknut", &rl.locknut_item, &ty, &size, super::build::body(&n, upf), &[c], &rl.locknut_source, &[]);
        relink(d, c, &[nh], &[]);
    }
    relink(d, branch, &[c], &[]);
    relink(d, bx, &[c], &[]);
    let _ = d.modify_entity(bx, |e| {
        let mut ps = props::read(&e.common.xdata);
        let n = text(&ps, "junction").parse::<usize>().unwrap_or(3) + 1;
        ps.set("junction", Prop::new(n.to_string(), super::rule_source(RULE)));
        let x = props::write(&e.common.xdata, &ps);
        e.common.xdata = x.into();
    });
    true
}
