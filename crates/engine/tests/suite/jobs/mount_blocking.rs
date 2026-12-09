//! Q6937: what hangs on a framed wall (a grab bar, a towel bar, a tissue holder, a shower rod)
//! gets 2x blocking between the studs behind it, the way a typical-details note asks for it
//! (`2X BLOCKING AT GRAB BARS AND TOILET ACCESSORIES`) and the code and the trade lay it anyway:
//! from the stud at or before the piece's start to the one at or after its end, across its
//! mounting height, on the wall it hangs on. Before: studs, plates and board only.
//! A made-up storey of 2x4 walls; its guest bath west of a partition: a water closet and a
//! lavatory on the south wall, a tub along the north wall from the west wall.

use cadaddy_engine::Session;
use cadaddy_engine::doc::EntityKind;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn fixture(n: usize, mark: &str, at: [f64; 2], what: &str) -> Value {
    json!({
        "id": format!("device:L1:{:.1},{:.1}:{mark}-{n}", at[0], at[1]),
        "kind": "plumbing_fixture", "level": "L1", "at_ft": at,
        "fields": {
            "type": {"value": mark, "source": "plan"},
            "sheet": {"value": "X-1", "source": "plan"},
            "symbol": {"value": format!("{:X}", 0x900 + n), "source": "plan"},
            "device_type": {"value": format!("{} {mark}", what.to_ascii_lowercase()), "source": "plan"},
            "fixture": {"value": what, "source": "schedule"},
        }
    })
}

const NOTE: &str = "7. 2X BLOCKING AT GRAB BARS AND TOILET ACCESSORIES, TYPICAL";

/// The exterior walls' thickness, half the partition's, the partition's centre (inches).
const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;
const PART_X: f64 = 112.0;

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

