//! A piece's properties follow its body (Q6723). A hand edit of a built piece's geometry (MOVE,
//! 3DMOVE, STRETCH, ROTATE, SCALE, a grip, a person's move put back after a rebuild) leaves its
//! `start`, `end`, `length_ft`, `run_ft`, `elevation` and `elevation_top` as the body now stands,
//! so the takeoff, the count index and the next edit read where the piece is, not where the build
//! put it. A property the edit set itself (`bim.atoms.edit`, `bim.props.set`) stays as it was
//! set.
//!
//! A stick, a cable, a wire and a rod are built as tubes, one per straight leg
//! ([`super::build::tube`]): the centre of each ring of a tube is a point of the piece's
//! centreline, which every affine edit (move, turn, scale, mirror) carries along and a stretch
//! of a ring's points moves with them.

use cadaddy_doc::props::{self, Prop, Props};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use serde_json::Value;

use super::{ATOM_KEY, MAX_PIECES, bend_deg, path_ft};

/// Most pieces one command's follow-up looks at (hostile drawings).
const MAX_FOLLOW: usize = 200_000;
/// The properties holding a length along the piece (feet), changed by what its body gained.
const LENGTH_KEYS: [&str; 2] = ["length_ft", "run_ft"];

/// The centreline of a body built as tubes, one per straight leg: each ring's centre in order,
/// a corner two legs share once. `None`: not a body of tubes.
pub(crate) fn centreline(m: &Mesh) -> Option<Vec<Vec3>> {
    let (v, f) = (m.vertices.len(), m.faces.len());
    // Each tube: two rings of `s` points, `s` sides and two caps.
    if v < 6 || 2 * f <= v {
        return None;
    }
    let den = 2 * f - v;
    if (2 * v) % den != 0 {
        return None;
    }
    let s = 2 * v / den;
    if !(3..=32).contains(&s) || v % (2 * s) != 0 {
        return None;
    }
    let n = v / (2 * s);
    if f != n * (s + 2) || n > MAX_PIECES {
        return None;
    }
    let su = u32::try_from(s).ok()?;
    let ring = |at: usize| -> Option<Vec3> {
        let pts = m.vertices.get(at..at + s)?;
        let sum = pts.iter().fold(Vec3::ZERO, |a, p| a + *p);
        Some(sum * (1.0 / s as f64)).filter(|c| c.is_finite())
    };
    let mut out: Vec<Vec3> = Vec::with_capacity(n + 1);
    for k in 0..n {
        let base = 2 * s * k;
        let b = u32::try_from(base).ok()?;
        // Its first side runs from its first ring to its second: a tube's own layout.
        if m.faces.get(k * (s + 2)).map(|fc| fc.v.as_slice()) != Some(&[b, b + 1, b + su + 1, b + su][..]) {
            return None;
        }
        let (a, z) = (ring(base)?, ring(base + s)?);
        if out.last().is_none_or(|q| (*q - a).len() > 1e-6 * (1.0 + a.len())) {
            out.push(a);
        }
        out.push(z);
    }
    (out.len() >= 2).then_some(out)
}

/// How many times a centreline turns (a degree or more).
pub(crate) fn bends(line: &[Vec3]) -> usize {
    line.windows(3).filter(|w| matches!(w, [a, b, c] if bend_deg(*b - *a, *c - *b) >= 1.0)).count()
}

/// A centreline made `len` long (sheet units) the way the field cuts a bent stick: from its start,
/// every bend where it was, its last leg longer or shorter. `Err(shortest)`: so short a cut would
/// take off a bend (`shortest`: how far along its last bend is).
pub(crate) fn lengthened(line: &[Vec3], len: f64) -> std::result::Result<Vec<Vec3>, f64> {
    let n = line.len();
    let head = line.get(..n.saturating_sub(1)).unwrap_or_default();
    let (Some(&prev), Some(&last)) = (head.last(), line.last()) else { return Err(0.0) };
    let to_last_bend = path_ft(head, 1.0);
    let leg = last - prev;
    let l = leg.len();
    if !(l > 1e-12 && len.is_finite() && len > to_last_bend + 1e-9 * (1.0 + to_last_bend)) {
        return Err(to_last_bend);
    }
    let mut out = head.to_vec();
    out.push(prev + leg * ((len - to_last_bend) / l));
    Ok(out)
}

