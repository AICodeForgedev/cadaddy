//! Q6956 fix-wirefollow-split-pieces-v: a conductor stored as several pieces (piece i of n, each
//! one straight leg with its own `start` and `end`) follows its raceway piece by piece on its own
//! leg. Re-laying each piece as if it were the whole run made a V through room air (piece start
//! -> the run's box -> piece end).

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop, Props, Source};
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, Space};
use cadaddy_engine::geom::Vec3;
use serde_json::json;

use crate::boxfollow::routed_room;

fn ps(e: &Entity) -> Props {
    props::read(&e.common.xdata)
}

fn text(p: &Props, k: &str) -> String {
    p.get(k).map(|v| v.text()).unwrap_or_default()
}

fn atoms<'a>(d: &'a Drawing, kind: &str) -> Vec<&'a Entity> {
    d.model.iter().filter(|e| text(&ps(e), "atom") == kind).map(|e| e.as_ref()).collect()
}

/// A body of tubes as its centreline (each tube's ring centres, a corner two tubes share once)
/// and its tubes' sides and radius.
fn centreline(e: &Entity) -> (Vec<Vec3>, usize, f64) {
    let EntityKind::Mesh(m) = &e.kind else { return (Vec::new(), 0, 0.0) };
    let (v, f) = (m.vertices.len(), m.faces.len());
    let sides = 2 * v / (2 * f - v);
    let ring = |vs: &[Vec3]| vs.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, v| a + *v) * (1.0 / vs.len().max(1) as f64);
    let mut pts: Vec<Vec3> = Vec::new();
    let mut r = 0.0;
    for c in m.vertices.chunks(2 * sides).filter(|c| c.len() == 2 * sides) {
        let (a, b) = (ring(&c[..sides]), ring(&c[sides..]));
        r = (c[0] - a).len();
        if pts.last().is_none_or(|q| (*q - a).len() > 1e-6) {
            pts.push(a);
        }
        pts.push(b);
    }
    (pts, sides, r)
}

/// A tube of `sides` sides and radius `r` along `pts`.
fn tube(pts: &[Vec3], sides: usize, r: f64) -> Mesh {
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let u = (b - a) * (1.0 / (b - a).len());
        let helper = if u.z.abs() < 0.9 { Vec3::new(0.0, 0.0, 1.0) } else { Vec3::new(1.0, 0.0, 0.0) };
        let n1 = u.cross(helper);
        let n1 = n1 * (1.0 / n1.len());
        let n2 = u.cross(n1);
        let base = vertices.len() as u32;
        for end in [a, b] {
            for k in 0..sides {
                let t = k as f64 * std::f64::consts::TAU / sides as f64;
                vertices.push(end + n1 * (r * t.cos()) + n2 * (r * t.sin()));
            }
        }
        let s = sides as u32;
        faces.extend((0..s).map(|k| MeshFace { v: vec![base + k, base + (k + 1) % s, base + s + (k + 1) % s, base + s + k], hidden: 0 }));
        faces.push(MeshFace { v: (base..base + s).rev().collect(), hidden: 0 });
        faces.push(MeshFace { v: (base + s..base + 2 * s).collect(), hidden: 0 });
    }
    Mesh { vertices, faces, kind: Default::default() }
}

fn p3(p: Vec3) -> String {
    format!("{:.4},{:.4},{:.4}", p.x, p.y, p.z)
}