/// A 30' x 20' storey of 2x4 walls, a 2x4 partition crossing it at 9'-4": the bath is the room
/// west of it (its inner faces at x 7.25 and 109.56, y 7.25 and 232.75).
fn built(note: bool) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    let (w, h) = (360.0, 240.0);
    let tee = (PART_X - HALF, PART_X + HALF);
    let face = |s: &mut Session, y: f64, x0: f64, x1: f64, gap: Option<(f64, f64)>| match gap {
        Some((a, b)) => {
            line(s, [x0, y], [a, y]);
            line(s, [b, y], [x1, y]);
        }
        None => line(s, [x0, y], [x1, y]),
    };
    face(&mut s, 0.0, 0.0, w, None);
    face(&mut s, T, T, w - T, Some(tee));
    face(&mut s, h, 0.0, w, None);
    face(&mut s, h - T, T, w - T, Some(tee));
    for (x, y0, y1) in [(0.0, 0.0, h), (w, 0.0, h), (T, T, h - T), (w - T, T, h - T)] {
        line(&mut s, [x, y0], [x, y1]);
    }
    for dx in [-HALF, HALF] {
        line(&mut s, [PART_X + dx, T], [PART_X + dx, h - T]);
    }
    layer(&mut s, "A-ROOM-NAME");
    for (x, n) in [(56.0, "101"), (236.0, "102")] {
        s.execute("text", &json!({"at": [x, 120.0], "text": n, "height": 6.0})).unwrap();
    }
    let board = |side: &str| json!({"material": "1/2\" gypsum board", "thickness_in": 0.5, "category": "board", "side": side});
    let asm = |tag: &str| {
        json!({"tag": tag, "description": "PARTITION", "external": false, "source": format!("sample legend, mark {tag}"),
               "layers": [board("side1"), {"material": "2x4 wood studs @ 16\" o.c.", "thickness_in": 3.5, "category": "framing", "side": "core"}, board("side2")]})
    };
    let mut spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100.0, -100.0, 600.0, 500.0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [
            {"name": "X1", "thickness_in": 7.25, "from": "pairs", "assembly": asm("X1")},
            {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": asm("P1")}
        ],
        "walls": [{"level": "1", "a": [PART_X, T], "b": [PART_X, h - T], "wall_type": "P1"}],
        "rooms": [{"name": "KING", "number": "101", "level": "1"}, {"name": "LOUNGE", "number": "102", "level": "1"}],
        "unit_instances": [{"number": "101", "level": "1", "type": "KING-A"}],
        "tags": [
            fixture(1, "PX-1", [2.0, 1.75], "WATER CLOSET, FLOOR MOUNTED"),
            fixture(2, "PX-2", [6.5, 1.35], "LAVATORY, WALL HUNG"),
            fixture(3, "PX-3", [3.2, 18.15], "BATHTUB 60X30"),
        ],
    });
    if note {
        spec["trades"] = json!({"blocking_notes": {"notes": [{"sheet": "X-0", "note": NOTE, "classes": ["grab bar", "toilet accessory"]}]}});
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    let dir = std::env::temp_dir().join(format!("cadaddy-mountblk-{}-{:?}-{note}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body = "--- page 1 of 3 ---\nTA-1:  AB10   QTY-1\nTissue Holder\n--- page 2 of 3 ---\nTA-2:  CD20   QTY-1\n24\" Towel bar\n--- page 3 of 3 ---\nTA-4:  GB42   QTY-1\n42\" Stainless Steel Grab Bar\n";
    std::fs::write(dir.join("Sample Guest Bath Accessories.txt"), body).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).expect("docs");
    let _ = std::fs::remove_dir_all(&dir);
    s.execute("bim.atoms.build", &json!({"trades": ["specialties", "framing"]})).expect("atoms");
    s
}

/// A trade piece: its properties and its body's box (lo, hi), inches.
struct Atom {
    kind: String,
    item: String,
    props: cadaddy_doc::props::Props,
    lo: [f64; 3],
    hi: [f64; 3],
}

fn atoms(s: &Session, kind: &str) -> Vec<Atom> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}")))
        .map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { panic!("a piece is a mesh") };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[i] = lo[i].min(c);
                    hi[i] = hi[i].max(c);
                }
            }
            let props = cadaddy_doc::props::read(&e.common.xdata);
            let item = props.get("item").map(|p| p.text()).unwrap_or_default();
            Atom { kind: kind.to_string(), item, props, lo, hi }
        })
        .collect()
}

fn prop(a: &Atom, k: &str) -> String {
    a.props.get(k).map(|p| p.text()).unwrap_or_default()
}

/// The mount blocking behind an accessory: the blocking pieces laid behind its item.
fn behind<'a>(blocking: &'a [Atom], item: &str) -> Vec<&'a Atom> {
    blocking.iter().filter(|b| prop(b, "role") == "mount blocking" && prop(b, "behind_item") == item).collect()
}

/// Every accessory's blocking covers it: along the wall its pieces run past both its ends (to
/// the studs round it), each one's band takes its height, inside the wall it hangs on.
fn covers(acc: &Atom, blk: &[&Atom]) -> Result<(), String> {
    if blk.is_empty() {
        return Err(format!("no blocking behind {}", acc.item));
    }
    // Along x or along y: the accessory's long side.
    let ax = if acc.hi[0] - acc.lo[0] >= acc.hi[1] - acc.lo[1] { 0 } else { 1 };
    let lo = blk.iter().map(|b| b.lo[ax]).fold(f64::INFINITY, f64::min);
    let hi = blk.iter().map(|b| b.hi[ax]).fold(f64::NEG_INFINITY, f64::max);
    if lo > acc.lo[ax] + 1e-6 || hi < acc.hi[ax] - 1e-6 {
        return Err(format!("{}: blocking {lo}–{hi} short of {}–{}", acc.item, acc.lo[ax], acc.hi[ax]));
    }
    for b in blk {
        if b.lo[2] > acc.lo[2] + 1e-6 || b.hi[2] < acc.hi[2] - 1e-6 {
            return Err(format!("{}: a row {}–{} misses its height {}–{}", acc.item, b.lo[2], b.hi[2], acc.lo[2], acc.hi[2]));
        }
        // Inside a wall of the bath (across x: the west wall or the partition; across y: the
        // south or the north wall).
        let across = 1 - ax;
        let walls: [(f64, f64); 2] = if across == 0 { [(0.0, T), (PART_X - HALF, PART_X + HALF)] } else { [(0.0, T), (240.0 - T, 240.0)] };
        let inside = |v: f64| walls.iter().any(|(a, z)| (a - 0.01..=z + 0.01).contains(&v));
        if !(inside(b.lo[across]) && inside(b.hi[across])) {
            return Err(format!("{}: a row outside the wall it hangs on: {:?} {:?}", acc.item, b.lo, b.hi));
        }
    }
    Ok(())
}

