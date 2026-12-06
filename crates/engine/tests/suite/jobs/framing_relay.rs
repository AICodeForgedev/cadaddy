//! A wall body edit re-lays only what the layout made for that wall (Q6978): before laying a
//! member at an opening's edge, a plate or a header line it looks at the members already standing
//! in that wall plane (on any host: a neighbour piece in line, a member placed by hand); one in the
//! slot (same kind and role within 1") is kept and none is laid beside it. It never erases or
//! moves a member it did not make, and a stud never runs through a plate or into a member over
//! it. Made-up building only.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{EntityKind, Handle, props};
use serde_json::{Value, json};

/// The pieces of the wall along y = 0 (inches): a pier, a sill-and-head piece holding a 6'-0"
/// window, a pier.
const A: (f64, f64) = (0.0, 36.0);
const B: (f64, f64) = (36.0, 108.0);
const C: (f64, f64) = (108.0, 144.0);

fn exterior() -> Value {
    json!({
        "tag": "X1", "description": "EXTERIOR WALL", "external": true, "source": "sample legend, mark X1",
        "layers": [
            {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing", "side": "side1"},
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"},
            {"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": "side2"}
        ]
    })
}

/// A framing member (a framing piece, or a beam): handle, kind, role, host, plan-and-height box.
#[derive(Clone, Debug)]
struct Member {
    h: Handle,
    kind: String,
    role: String,
    host: String,
    lo: [f64; 3],
    hi: [f64; 3],
}

impl Member {
    fn mid(&self, k: usize) -> f64 {
        (self.lo[k] + self.hi[k]) / 2.0
    }
}

fn members(s: &Session) -> Vec<Member> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| match made_as(e).as_deref() {
            Some("atom") => e.common.xdata.iter().any(|t| t.value == "trade:framing"),
            Some("beam") => true,
            _ => false,
        })
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let ps = props::read(&e.common.xdata);
            let kind = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)).unwrap_or_else(|| "beam".into());
            let text = |k: &str| ps.get(k).map(|p| p.text().trim().to_string()).unwrap_or_default();
            Some(Member { h: e.handle, kind, role: text("role"), host: text("host"), lo, hi })
        })
        .collect()
}

fn add(s: &mut Session, v: Value) -> Handle {
    let r = s.execute("element.add", &v).unwrap_or_else(|e| panic!("{v}: {e}"));
    let h = r["element"]["handle"].as_str().unwrap_or_else(|| panic!("{r}"));
    Handle::parse_hex(h).unwrap_or_else(|| panic!("{h}"))
}