/// Wire `w` split at its corners `cuts` (indices into its centreline; empty: at every corner):
/// one piece per stretch (`piece` i of n, `start` and `end` naming its ends, `length_ft` its
/// share), the wire itself erased. The pieces, in order.
fn split(s: &mut Session, w: Handle, cuts: &[usize]) -> Vec<Handle> {
    let d = s.doc_mut().expect("doc");
    let e = d.model.get(w).expect("wire").clone();
    let (line, sides, r) = centreline(&e);
    let mut at: Vec<usize> = if cuts.is_empty() { (1..line.len() - 1).collect() } else { cuts.to_vec() };
    at.insert(0, 0);
    at.push(line.len() - 1);
    let n = at.len() - 1;
    let mut out = Vec::new();
    for (i, k) in at.windows(2).enumerate() {
        let part = &line[k[0]..=k[1]];
        let len: f64 = part.windows(2).map(|w| (w[1] - w[0]).len()).sum();
        let mut p = ps(&e);
        p.set("piece", Prop::new(format!("{} of {n}", i + 1), Source::computed()));
        p.set("start", Prop::new(p3(part[0]), Source::computed()));
        p.set("end", Prop::new(p3(part[part.len() - 1]), Source::computed()));
        p.set("length_ft", Prop::new(format!("{:.4}", len / 12.0), Source::computed()));
        let mut common = e.common.clone();
        common.xdata = props::write(&e.common.xdata, &p).into();
        out.push(d.add(&Space::Model, common, EntityKind::Mesh(tube(part, sides, r))).expect("add"));
    }
    d.remove_entity(w).expect("erase");
    out
}

fn point(t: &str) -> Vec3 {
    let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    Vec3::new(v[0], v[1], v[2])
}

fn to_line(p: Vec3, line: &[Vec3]) -> f64 {
    line.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let d = b - a;
            let t = if d.dot(d) > 1e-18 { ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0) } else { 0.0 };
            (p - (a + d * t)).len()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The samples (every inch along each piece) that stand in no stick (within its radius and 1/4
/// in) and in no box or fitting (its body's extent and 1/4 in).
fn outside(d: &Drawing, pieces: &[Handle]) -> Vec<String> {
    let sticks: Vec<(Vec<Vec3>, f64)> = atoms(d, "conduit").into_iter().map(|e| (centreline(e).0, centreline(e).2)).collect();
    let boxes: Vec<(Vec3, Vec3)> = d
        .model
        .iter()
        .filter(|e| !matches!(text(&ps(e), "atom").as_str(), "" | "wire" | "conduit"))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let mut lo = Vec3::new(f64::MAX, f64::MAX, f64::MAX);
            let mut hi = Vec3::new(f64::MIN, f64::MIN, f64::MIN);
            for v in &m.vertices {
                lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
                hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
            }
            Some((lo, hi))
        })
        .collect();
    let mut out = Vec::new();
    for h in pieces {
        let (line, _, _) = centreline(d.model.get(*h).expect("piece"));
        for w in line.windows(2) {
            let n = ((w[1] - w[0]).len().ceil() as usize).max(1);
            for k in 0..=n {
                let q = w[0] + (w[1] - w[0]) * (k as f64 / n as f64);
                let in_stick = sticks.iter().any(|(l, r)| to_line(q, l) <= r + 0.25);
                let in_box = boxes.iter().any(|(lo, hi)| {
                    (lo.x - 0.25..=hi.x + 0.25).contains(&q.x)
                        && (lo.y - 0.25..=hi.y + 0.25).contains(&q.y)
                        && (lo.z - 0.25..=hi.z + 0.25).contains(&q.z)
                });
                if !in_stick && !in_box {
                    out.push(format!("piece {} at {:.2},{:.2},{:.2}", h.hex(), q.x, q.y, q.z));
                }
            }
        }
    }
    out
}

/// Each piece's centreline, in order.
fn bodies(d: &Drawing, pieces: &[Handle]) -> Vec<Vec<Vec3>> {
    pieces.iter().map(|h| centreline(d.model.get(*h).expect("piece")).0).collect()
}

/// A two-receptacle room: the conductor with the most corners and its run.
fn room() -> (Session, Handle, String) {
    let s = routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0)]);
    let d = s.doc().expect("doc");
    let w = atoms(d, "wire").into_iter().filter(|w| ps(w).get("pigtail_of").is_none()).max_by_key(|w| centreline(w).0.len()).expect("a wire");
    let (h, run) = (w.handle, text(&ps(w), "run"));
    (s, h, run)
}