/// A point written as a piece's `start` or `end` is (sheet units).
fn point(t: &str) -> Option<Vec3> {
    let v: Vec<f64> = t.split(',').take(4).filter_map(|x| x.trim().parse::<f64>().ok()).collect();
    match v[..] {
        [x, y, z] if x.is_finite() && y.is_finite() && z.is_finite() => Some(Vec3::new(x, y, z)),
        _ => None,
    }
}

fn point_text(p: Vec3) -> String {
    format!("{:.4},{:.4},{:.4}", p.x, p.y, p.z)
}

fn feet_text(v: f64) -> String {
    format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Where a point of the piece before the edit (`p`, on its centreline `was` or its line on
/// beyond it) is after (`now`): a straight piece's by where it lies along its axis, a bent one's
/// by the end it is at.
fn carried(was: &[Vec3], now: &[Vec3], p: Vec3) -> Option<Vec3> {
    let (w0, w1, n0, n1) = (*was.first()?, *was.last()?, *now.first()?, *now.last()?);
    if was.len() == 2 && now.len() == 2 {
        let (u0, u1) = (w1 - w0, n1 - n0);
        let l2 = u0.dot(u0);
        if l2 <= 1e-18 {
            return None;
        }
        let t = (p - w0).dot(u0) / l2;
        return Some(n0 + u1 * t).filter(|q| q.is_finite());
    }
    Some(if (p - w0).len() <= (p - w1).len() { p + (n0 - w0) } else { p + (n1 - w1) }).filter(|q| q.is_finite())
}

/// What the piece measures along itself (sheet units): between its `start` and `end` when it is
/// straight and has them (an offset's jog is longer than its body), else along its centreline.
fn measure(line: &[Vec3], ends: Option<(Vec3, Vec3)>) -> f64 {
    match ends {
        Some((a, b)) if line.len() == 2 => (b - a).len(),
        _ => path_ft(line, 1.0),
    }
}

/// The drawing's units per foot and its levels' floors (feet), read once per version of its
/// spec.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    upf: f64,
    floors: Vec<(String, f64)>,
}

thread_local! {
    static FRAME: std::cell::RefCell<Option<(std::sync::Weak<Option<String>>, std::rc::Rc<Frame>)>> = const { std::cell::RefCell::new(None) };
}

impl Frame {
    pub(crate) fn of(d: &Drawing) -> std::rc::Rc<Frame> {
        if let Some(f) = FRAME.with(|c| c.borrow().as_ref().filter(|(w, _)| d.building_spec.is(w)).map(|(_, f)| std::rc::Rc::clone(f))) {
            return f;
        }
        let sp = super::super::bspec::stored(d).ok().flatten();
        let upf = sp.as_ref().map(|s| s.units_per_foot).filter(|u| u.is_finite() && *u > 0.0).unwrap_or(12.0);
        let floors = sp
            .map(|s| s.levels.iter().filter(|l| l.elevation_ft.is_finite()).map(|l| (l.name.clone(), l.elevation_ft)).collect())
            .unwrap_or_default();
        let f = std::rc::Rc::new(Frame { upf, floors });
        FRAME.with(|c| *c.borrow_mut() = Some((d.building_spec.downgrade(), std::rc::Rc::clone(&f))));
        f
    }

    fn floor(&self, level: &str) -> Option<f64> {
        self.floors.iter().find(|(n, _)| n.eq_ignore_ascii_case(level.trim())).map(|(_, z)| *z)
    }
}

/// Set `key`'s value, its source and note kept (a number stays a number).
fn put_value(ps: &mut Props, key: &str, v: f64, text: String) {
    let Some(old) = ps.get(key).cloned() else { return };
    let value = match old.value {
        Value::Number(_) => serde_json::Number::from_f64(v).map_or(Value::String(text), Value::Number),
        _ => Value::String(text),
    };
    ps.set(key, Prop { value, ..old });
}

/// The properties of piece `now` (as an edit left it) that follow its body from where it was
/// (`before`): `None` when none is to change (not a piece, its body not edited, or the edit set
/// them itself).
pub(crate) fn followed(before: &Entity, now: &Entity, fr: &Frame) -> Option<Props> {
    let (EntityKind::Mesh(m0), EntityKind::Mesh(m1)) = (&before.kind, &now.kind) else { return None };
    if m0.vertices == m1.vertices {
        return None;
    }
    let was = props::read(&before.common.xdata);
    let mut ps = props::read(&now.common.xdata);
    ps.get(ATOM_KEY)?;
    let upf = fr.upf;
    // Only what the edit left as it was.
    let kept = |ps: &Props, k: &str| ps.get(k).is_some() && ps.get(k) == was.get(k);
    let mut changed = false;
    if let (Some(c0), Some(c1)) = (centreline(m0), centreline(m1)) {
        let ends_of = |ps: &Props| Some((point(&ps.get("start")?.text())?, point(&ps.get("end")?.text())?));
        let ends0 = ends_of(&was);
        for key in ["start", "end"] {
            if !kept(&ps, key) {
                continue;
            }
            let Some(q) = ps.get(key).and_then(|p| point(&p.text())).and_then(|p| carried(&c0, &c1, p)) else { continue };
            put_value(&mut ps, key, 0.0, point_text(q));
            changed = true;
        }
        let ends1 = ends0.and_then(|(a, b)| Some((carried(&c0, &c1, a)?, carried(&c0, &c1, b)?)));
        let gained = (measure(&c1, ends1) - measure(&c0, ends0)) / upf;
        if gained.is_finite() && gained.abs() > 1e-6 {
            for key in LENGTH_KEYS {
                if !kept(&ps, key) {
                    continue;
                }
                let Some(v) = ps.get(key).and_then(|p| p.text().trim().parse::<f64>().ok()).filter(|v| v.is_finite()) else { continue };
                let v = (v + gained).max(0.0);
                let text = if key == "run_ft" { format!("{v:.2}") } else { feet_text(v) };
                put_value(&mut ps, key, v, text);
                changed = true;
            }
        }
    }
    // Its height above its level (filed under another storey: above that one's floor).
    if let (Some((lo0, hi0)), Some((lo1, hi1))) = (super::build::z_range(m0), super::build::z_range(m1)) {
        let level = |e: &Entity| super::super::bspec::made_level(e).unwrap_or_default();
        let (l0, l1) = (level(before), level(now));
        let shift = if l0.eq_ignore_ascii_case(&l1) { 0.0 } else { fr.floor(&l0).zip(fr.floor(&l1)).map_or(0.0, |(a, b)| a - b) };
        for (key, dz) in [("elevation", lo1 - lo0), ("elevation_top", hi1 - hi0)] {
            if !kept(&ps, key) || (dz.abs() <= 1e-9 && shift == 0.0) {
                continue;
            }
            let Some(v) = ps.get(key).and_then(|p| p.text().trim().parse::<f64>().ok()).filter(|v| v.is_finite()) else { continue };
            let v = ((v + dz / upf + shift) * 100.0).round() / 100.0;
            put_value(&mut ps, key, v, format!("{v}"));
            changed = true;
        }
    }
    changed.then_some(ps)
}

/// After a change to the drawing (`before` → `d`): the new properties of every piece whose body
/// an edit changed, as [`followed`] gives them (read only: nothing to change, nothing is written).
pub(crate) fn followed_bodies(before: &Drawing, d: &Drawing) -> Vec<(Handle, Vec<cadaddy_doc::RawTag>)> {
    let (_, modified, _) = before.model.changes(&d.model);
    let mut fr: Option<std::rc::Rc<Frame>> = None;
    let mut out = Vec::new();
    for h in modified.iter().take(MAX_FOLLOW) {
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        if !matches!(b.kind, EntityKind::Mesh(_)) || !super::is_atom(b) {
            continue;
        }
        let fr = fr.get_or_insert_with(|| Frame::of(d));
        if let Some(ps) = followed(a, b, fr) {
            out.push((*h, props::write(&b.common.xdata, &ps)));
        }
    }
    out
}

/// Write what [`followed_bodies`] found.
pub(crate) fn write_followed(d: &mut Drawing, edits: Vec<(Handle, Vec<cadaddy_doc::RawTag>)>) {
    for (h, x) in edits {
        let _ = d.modify_entity(h, |e| e.common.xdata = x.into());
    }
}

/// Piece `h` of `d`, its body just changed from `before` outside a command (a person's move put
/// back after a rebuild): its properties follow.
pub(crate) fn follow_one(d: &mut Drawing, before: &Entity, h: Handle) {
    let Some(now) = d.model.get(h) else { return };
    if !super::is_atom(now) {
        return;
    }
    let fr = Frame::of(d);
    if let Some(ps) = followed(before, now, &fr) {
        let x = props::write(&now.common.xdata, &ps);
        let _ = d.modify_entity(h, |e| e.common.xdata = x.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tubes(path: &[Vec3], sides: u32) -> Mesh {
        let mut m = super::super::super::wallgen::empty_mesh();
        for w in path.windows(2) {
            if let [a, b] = w {
                super::super::build::tube(&mut m, *a, *b, 0.4, sides);
            }
        }
        m
    }

    #[test]
    fn a_tube_bodys_centreline_is_its_path_however_many_sides() {
        let path = [Vec3::new(0.0, 0.0, 108.0), Vec3::new(60.0, 0.0, 108.0), Vec3::new(60.0, 0.0, 56.0)];
        for sides in [3, 4, 6, 8] {
            let c = centreline(&tubes(&path, sides)).expect("a centreline");
            assert_eq!(c.len(), 3, "{sides}: {c:?}");
            for (p, q) in c.iter().zip(&path) {
                assert!((*p - *q).len() < 1e-9, "{sides}: {p:?} {q:?}");
            }
            assert_eq!(bends(&c), 1);
        }
        // A box (a strut, a strap) is no tube.
        let mut b = super::super::super::wallgen::empty_mesh();
        super::super::super::wallgen::add_box(&mut b, cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(10.0, 0.0), 1.0, 0.0, 1.0);
        assert!(centreline(&b).is_none());
        assert!(centreline(&super::super::super::wallgen::empty_mesh()).is_none());
    }

    #[test]
    fn a_bent_stick_cut_or_lengthened_keeps_its_bends() {
        let line = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(60.0, 0.0, 0.0), Vec3::new(60.0, 0.0, -48.0)];
        let longer = lengthened(&line, 120.0).expect("longer");
        assert_eq!(bends(&longer), 1);
        assert!((path_ft(&longer, 1.0) - 120.0).abs() < 1e-9);
        assert!((longer[2] - Vec3::new(60.0, 0.0, -60.0)).len() < 1e-9);
        let shorter = lengthened(&line, 70.0).expect("shorter");
        assert_eq!(bends(&shorter), 1);
        assert_eq!(lengthened(&line, 60.0), Err(60.0));
        assert_eq!(lengthened(&line, 30.0), Err(60.0));
        assert!(lengthened(&line, f64::NAN).is_err());
        assert!(lengthened(&line[..1], 10.0).is_err());
    }

    #[test]
    fn hostile_bodies_never_panic() {
        let mut m = tubes(&[Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)], 8);
        m.vertices.truncate(5);
        assert!(centreline(&m).is_none());
        let mut m = tubes(&[Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)], 8);
        if let Some(v) = m.vertices.first_mut() {
            *v = Vec3::new(f64::NAN, 0.0, 0.0);
        }
        assert!(centreline(&m).is_none());
        assert!(carried(&[Vec3::ZERO, Vec3::ZERO], &[Vec3::ZERO, Vec3::ZERO], Vec3::ZERO).is_none());
    }
}
