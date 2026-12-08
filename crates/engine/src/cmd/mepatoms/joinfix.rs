//! A raceway joins another at a box, a conduit body or a fitting, never inside a stick (Q6819).
//!
//! A raceway end left inside another raceway's stick (a person's copy laid as a branch, an end
//! left behind when its box moved) is a tee no one can install. After every command, and once
//! over a model laid out before this:
//!
//! - **An end with its own fitting near** (the connector, bushing or coupling it was cut with,
//!   within a few feet) was left there by mistake: it is laid again to that fitting, square. A
//!   fitting is the end's own only when one of the stick's ends stood at it before the command
//!   (the command moved the end off it, or moved it off the end) and it holds neither of the
//!   stick's ends now: a `connects` entry naming a fitting the stick never stood at (a run-level
//!   list a later route left behind, a copy's source's fittings) is no reason to lay the stick to
//!   it (Q6988).
//! - **A stick laid again, moved or made keeps only the links it has** ([`untouched_links`]): its
//!   `connects` stops naming a connector, bushing or coupling none of its ends stands at, nor
//!   stood at before the command, and the fitting stops naming it (Q6988). A fitting the command
//!   took an end off (a stick cut shorter, an end left behind) is still the stick's: the gap is
//!   the raceway's, and the end may go back to it.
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
/// How near (feet) a fitting's middle stands to a stick's end for the end to be at it (the reach
/// a raceway end counts as fitted within).
const AT_FITTING_FT: f64 = 0.5;
/// The fittings a stick's end is cut with: an end stands at them, or they are not its own.
const END_FITTINGS: [&str; 3] = ["connector", "bushing", "coupling"];
/// Most sticks whose links are looked at in one command (hostile models).
const MAX_LINKED: usize = 200_000;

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