fn run_sticks(d: &Drawing, run: &str) -> Vec<Handle> {
    atoms(d, "conduit").into_iter().filter(|e| text(&ps(e), "run") == run).map(|e| e.handle).collect()
}

/// Pieces `pieces` after the move: each inside the raceway, on its own leg (as long as before),
/// one chain end to end, and its `start`/`end` naming where it now runs.
fn assert_followed(d: &Drawing, pieces: &[Handle], lengths: &[f64]) {
    let out = outside(d, pieces);
    assert!(out.is_empty(), "{} sample(s) of the pieces stand outside every stick and box:\n{}", out.len(), out.join("\n"));
    let now = bodies(d, pieces);
    for (k, (body, was)) in now.iter().zip(lengths).enumerate() {
        let len: f64 = body.windows(2).map(|w| (w[1] - w[0]).len()).sum();
        // Its own leg (the end pieces keep a tail in their box: the 2 in the stick moved).
        assert!(
            (len - was).abs() <= 2.05,
            "piece {} of {} runs its own leg, not the whole run: {was:.2} in -> {len:.2} in {body:?}",
            k + 1,
            pieces.len()
        );
        let p = ps(d.model.get(pieces[k]).expect("piece"));
        assert!((point(&text(&p, "start")) - body[0]).len() < 0.01, "start names where it runs: {p:?}");
        assert!((point(&text(&p, "end")) - body[body.len() - 1]).len() < 0.01, "end names where it runs: {p:?}");
        assert!(text(&p, "review").is_empty(), "{p:?}");
    }
    for (k, w) in now.windows(2).enumerate() {
        let gap = (w[0][w[0].len() - 1] - w[1][0]).len();
        assert!(gap < 0.01, "pieces {} and {} meet end to end: {gap:.3} in apart", k + 1, k + 2);
    }
}

fn lengths(d: &Drawing, pieces: &[Handle]) -> Vec<f64> {
    bodies(d, pieces).iter().map(|b| b.windows(2).map(|w| (w[1] - w[0]).len()).sum()).collect()
}

#[test]
fn a_conductor_split_into_pieces_along_a_bent_run_follows_its_stick_piece_by_piece() {
    for cuts in [vec![1, 6], vec![]] {
        let (mut s, w, run) = room();
        let pieces = split(&mut s, w, &cuts);
        let d = s.doc().expect("doc");
        let sticks = run_sticks(d, &run);
        assert_eq!(sticks.len(), 1, "the run is one bent stick: {sticks:?}");
        let was = lengths(d, &pieces);
        assert!(outside(d, &pieces).is_empty(), "as split every piece is in the raceway");
        // The stick moved 2 in off its line (its ends still in the boxes' connectors).
        s.execute("3dmove", &json!({"handles": [sticks[0].hex()], "delta": [0.0, 2.0, 0.0]})).expect("move");
        let d = s.doc().expect("doc");
        assert_followed(d, &pieces, &was);
        // Moved back: every piece back where it was split.
        s.execute("3dmove", &json!({"handles": [sticks[0].hex()], "delta": [0.0, -2.0, 0.0]})).expect("move back");
        let d = s.doc().expect("doc");
        assert_followed(d, &pieces, &was);
        for (now, was) in lengths(d, &pieces).iter().zip(&was) {
            assert!((now - was).abs() < 0.01, "{now} vs {was}");
        }
    }
}

