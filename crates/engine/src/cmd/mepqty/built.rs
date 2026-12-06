//! The built model's runs, measured from their bodies (Q6804). Once `model.build` has laid the
//! runs, a takeoff is of what is in the model: a pipe copied, scaled along its run, stretched,
//! moved, erased or copied up a storey changes the lengths by exactly that piece, and a piece of a
//! system the spec no longer names still counts under its own system.
//!
//! What counts as length, each piece by its own body:
//! - a duct, pipe, tray or conduit segment (`part:segment`): the centreline of each straight
//!   piece of its body (a box's two end faces' centres, a tube's or an upright riser's two rings'
//!   centres), in 3D;
//! - a drop at a run's corner (`part:fitting:drop`): its rise, its body's height less the
//!   section's depth (the spec's takeoff counts a drop's height in its run);
//! - a raceway stick or a cable built as pieces (`part:atom:conduit`, `part:atom:cable`): its
//!   own `length_ft` (`run_ft`), which follows its body after every edit (Q6723).
//!
//! Elbows, tees and the other fittings are counted as fittings, not length (the segments run
//! corner to corner).

use cadaddy_doc::{Drawing, Entity, EntityKind, Mesh};
use cadaddy_geom::Vec3;
use cadaddy_mepfix::key;
use cadaddy_walk3d::MepKind;

/// Faces of one body looked at, at most (hostile drawings).
const MAX_FACES: usize = 400_000;
/// Straight pieces of one body, at most.
const MAX_LEGS: usize = 10_000;

/// One straight piece of a built run's body: its centreline ends (sheet units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Leg {
    pub a: Vec3,
    pub b: Vec3,
}

impl Leg {
    pub(crate) fn len(&self) -> f64 {
        let l = (self.b - self.a).len();
        if l.is_finite() { l } else { 0.0 }
    }
    /// Its length in plan.
    pub(crate) fn plan(&self) -> f64 {
        let l = (self.b.x - self.a.x).hypot(self.b.y - self.a.y);
        if l.is_finite() { l } else { 0.0 }
    }
    /// Lying more along the floor than up it (hangers hold it; a riser stands).
    pub(crate) fn level_run(&self) -> bool {
        self.plan() >= (self.b.z - self.a.z).abs()
    }
}

/// One built piece of a run: where it is filed, its system, kind and size, what it is by the
/// documents, the run it was built from and how long it is.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub level: String,
    pub system: String,
    pub kind: MepKind,
    pub size_in: [f64; 2],
    /// Its provenance when no plan draws it (`derived`, `inferred`), as the takeoff writes it.
    pub made: Option<String>,
    /// The id of the run it was built from (`mepid` up to its last `/`).
    pub run: String,
    /// Its length, feet.
    pub length_ft: f64,
    /// Of its length, what stands up rather than lying along the floor (Q6964): a riser's, a
    /// fixture leg's or a drop's height, feet; the rest of `length_ft` is horizontal.
    pub vertical_ft: f64,
    /// Its straight pieces along the floor (hangers): plan length, feet, and its top, sheet units.
    pub hung: Vec<(f64, f64)>,
}

fn kind_of(k: &str) -> Option<MepKind> {
    match k.trim().to_ascii_lowercase().as_str() {
        "duct" => Some(MepKind::Duct),
        "pipe" => Some(MepKind::Pipe),
        "conduit" => Some(MepKind::Conduit),
        "tray" => Some(MepKind::Tray),
        "cable" => Some(MepKind::Cable),
        _ => None,
    }
}

/// Inches as a size tag writes them: `2`, `0.75`, `3/4"`, `1-1/4"`.
fn inches(t: &str) -> Option<f64> {
    let t = t.trim().trim_end_matches('"').trim();
    let frac = |f: &str| -> Option<f64> {
        let (n, d) = f.split_once('/')?;
        let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
        (d > 0.0).then(|| n / d)
    };
    let v = if let Some((w, f)) = t.split_once('-') {
        w.trim().parse::<f64>().ok()? + frac(f)?
    } else if t.contains('/') {
        frac(t)?
    } else {
        t.parse::<f64>().ok()?
    };
    (v.is_finite() && v > 0.0).then_some(v)
}

/// A size tag (`24x12` rectangular, `10` round, `3/4"` a trade size) as `[w, h]` inches, h 0
/// when round.
pub(crate) fn size_of(t: &str) -> Option<[f64; 2]> {
    match t.split_once(['x', 'X']) {
        Some((w, h)) => Some([inches(w)?, inches(h)?]),
        None => Some([inches(t)?, 0.0]),
    }
}