/// A one-storey building with no plan: its walls are placed by hand.
fn storey() -> Session {
    let mut s = Session::new();
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
        "wall_types": [{"name": "X1", "thickness_in": 6.5, "from": "pairs", "assembly": exterior()}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

fn wall(s: &mut Session, a: f64, b: f64) -> Handle {
    add(s, json!({"family": "wall", "level": "L1", "start": [a, 0.0], "end": [b, 0.0], "type": "X1", "size_in": [6.5]}))
}

/// A stud placed by hand, `x0` its side along the wall, from `z0` to `z1`, on `host` as `role`.
fn stud(s: &mut Session, x0: f64, z0: f64, z1: f64, host: Handle, role: &str) -> Handle {
    add(
        s,
        json!({"family": "stud", "level": "L1", "at": [x0 + 0.75, 0.0], "size_in": [1.5, 5.5, z1 - z0], "bottom_ft": z0 / 12.0,
               "properties": {"host": host.hex(), "role": role}}),
    )
}

/// A member along the wall placed by hand: `family`, from `x0` to `x1`, `depth` high from `z0`.
fn along(s: &mut Session, family: &str, x0: f64, x1: f64, z0: f64, depth: f64, host: Handle, role: &str) -> Handle {
    add(
        s,
        json!({"family": family, "level": "L1", "start": [x0, 0.0], "end": [x1, 0.0], "size_in": [5.5, depth], "bottom_ft": z0 / 12.0,
               "properties": {"host": host.hex(), "role": role}}),
    )
}

fn erase(s: &mut Session, hs: &[Handle]) {
    if !hs.is_empty() {
        let v: Vec<String> = hs.iter().map(|h| h.hex()).collect();
        s.execute("erase", &json!({"handles": v})).unwrap();
    }
}

fn same_box(a: &Member, b: &Member) -> bool {
    (0..3).all(|k| (a.lo[k] - b.lo[k]).abs() < 1e-6 && (a.hi[k] - b.hi[k]).abs() < 1e-6)
}

fn show(ms: &[&Member]) -> Vec<String> {
    ms.iter()
        .map(|m| format!("{} {} {} host {} x {:.2}..{:.2} z {:.2}..{:.2}", m.h.hex(), m.kind, m.role, m.host, m.lo[0], m.hi[0], m.lo[2], m.hi[2]))
        .collect()
}

/// Q6978's case: the opening's jacks and kings on the pier beside it (here placed by hand on
/// pier A, a quarter inch off where the layout stands them), a different header than the
/// schedule's placed by hand, a second sill plate and a fire block placed by hand, and a flush
/// beam over pier C at the opening's other edge. Stretching the window's piece half an inch along
/// its line re-lays its framing: no second jack or king beside pier A's, the hand-placed members
/// all kept where they stood, no schedule header beside the hand-placed one, and the king the
/// re-lay stands at the other edge stops under the beam.
#[test]
fn a_body_edit_relays_only_its_own_members_and_fills_no_slot_twice() {
    let mut s = storey();
    let (a, b, c) = (wall(&mut s, A.0, A.1), wall(&mut s, B.0, B.1), wall(&mut s, C.0, C.1));
    add(&mut s, json!({"family": "window", "level": "L1", "at": [72.0, 0.0], "size_in": [72.0, 48.0]}));
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let built = members(&s);
    let on_b = |role: &str| -> Vec<Member> { built.iter().filter(|m| m.host == b.hex() && m.role == role).cloned().collect() };
    let (jacks, kings) = (on_b("jack"), on_b("king"));
    let header = built.iter().find(|m| m.kind == "header" && m.host == b.hex()).cloned().expect("the schedule header");
    let sill = built.iter().find(|m| m.role == "sill" && m.host == b.hex()).cloned().expect("the sill plate");
    let top = built.iter().filter(|m| m.role == "top" && m.host == b.hex()).map(|m| m.lo[2]).fold(f64::INFINITY, f64::min);
    assert!(jacks.len() == 2 && kings.len() == 2, "a jack and a king each side: {:?}", show(&built.iter().collect::<Vec<_>>()));
    // As the building was put right by hand: the jambs at A's edge on pier A, a quarter inch off;
    // none at C's edge (a beam there); a 2x10 header, a second sill plate and a fire block.
    erase(&mut s, &jacks.iter().chain(&kings).chain([&header]).map(|m| m.h).collect::<Vec<_>>());
    let mut hand: Vec<Handle> = Vec::new();
    for m in jacks.iter().chain(&kings).filter(|m| m.mid(0) < 72.0) {
        hand.push(stud(&mut s, m.lo[0] - 0.25, m.lo[2], m.hi[2], a, &m.role));
    }
    hand.push(along(&mut s, "header", header.lo[0], header.hi[0], header.lo[2], 9.25, b, ""));
    hand.push(along(&mut s, "plate", sill.lo[0], sill.hi[0], sill.hi[2], 1.5, b, "sill"));
    hand.push(along(&mut s, "blocking", 50.0, 64.0, 16.0, 1.5, b, "fire"));
    let beam_z = 100.0;
    hand.push(along(&mut s, "beam", C.0 - 4.0, C.0 + 12.0, beam_z, top - beam_z, c, ""));
    let before = members(&s);
    let kept: Vec<Member> = before.iter().filter(|m| hand.contains(&m.h)).cloned().collect();
    assert_eq!(kept.len(), hand.len(), "every hand-placed member is in the model");

    // The window's piece stretched half an inch along its line (its cut widened with it).
    s.execute("3dscale", &json!({"handles": [b.hex()], "base": [B.0, 0.0, 0.0], "factor": (B.1 - B.0 + 0.5) / (B.1 - B.0), "axis": "x"})).unwrap();
    let now = members(&s);
    let rebuilt: Vec<&Member> = now.iter().filter(|m| m.host == b.hex() && !hand.contains(&m.h)).collect();
    assert!(!rebuilt.is_empty() && rebuilt.iter().all(|m| !before.iter().any(|o| o.h == m.h)), "the piece's own framing laid again");

    // Every violation, each said (Q6978 counts them before and after).
    let mut bad: Vec<String> = Vec::new();
    // Every member placed by hand stands where it stood.
    for k in &kept {
        match now.iter().find(|m| m.h == k.h) {
            None => bad.push(format!("hand-placed member erased: {:?}", show(&[k]))),
            Some(m) if !same_box(m, k) => bad.push(format!("hand-placed member moved: {:?} now {:?}", show(&[k]), show(&[m]))),
            Some(_) => {}
        }
    }
    // No second jack or king beside pier A's.
    for k in kept.iter().filter(|m| m.role == "jack" || m.role == "king") {
        for t in now.iter().filter(|m| m.h != k.h && m.kind == "stud" && m.role == k.role && (m.mid(0) - k.mid(0)).abs() <= 1.0) {
            bad.push(format!("second {} beside {:?}: {:?}", k.role, show(&[k]), show(&[t])));
        }
    }
    // No schedule header (or a sliver of one) beside the hand-placed header.
    for h in now.iter().filter(|m| m.kind == "header" && !hand.contains(&m.h)) {
        bad.push(format!("header laid beside the hand-placed one: {:?}", show(&[h])));
    }
    // At the edge where no jambs stood, the re-lay stood its own king.
    let king_c = now.iter().filter(|m| m.role == "king" && m.mid(0) > 100.0).count();
    if king_c != 1 {
        bad.push(format!("{king_c} kings at the window's other edge (one wanted)"));
    }
    // No stud the re-lay stood runs through a plate or into a member over it.
    let caps: Vec<&Member> = now.iter().filter(|m| matches!(m.kind.as_str(), "plate" | "beam" | "header") && m.role != "bottom").collect();
    for st in now.iter().filter(|m| m.kind == "stud" && !before.iter().any(|o| o.h == m.h)) {
        let through: Vec<&Member> = caps
            .iter()
            .copied()
            .filter(|p| (0..2).all(|k| st.lo[k] < p.hi[k] - 0.05 && p.lo[k] < st.hi[k] - 0.05))
            .filter(|p| p.lo[2] > st.lo[2] + 1.0 && st.hi[2] > p.lo[2] + 0.05)
            .collect();
        if !through.is_empty() {
            bad.push(format!("stud {:?} runs into {:?}", show(&[st]), show(&through)));
        }
    }
    assert!(bad.is_empty(), "{} violation(s) after the body edit:\n{}", bad.len(), bad.join("\n"));
}

/// A member placed by hand over a door stays where it is when the wall's far end is pulled back:
/// an opening's edge is no end of the wall (Q6978: a door header slid 47" along its wall, its
/// cripples stacked on one spot). The stud at the end pulled back goes with it (Q6839).
#[test]
fn members_over_an_opening_stay_when_the_wall_end_moves() {
    let mut s = storey();
    let w = wall(&mut s, 0.0, 144.0);
    add(&mut s, json!({"family": "door", "level": "L1", "at": [60.0, 0.0], "size_in": [36.0, 84.0], "host": w.hex()}));
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let built = members(&s);
    let header = built.iter().find(|m| m.kind == "header").cloned().expect("the door's header");
    let (z0, z1) = (header.hi[2], built.iter().filter(|m| m.role == "top").map(|m| m.lo[2]).fold(f64::INFINITY, f64::min));
    // The header put in by hand, cripples over it at its ends and middle, a stud at the far end.
    erase(&mut s, &[header.h]);
    let mut over = vec![along(&mut s, "header", header.lo[0], header.hi[0], header.lo[2], header.hi[2] - header.lo[2], w, "")];
    for x in [header.lo[0], (header.lo[0] + header.hi[0]) / 2.0 - 0.75, header.hi[0] - 1.5] {
        over.push(stud(&mut s, x, z0, z1, w, "cripple"));
    }
    let end = stud(&mut s, 142.5, 1.5, z1, w, "");
    let before = members(&s);
    let (lo, hi) = (
        before.iter().filter(|m| m.kind == "stud").map(|m| m.lo[0]).fold(f64::INFINITY, f64::min),
        before.iter().filter(|m| m.kind == "stud").map(|m| m.hi[0]).fold(f64::NEG_INFINITY, f64::max),
    );
    assert!(lo < 1.0 && hi > 143.0, "studs at both ends");

    // Its far end pulled back a foot.
    s.execute("3dscale", &json!({"handles": [w.hex()], "base": [0.0, 0.0, 0.0], "factor": 132.0 / 144.0, "axis": "x"})).unwrap();
    let now = members(&s);
    for h in &over {
        let (Some(a), Some(b)) = (before.iter().find(|m| m.h == *h), now.iter().find(|m| m.h == *h)) else { panic!("{h:?} kept") };
        assert!(same_box(a, b), "over the door, {:?} stays: now {:?}", show(&[a]), show(&[b]));
    }
    let e = now.iter().find(|m| m.h == end).expect("the end stud kept");
    assert!((e.hi[0] - 132.0).abs() < 1e-6, "the end stud went with the end: {:?}", show(&[e]));
}