/// The run of the most sticks (3 or more) with conductors, its sticks in order from one box to
/// the other, and its conductor of the most corners.
fn long_run(d: &Drawing) -> (String, Vec<Handle>, Handle) {
    let mut runs: Vec<(String, Vec<Handle>)> = Vec::new();
    for e in atoms(d, "conduit") {
        let r = text(&ps(e), "run");
        match runs.iter_mut().find(|x| x.0 == r) {
            Some(x) => x.1.push(e.handle),
            None => runs.push((r, vec![e.handle])),
        }
    }
    runs.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
    for (run, sticks) in runs.into_iter().filter(|x| x.1.len() >= 3) {
        let wire = atoms(d, "wire")
            .into_iter()
            .filter(|w| text(&ps(w), "run") == run && ps(w).get("pigtail_of").is_none())
            .max_by_key(|w| centreline(w).0.len());
        if let Some(w) = wire {
            // In order along the wire.
            let (line, _, _) = centreline(w);
            let along = |h: &Handle| {
                let c = centreline(d.model.get(*h).expect("stick")).0;
                let m = (c[0] + c[c.len() - 1]) * 0.5;
                let mut walked = 0.0;
                let mut best = (f64::INFINITY, 0.0);
                for seg in line.windows(2) {
                    let dd = to_line(m, seg);
                    if dd < best.0 {
                        best = (dd, walked + (m - seg[0]).len());
                    }
                    walked += (seg[1] - seg[0]).len();
                }
                best.1
            };
            let mut sticks = sticks;
            sticks.sort_by(|a, b| along(a).total_cmp(&along(b)));
            return (run, sticks, w.handle);
        }
    }
    panic!("a run of 3 sticks or more with conductors")
}

#[test]
fn pieces_across_joints_follow_the_sticks_and_never_take_the_whole_run() {
    // The run's raceway (its sticks and fittings) moved 2 in together: the joints hold, every
    // piece (across them too) follows.
    let (mut s, _, _) = room();
    let (run, _, w) = long_run(s.doc().expect("doc"));
    let pieces = split(&mut s, w, &[]);
    let d = s.doc().expect("doc");
    assert!(pieces.len() >= 3, "{run}: {} pieces", pieces.len());
    let was = lengths(d, &pieces);
    assert!(outside(d, &pieces).is_empty(), "as split every piece is in the raceway: {:?}", outside(d, &pieces));
    let raceway: Vec<String> = d
        .model
        .iter()
        .filter(|e| text(&ps(e), "run") == run && !matches!(text(&ps(e), "atom").as_str(), "" | "wire"))
        .map(|e| e.handle.hex())
        .collect();
    s.execute("3dmove", &json!({"handles": raceway, "delta": [0.0, 0.0, -2.0]})).expect("move");
    assert_followed(s.doc().expect("doc"), &pieces, &was);

    // Only the middle stick moved 2 in: its joints open. No piece is laid as the whole run: each
    // either follows a stick it stands on end to end, or is left as it was for review.
    let (mut s, _, _) = room();
    let (run, sticks, w) = long_run(s.doc().expect("doc"));
    let pieces = split(&mut s, w, &[]);
    let d = s.doc().expect("doc");
    let (was, before) = (lengths(d, &pieces), bodies(d, &pieces));
    let middle = sticks[sticks.len() / 2];
    s.execute("3dmove", &json!({"handles": [middle.hex()], "delta": [0.0, 2.0, 0.0]})).expect("move");
    let d = s.doc().expect("doc");
    let now = bodies(d, &pieces);
    let mut left = 0;
    for (k, h) in pieces.iter().enumerate() {
        let p = ps(d.model.get(*h).expect("piece"));
        let len: f64 = now[k].windows(2).map(|w| (w[1] - w[0]).len()).sum();
        assert!(len <= was[k] + 2.05, "{run}: piece {} of {} is not laid as the whole run: {:.1} in -> {len:.1} in", k + 1, pieces.len(), was[k]);
        if now[k] == before[k] {
            left += usize::from(!text(&p, "review").is_empty());
        } else {
            assert!(outside(d, &[*h]).is_empty(), "a piece laid again lies in a stick: {:?}", outside(d, &[*h]));
        }
    }
    assert!(left > 0, "a piece across an open joint is left for review");
    // Put back: the joints close, every review goes, the pieces are one chain in the raceway.
    s.execute("3dmove", &json!({"handles": [middle.hex()], "delta": [0.0, -2.0, 0.0]})).expect("move back");
    assert_followed(s.doc().expect("doc"), &pieces, &was);
}