/// Correct each end found inside another's stick (module doc); `before` is the drawing before
/// the command (`None`: no record of it, any fitting the stick names may be its own). Returns
/// what was done and the sticks laid again or made (their raceways' supports follow).
pub(crate) fn fix(d: &mut Drawing, found: &[Inside], upf: f64, before: Option<&Drawing>) -> (Joined, Vec<Handle>) {
    let mut done = Joined::default();
    let mut changed: Vec<Handle> = Vec::new();
    // A host cut before: the pieces it became, to find the one an end is in now.
    let mut cut_into: std::collections::HashMap<Handle, Vec<Handle>> = std::collections::HashMap::new();
    // The boxes made: each, its middle and half width.
    let mut made: Vec<(Handle, Vec3, f64)> = Vec::new();
    for f in found.iter().take(MAX_JOINS) {
        if relay_to_own(d, f, upf, before) {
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

/// A stick's two ends (its path's first and last points).
fn ends_of(e: &Entity) -> Option<[Vec3; 2]> {
    let (segs, ..) = segments(mesh_of(e)?)?;
    Some([segs.first()?.0, segs.last()?.1])
}

/// Whether fitting `c` stands at one of `ends` (its middle within [`AT_FITTING_FT`]).
fn at_ends(c: &Entity, ends: &[Vec3; 2], upf: f64) -> bool {
    middle(c).is_some_and(|q| ends.iter().any(|p| (q - *p).len() <= AT_FITTING_FT * upf))
}

fn fitting_kind(e: &Entity) -> bool {
    END_FITTINGS.contains(&text(&props::read(&e.common.xdata), ATOM_KEY).as_str())
}

/// The fitting end `f.at` of its stick was cut with (module doc): named by the stick, near the
/// end, holding neither of the stick's ends now, and (with `before`) one an end of the stick
/// stood at before the command. Its middle.
fn own_fitting(d: &Drawing, f: &Inside, upf: f64, before: Option<&Drawing>) -> Option<Vec3> {
    let e = d.model.get(f.stick)?;
    let now = ends_of(e)?;
    let was: Option<[Vec3; 2]> = match before {
        Some(b) => Some(b.model.get(f.stick).and_then(|x| ends_of(x))?),
        None => None,
    };
    let ps = props::read(&e.common.xdata);
    handles(&text(&ps, key::CONNECTS))
        .into_iter()
        .filter_map(|c| d.model.get(c).map(|x| (c, x)))
        .filter(|(_, c)| fitting_kind(c) && !at_ends(c, &now, upf))
        .filter(|(h, _)| match (before, &was) {
            (Some(b), Some(w)) => b.model.get(*h).is_some_and(|c| at_ends(c, w, upf)),
            _ => true,
        })
        .filter_map(|(_, c)| middle(c))
        .map(|q| ((q - f.at).len(), q))
        .filter(|(x, _)| *x > upf / 2.0 && *x <= OWN_FITTING_FT * upf)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

/// An end with its own fitting near: laid again to it, square. Whether it was.
fn relay_to_own(d: &mut Drawing, f: &Inside, upf: f64, before: Option<&Drawing>) -> bool {
    let Some(to) = own_fitting(d, f, upf, before) else { return false };
    let Some(e) = d.model.get(f.stick) else { return false };
    let Some((segs, r, sides)) = mesh_of(e).and_then(segments) else { return false };
    let ps = props::read(&e.common.xdata);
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

/// The links of the sticks `sticks` (laid again, moved or made by a command; `before`: the
/// drawing before it) to fittings none of their ends stands at, nor stood at before (module doc):
/// (stick, fitting) pairs, read only.
pub(crate) fn untouched_links(d: &Drawing, before: &Drawing, sticks: &[Handle], upf: f64) -> Vec<(Handle, Handle)> {
    let mut cut: Vec<(Handle, Handle)> = Vec::new();
    for h in sticks.iter().take(MAX_LINKED) {
        let Some(e) = d.model.get(*h) else { continue };
        let ps = props::read(&e.common.xdata);
        if text(&ps, ATOM_KEY) != "conduit" {
            continue;
        }
        let Some(ends) = ends_of(e) else { continue };
        let was = before.model.get(*h).and_then(|x| ends_of(x));
        for c in handles(&text(&ps, key::CONNECTS)) {
            let stale = d.model.get(c).is_some_and(|x| fitting_kind(x) && !at_ends(x, &ends, upf));
            let stood = was.is_some_and(|w| before.model.get(c).is_some_and(|x| at_ends(x, &w, upf)));
            if stale && !stood && !cut.contains(&(*h, c)) {
                cut.push((*h, c));
            }
        }
    }
    cut
}

/// Take the links [`untouched_links`] found off both sides: the stick stops naming the fitting
/// and the fitting the stick.
pub(crate) fn drop_links(d: &mut Drawing, cut: &[(Handle, Handle)]) {
    for (h, c) in cut {
        relink(d, *h, &[], &[*c]);
        if d.model.get(*c).is_some_and(|x| handles(&text(&props::read(&x.common.xdata), key::CONNECTS)).contains(h)) {
            relink(d, *c, &[], &[*h]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A built piece of kind `kind` of run `R#0`, its body tubes along `path` (inches).
    fn piece(d: &mut Drawing, kind: &str, path: &[Vec3]) -> Handle {
        let t = |code: i32, v: &str| cadaddy_doc::RawTag { code, value: v.to_string() };
        let tags =
            vec![t(1001, super::super::super::wallgen::APP), t(1000, "mep"), t(1000, "L1"), t(1000, "0"), t(1000, &format!("part:atom:{kind}"))];
        let mut ps = Props::default();
        ps.set(ATOM_KEY, Prop::new(kind, Source::computed()));
        ps.set("run", Prop::new("R#0", Source::computed()));
        ps.set("type", Prop::new("EMT", Source::computed()));
        let segs: Vec<(Vec3, Vec3)> = path.windows(2).map(|w| (w[0], w[1])).collect();
        if kind == "conduit" {
            ps.set("start", Prop::new("", Source::computed()));
            restate_ends(&mut ps, &segs, 12.0);
            ps.set("length_ft", Prop::new(feet(path_len(&segs) / 12.0), Source::computed()).with_unit("ft"));
        }
        let common = cadaddy_doc::Common { xdata: props::write(&tags, &ps).into(), ..Default::default() };
        let m = tubes(&segs, 0.35, 8);
        d.add(&cadaddy_doc::Space::Model, common, EntityKind::Mesh(m)).expect("add")
    }

    fn join(d: &mut Drawing, h: Handle, to: &[Handle]) {
        d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set(key::CONNECTS, Prop::new(hexes(to), Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        })
        .expect("join");
    }

    fn path_of(s: &crate::Session, h: Handle) -> Vec<(Vec3, Vec3)> {
        s.doc().ok().and_then(|d| d.model.get(h)).and_then(|e| mesh_of(e).and_then(segments)).map(|x| x.0).unwrap_or_default()
    }

    fn links(s: &crate::Session, h: Handle) -> Vec<Handle> {
        s.doc().ok().and_then(|d| d.model.get(h)).map(|e| handles(&text(&props::read(&e.common.xdata), key::CONNECTS))).unwrap_or_default()
    }

    /// A run's stick X along x at 100 in up (a raceway of its own); a connector C beside it; a
    /// riser R1 standing 20 in off X, naming C. `at_top`: C stands at R1's top (its own fitting),
    /// else 15 in off any end R1 ever had (a run-level link a later route left behind). `built`:
    /// the supports already follow their sticks.
    fn riser_by_a_run(at_top: bool, built: bool) -> (crate::Session, [Handle; 3]) {
        let mut s = crate::Session::new();
        let d = s.doc_mut().expect("doc");
        let x = piece(d, "conduit", &[v(0.0, 0.0, 100.0), v(120.0, 0.0, 100.0)]);
        let c = if at_top {
            piece(d, "connector", &[v(60.0, 20.0, 100.5), v(60.0, 20.0, 101.5)])
        } else {
            piece(d, "connector", &[v(60.0, 15.0, 95.5), v(60.0, 15.0, 96.5)])
        };
        let r1 = piece(d, "conduit", &[v(60.0, 20.0, 60.0), v(60.0, 20.0, 100.0)]);
        join(d, c, &[r1]);
        join(d, r1, &[c]);
        if built {
            super::super::supportfollow::mark_built(d);
        }
        (s, [x, c, r1])
    }

    #[test]
    fn an_end_moved_into_a_stick_is_never_laid_to_a_fitting_it_never_stood_at() {
        let (mut s, [_x, c, r1]) = riser_by_a_run(false, true);
        // The riser moved so its top stands inside X's stick, C 15.5 in from it.
        let r = s.execute("3dmove", &json!({"handles": [r1.hex()], "delta": [0.0, -20.0, 0.0]})).expect("move");
        let p = path_of(&s, r1);
        assert_eq!(p.len(), 1, "the riser stays straight, not laid to a connector it never stood at: {p:?}");
        assert!((p[0].0 - v(60.0, 0.0, 60.0)).len() < 1e-6 && (p[0].1 - v(60.0, 0.0, 100.0)).len() < 1e-6, "{p:?}");
        // It joins X at a junction box (the branch rule), said in the command's result.
        let j = &r["raceway_joins"];
        assert_eq!(j["ends_relaid"], json!(0), "{r}");
        assert_eq!(j["junction_boxes"], json!(1), "{r}");
        // The link to the connector it does not touch is gone, both ways.
        assert!(!links(&s, r1).contains(&c), "{:?}", links(&s, r1));
        assert!(!links(&s, c).contains(&r1), "{:?}", links(&s, c));
        assert!(j["stale_links_dropped"].as_u64().is_some_and(|n| n >= 1), "{r}");
        // Its ends given again in the other order (the same two points): nothing laid again.
        let r = s
            .execute("bim.props.set", &json!({"handle": r1.hex(), "props": {"start": "60.0000,0.0000,100.0000", "end": "60.0000,0.0000,60.0000"}}))
            .expect("set");
        assert!(r.get("raceway_joins").is_none(), "{r}");
        assert_eq!(path_of(&s, r1), p);
    }

    #[test]
    fn an_end_moved_off_its_own_fitting_into_a_stick_is_laid_back_to_it() {
        let (mut s, [_x, c, r1]) = riser_by_a_run(true, true);
        let r = s.execute("3dmove", &json!({"handles": [r1.hex()], "delta": [0.0, -20.0, 0.0]})).expect("move");
        assert_eq!(r["raceway_joins"]["ends_relaid"], json!(1), "{r}");
        assert_eq!(r["raceway_joins"]["sticks"], json!([r1.hex()]), "{r}");
        let p = path_of(&s, r1);
        assert!(p.len() > 1, "laid again to its connector: {p:?}");
        let end = p.last().map(|x| x.1).expect("end");
        assert!((end - v(60.0, 20.0, 101.0)).len() <= 1.0, "it ends at its connector: {end:?}");
        // It stands at that connector again: the link stays.
        assert!(links(&s, r1).contains(&c));
        assert!(links(&s, c).contains(&r1));
    }

    #[test]
    fn erasing_a_stick_never_lays_a_neighbour_to_a_fitting_it_does_not_stand_at() {
        // A model laid out before the supports followed (the first look takes in all of it): a
        // run H ends inside X's stick, H and the riser R1 both naming C, which H never stood at.
        let (mut s, [x, c, r1]) = riser_by_a_run(false, false);
        let d = s.doc_mut().expect("doc");
        let h = piece(d, "conduit", &[v(60.0, -130.0, 100.0), v(60.0, 0.0, 100.0)]);
        join(d, h, &[c]);
        join(d, c, &[r1, h]);
        let before = path_of(&s, h);
        let r = s.execute("erase", &json!({"handles": [r1.hex()]})).expect("erase");
        let p = path_of(&s, h);
        assert_eq!(p, before, "the neighbour is not laid to a connector it does not touch: {r}");
        assert_eq!(r["raceway_joins"]["ends_relaid"], json!(0), "{r}");
        assert!(s.doc().expect("doc").model.get(x).is_some());
    }
}