#[test]
fn what_hangs_on_a_framed_wall_gets_blocking_between_the_studs() {
    let s = built(true);
    let accs = atoms(&s, "accessory");
    let blocking = atoms(&s, "blocking");
    let studs = atoms(&s, "stud");
    assert!(!studs.is_empty(), "the walls are framed");
    let one = |tag: &str| {
        let v: Vec<&Atom> = accs.iter().filter(|a| a.item.contains(tag)).collect();
        assert_eq!(v.len(), 1, "one {tag}: {:?}", accs.iter().map(|a| &a.item).collect::<Vec<_>>());
        v[0]
    };
    for tag in ["TA-1", "TA-2", "TA-4"] {
        let acc = one(tag);
        let blk = behind(&blocking, &acc.item);
        covers(acc, &blk).unwrap();
        for b in &blk {
            assert_eq!(b.kind, "blocking");
            assert_eq!(b.item, "2x4 blocking", "the wall's own lumber");
            // Laid from the note that asks for it, which it cites.
            assert!(b.props.get("item").is_some_and(|p| p.source.doc.as_deref().is_some_and(|d| d.contains("GRAB BARS"))), "{tag}: {:?}", b.props);
        }
    }
    // The grab bar's: the kind it is behind, one piece a stud bay.
    let gb = behind(&blocking, &one("TA-4").item);
    assert!(gb.iter().all(|b| prop(b, "behind") == "grab bar"));
    assert!(gb.len() >= 3, "a 42\" bar spans three bays or more of 16\" studs: {}", gb.len());
    // Its pieces are cut between the studs: none runs through a stud.
    for b in &gb {
        let ax = if b.hi[0] - b.lo[0] >= b.hi[1] - b.lo[1] { 0 } else { 1 };
        for st in studs.iter().filter(|st| st.lo[1 - ax] < b.hi[1 - ax] && st.hi[1 - ax] > b.lo[1 - ax]) {
            let overlap = b.hi[ax].min(st.hi[ax]) - b.lo[ax].max(st.lo[ax]);
            assert!(overlap <= 1e-6 || st.hi[2] < b.lo[2] || st.lo[2] > b.hi[2], "blocking through a stud: {:?} {:?}", b.lo, st.lo);
        }
    }
    // The framing alone laid again (the accessories read from the model) lays the same.
    let mut s = s;
    let n = blocking.iter().filter(|b| prop(b, "role") == "mount blocking").count();
    s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).expect("framing again");
    let again = atoms(&s, "blocking").into_iter().filter(|b| prop(b, "role") == "mount blocking").count();
    assert_eq!(again, n);
}

#[test]
fn with_no_note_the_code_and_trade_still_block_and_say_so() {
    let s = built(false);
    let accs = atoms(&s, "accessory");
    let blocking = atoms(&s, "blocking");
    let Some(gb) = accs.iter().find(|a| a.item.contains("TA-4")) else { panic!("the grab bar") };
    let blk = behind(&blocking, &gb.item);
    covers(gb, &blk).unwrap();
    // The rule's reason (the code's 250 lbf), not a note's.
    assert!(blk.iter().all(|b| b.props.get("item").is_some_and(|p| p.source.doc.as_deref().is_some_and(|d| d.contains("609.8")))));
}