fn mean(pts: &[Vec3]) -> Option<Vec3> {
    if pts.is_empty() {
        return None;
    }
    let s = pts.iter().fold(Vec3::ZERO, |a, p| a + *p);
    Some(s * (1.0 / pts.len() as f64)).filter(|c| c.is_finite())
}

/// The bodies a mesh is made of: each a run of its vertices its faces join (the build appends
/// one body's vertices, then its faces, body after body).
fn bodies(m: &Mesh) -> Vec<(usize, usize)> {
    let n = m.vertices.len();
    let mut spans: Vec<(usize, usize)> = m
        .faces
        .iter()
        .take(MAX_FACES)
        .filter_map(|f| {
            let lo = f.v.iter().copied().min()? as usize;
            let hi = f.v.iter().copied().max()? as usize;
            (hi < n).then_some((lo, hi))
        })
        .collect();
    spans.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (lo, hi) in spans {
        match out.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// The straight pieces of a segment's body: a box (8 corners: `wallgen::add_box`'s layout, its
/// ends the faces at its start and at its end) by its end faces' centres; a tube or an
/// upright cylinder (two rings) by its rings' centres; anything else by its two points farthest
/// apart.
pub(crate) fn legs(m: &Mesh) -> Vec<Leg> {
    let mut out = Vec::new();
    for (lo, hi) in bodies(m).into_iter().take(MAX_LEGS) {
        let Some(v) = m.vertices.get(lo..=hi) else { continue };
        let leg = if v.len() == 8 {
            let pick = |ix: [usize; 4]| mean(&ix.iter().filter_map(|i| v.get(*i).copied()).collect::<Vec<_>>());
            pick([0, 3, 4, 7]).zip(pick([1, 2, 5, 6])).map(|(a, b)| Leg { a, b })
        } else if v.len() >= 6 && v.len() % 2 == 0 {
            let half = v.len() / 2;
            mean(v.get(..half).unwrap_or_default()).zip(mean(v.get(half..).unwrap_or_default())).map(|(a, b)| Leg { a, b })
        } else {
            farthest(v)
        };
        out.extend(leg);
    }
    out
}

/// The two points farthest apart (two sweeps).
fn farthest(v: &[Vec3]) -> Option<Leg> {
    let first = *v.iter().find(|p| p.is_finite())?;
    let far = |from: Vec3| v.iter().filter(|p| p.is_finite()).copied().fold(from, |b, q| if (q - from).len() > (b - from).len() { q } else { b });
    let a = far(first);
    Some(Leg { a, b: far(a) })
}

/// A drop's rise: its body's height less the section's depth (`depth`, sheet units).
fn rise(m: &Mesh, depth: f64) -> f64 {
    let (lo, hi) = m.vertices.iter().filter(|p| p.z.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
    if hi >= lo { (hi - lo - depth).max(0.0) } else { 0.0 }
}

/// The built runs' pieces of a drawing (`upf` sheet units a foot); `None` when the model has no
/// built run (not built yet: the takeoff is of the spec).
pub(crate) fn pieces(d: &Drawing, upf: f64) -> Option<Vec<Piece>> {
    let mut out: Vec<Piece> = Vec::new();
    for e in d.model.iter().take(super::super::mepatoms::MAX_ELEMENTS) {
        if let Some(p) = piece(e, upf) {
            out.push(p);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn piece(e: &Entity, upf: f64) -> Option<Piece> {
    use super::super::bimlook::made_tag;
    if !super::super::wallgen::made_as(e)?.eq_ignore_ascii_case("mep") {
        return None;
    }
    let part = made_tag(e, "part").unwrap_or_default().to_ascii_lowercase();
    let kind = kind_of(made_tag(e, key::KIND).unwrap_or_default())?;
    let size_in = made_tag(e, "size").and_then(size_of).unwrap_or([0.0, 0.0]);
    let (length_ft, vertical_ft, hung) = match (part.as_str(), &e.kind) {
        ("segment", EntityKind::Mesh(m)) => {
            let ls = legs(m);
            let len: f64 = ls.iter().map(Leg::len).sum();
            // Its straight pieces standing up (a riser, a fixture's leg), whole (Q6964).
            let up: f64 = ls.iter().filter(|l| !l.level_run()).map(Leg::len).sum();
            // Its top: the centreline's height and half the section's depth.
            let half = if size_in[1] > 0.0 { size_in[1] } else { size_in[0] } / 24.0 * upf;
            let top = |l: &Leg| l.a.z.max(l.b.z) + half;
            (len / upf, up / upf, ls.iter().filter(|l| l.level_run()).map(|l| (l.plan() / upf, top(l))).collect())
        }
        ("fitting:drop", EntityKind::Mesh(m)) => {
            let depth = if size_in[1] > 0.0 { size_in[1] } else { size_in[0] } / 12.0 * upf;
            // A drop is all rise.
            let r = rise(m, depth) / upf;
            (r, r, Vec::new())
        }
        ("atom:conduit" | "atom:cable", _) => {
            let ps = cadaddy_doc::props::read(&e.common.xdata);
            let ft = ["length_ft", "run_ft"]
                .iter()
                .find_map(|k| ps.get(k).and_then(|p| p.text().trim().parse::<f64>().ok()))
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            // A straight stick along the floor hangs from its straps' supports, as a run does.
            let half = size_in[0] / 24.0 * upf;
            let ends = super::super::mepatoms::build::stick_ends(&ps).map(|(a, b)| Leg { a, b });
            // A stick standing up is vertical, all of it (Q6964).
            let vertical = if ends.is_some_and(|l| !l.level_run()) { ft } else { 0.0 };
            let hung = ends
                .filter(|l| part == "atom:conduit" && l.level_run() && l.plan() > 0.0)
                .map(|l| vec![(l.plan() / upf, l.a.z.max(l.b.z) + half)])
                .unwrap_or_default();
            (ft, vertical, hung)
        }
        _ => return None,
    };
    let made = super::super::provenance::of_element(e).map(|(m, _)| m).filter(|m| !m.is_drawn()).map(|m| m.as_str().to_string());
    let id = made_tag(e, key::MEPID).unwrap_or_default();
    Some(Piece {
        level: super::super::bspec::made_level(e).unwrap_or_default(),
        system: made_tag(e, key::SYSTEM).unwrap_or_default().to_string(),
        kind,
        size_in,
        made,
        run: id.rsplit_once('/').map_or(id, |(b, _)| b).to_string(),
        length_ft: if length_ft.is_finite() { length_ft } else { 0.0 },
        vertical_ft: if vertical_ft.is_finite() && length_ft.is_finite() { vertical_ft.clamp(0.0, length_ft.max(0.0)) } else { 0.0 },
        hung,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    #[test]
    fn size_tags_read_as_inches() {
        assert_eq!(size_of("24x12"), Some([24.0, 12.0]));
        assert_eq!(size_of("2"), Some([2.0, 0.0]));
        assert_eq!(size_of("0.75"), Some([0.75, 0.0]));
        assert_eq!(size_of("3/4\""), Some([0.75, 0.0]));
        assert_eq!(size_of("1-1/4\""), Some([1.25, 0.0]));
        assert_eq!(size_of(""), None);
        assert_eq!(size_of("x"), None);
        assert_eq!(size_of("1/0"), None);
    }

    #[test]
    fn a_box_segment_is_its_ends_apart_not_its_diagonal() {
        let mut m = crate::cmd::wallgen::empty_mesh();
        crate::cmd::wallgen::add_box(&mut m, Vec2::new(0.0, 0.0), Vec2::new(30.0, 40.0), 12.0, 100.0, 108.0);
        let ls = legs(&m);
        assert_eq!(ls.len(), 1);
        assert!((ls[0].len() - 50.0).abs() < 1e-9, "{ls:?}");
        assert!(ls[0].level_run());
    }

    #[test]
    fn a_riser_is_its_height_and_hangs_from_nothing() {
        let mut m = crate::cmd::wallgen::empty_mesh();
        crate::cmd::mep::add_upright_cylinder(&mut m, Vec2::new(10.0, 10.0), 1.0, 0.0, 120.0);
        let ls = legs(&m);
        assert_eq!(ls.len(), 1);
        assert!((ls[0].len() - 120.0).abs() < 1e-9, "{ls:?}");
        assert!(!ls[0].level_run());
    }

    #[test]
    fn two_boxes_in_one_body_are_two_pieces() {
        let mut m = crate::cmd::wallgen::empty_mesh();
        crate::cmd::wallgen::add_box(&mut m, Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0), 24.0, 120.0, 132.0);
        crate::cmd::wallgen::add_box(&mut m, Vec2::new(240.0, 0.0), Vec2::new(240.0, 120.0), 24.0, 120.0, 132.0);
        let total: f64 = legs(&m).iter().map(Leg::len).sum();
        assert!((total - 360.0).abs() < 1e-9, "corner to corner, not the diagonal: {total}");
    }

    #[test]
    fn hostile_meshes_measure_without_panicking() {
        let mut m = crate::cmd::wallgen::empty_mesh();
        m.vertices.push(Vec3::new(f64::NAN, 0.0, 0.0));
        m.faces.push(cadaddy_doc::MeshFace { v: vec![0, 7, 99], hidden: 0 });
        assert!(legs(&m).iter().all(|l| l.len().is_finite()));
        assert_eq!(rise(&m, 1.0), 0.0);
    }
}