#[test]
fn conduit_rewire_never_lays_a_piece_it_cannot_place_as_the_whole_run() {
    let (mut s, w, run) = room();
    let pieces = split(&mut s, w, &[1, 6]);
    // As split, every piece lies in its raceway: nothing to lay again.
    let out = s.execute("conduit.rewire", &json!({"run": run})).expect("rewire");
    assert_eq!(out["rewired"]["wiresRelaid"], json!(0), "{out}");
    assert_eq!(out["check"]["before"]["wiresOutside"], json!(0), "{out}");
    // The middle piece moved off the raceway by hand (left as moved), then the run rewired: the
    // piece has no leg the rewire can tell, so it stays where it was, for review.
    let mid = pieces[1];
    s.execute("3dmove", &json!({"handles": [mid.hex()], "delta": [0.0, 24.0, -24.0]})).expect("move the piece");
    let d = s.doc().expect("doc");
    let body = bodies(d, &[mid]);
    let out = s.execute("conduit.rewire", &json!({"run": run})).expect("rewire");
    assert_eq!(out["rewired"]["wiresRelaid"], json!(0), "{out}");
    let d = s.doc().expect("doc");
    assert_eq!(bodies(d, &[mid]), body, "the piece is not laid as the whole run");
    let p = ps(d.model.get(mid).expect("piece"));
    assert!(text(&p, "review").contains("no stick it can follow"), "{p:?}");
    // The other pieces are where they were split.
    assert!(outside(d, &[pieces[0], pieces[2]]).is_empty());
}

#[test]
fn no_piece_laid_again_leaves_the_raceway_whichever_stick_of_a_room_moves() {
    // Three receptacles: every conductor split at every corner, then each stick of the room in
    // turn moved 2 in (on a fresh copy of the room).
    let room3 = || {
        let mut s = routed_room(&[("receptacle", 8.0, 0.8, 18.0), ("receptacle", 12.0, 0.8, 18.0), ("receptacle", 16.0, 0.8, 18.0)]);
        let d = s.doc().expect("doc");
        let ws: Vec<Handle> = atoms(d, "wire").into_iter().filter(|w| ps(w).get("pigtail_of").is_none()).map(|w| w.handle).collect();
        let pieces: Vec<Handle> = ws.into_iter().flat_map(|w| split(&mut s, w, &[])).collect();
        (s, pieces)
    };
    let (s, pieces) = room3();
    let d = s.doc().expect("doc");
    let sticks: Vec<Handle> = atoms(d, "conduit").into_iter().map(|e| e.handle).collect();
    assert!(outside(d, &pieces).is_empty(), "as split every piece is in the raceway");
    let (mut followed, mut crossing, mut grew) = (0, 0, 0);
    for st in &sticks {
        let (mut s, pieces) = room3();
        let d = s.doc().expect("doc");
        let (before, was) = (bodies(d, &pieces), lengths(d, &pieces));
        s.execute("3dmove", &json!({"handles": [st.hex()], "delta": [0.0, 2.0, 0.0]})).expect("move");
        let d = s.doc().expect("doc");
        let now = bodies(d, &pieces);
        for (k, h) in pieces.iter().enumerate() {
            if now[k] == before[k] {
                continue;
            }
            followed += 1;
            crossing += usize::from(!outside(d, &[*h]).is_empty());
            grew += usize::from(lengths(d, &[*h])[0] > was[k] + 2.05);
        }
    }
    eprintln!(
        "{} sticks moved 2 in, {} pieces: {followed} piece(s) laid again, {crossing} of them out of the raceway, {grew} longer than their leg",
        sticks.len(),
        pieces.len()
    );
    assert!(followed > 0, "the pieces on a moved stick follow it");
    assert_eq!((crossing, grew), (0, 0), "of {followed} pieces laid again, none leaves the raceway or takes more than its own leg");
}
