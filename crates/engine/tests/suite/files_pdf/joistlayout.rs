//! Q6688: a floor is framed as its framing layout draws it. The made-up building: two storeys,
//! 120' x 60', a 6' corridor down the long axis and bearing partitions every 12.5' across the
//! short axis. The engineered-lumber layout of the upper floor (a submittal PDF, drawn turned a
//! quarter on its sheet at 1/8" = 1'-0") draws the joists spanning the short way between the
//! partitions at 24" o.c. in the I-joist's colour, rim boards on the partition lines, three 3-ply
//! LVL flush beams across the corridor, two columns under them and a row of blocking panels, with
//! its material table. Each drawn member is built as itself; before, every joist ran the 60' way
//! across the floor box and none of the beams, rims, blocking or columns was built. With only a
//! text joist document (no layout), the rule spans the joists the short way between the bearing
//! partitions, never across the corridor walls the long way.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::doc::{Common, Drawing, EntityKind, Hatch, HatchLoop, Space, Text};
use cadaddy_engine::geom::{PolyVertex, Vec2};
use serde_json::{Value, json};
use std::path::PathBuf;

fn real_pdf_reader() {
    cadaddy_engine::cmd::file::set_io(cadaddy_engine::cmd::file::IoHooks {
        read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: Some(cadaddy_io::pdf_read::read_json),
        read_dwf: None,
        write_dwfx: None,
    });
}

fn folder(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("cadaddy_joistlayout_{tag}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

// ─── The building (drawing inches) ─────────────────────────────────────────

/// 120' x 60'; the corridor walls' centrelines 27' and 33' from the south wall; partitions every
/// 12.5' (the last bay 7.5').
const LEN_FT: f64 = 120.0;
const WID_FT: f64 = 60.0;
const CORRIDOR_FT: [f64; 2] = [27.0, 33.0];
const BAY_FT: f64 = 12.5;
const T: f64 = 7.25;
const C: f64 = 5.5;

fn partitions() -> Vec<f64> {
    (1..).map(|i| i as f64 * BAY_FT).take_while(|x| *x < LEN_FT - 1.0).collect()
}

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// One storey at `ox`: exterior walls, the corridor's two walls, and the partitions across from
/// each outside wall to the corridor.
fn storey(s: &mut Session, ox: f64) {
    let (len, wid) = (LEN_FT * 12.0, WID_FT * 12.0);
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + len, wid]);
    rect(s, [ox + T, T], [ox + len - T, wid - T]);
    for y in CORRIDOR_FT.map(|v| v * 12.0) {
        for dy in [-C / 2.0, C / 2.0] {
            line(s, [ox + T, y + dy], [ox + len - T, y + dy]);
        }
    }
    let (c0, c1) = (CORRIDOR_FT[0] * 12.0 - C / 2.0, CORRIDOR_FT[1] * 12.0 + C / 2.0);
    for x in partitions().into_iter().map(|v| ox + v * 12.0) {
        for dx in [-C / 2.0, C / 2.0] {
            line(s, [x + dx, T], [x + dx, c0]);
            line(s, [x + dx, c1], [x + dx, wid - T]);
        }
    }
}

fn building() -> Session {
    building_with(None)
}

/// The building, with `stair` (a building spec stair) on its lower storey when given.
fn building_with(stair: Option<Value>) -> Session {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for (i, name) in ["1", "2"].iter().enumerate() {
        let ox = i as f64 * 2000.0;
        storey(&mut s, ox);
        levels.push(
            json!({"name": name, "elevation_ft": i as f64 * 10.0, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 1600.0, 900]}),
        );
    }
    let mut spec = json!({
        "version": 1, "units_per_foot": 12, "stack": true, "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}],
    });
    if let Some(st) = stair {
        spec["stairs"] = json!([st]);
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

// ─── The layout sheet (paper inches) ───────────────────────────────────────

/// 1/8" = 1'-0", the building turned a quarter on the sheet: building (x, y) feet → paper.
const K: f64 = 0.125;
fn paper(p: [f64; 2]) -> [f64; 2] {
    [16.0 - p[1] * K, 3.0 + p[0] * K]
}

fn add(d: &mut Drawing, colour: u8, kind: EntityKind) {
    let c = Common { color: cadaddy_engine::doc::color::Color::Index(colour), ..Common::default() };
    d.add(&Space::Model, c, kind).expect("add");
}

fn text(d: &mut Drawing, at: [f64; 2], t: &str, h: f64, rotation: f64) {
    add(
        d,
        7,
        EntityKind::Text(Text {
            insert: cadaddy_engine::geom::Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: h,
            value: t.into(),
            rotation,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        }),
    );
}

/// A filled bar from building `a` to `b` (feet), `w_in` inches wide, in `colour`.
fn member(d: &mut Drawing, colour: u8, a: [f64; 2], b: [f64; 2], w_in: f64) {
    bar(d, colour, paper(a), paper(b), w_in / 12.0 * K);
}

/// A filled bar on the sheet from `a` to `b`, `w` wide (paper inches).
fn bar(d: &mut Drawing, colour: u8, a: [f64; 2], b: [f64; 2], w: f64) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
    let pts = [[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]];
    let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
    let h = Hatch {
        pattern: "SOLID".into(),
        solid: true,
        loops: vec![HatchLoop { vertices, outer: true, sources: Vec::new(), curves: Vec::new() }],
        scale: 1.0,
        angle: 0.0,
        associative: false,
        style: 0,
        elevation: 0.0,
        gradient: None,
        origin: Vec2::ZERO,
        background: None,
        pattern_lines: Vec::new(),
    };
    add(d, colour, EntityKind::Hatch(Box::new(h)));
}

/// What the layout draws.
#[derive(Default)]
struct Drawn {
    joists: usize,
    rims: usize,
    beams: usize,
    blocking: usize,
    columns: usize,
}

const JOIST: u8 = 3;
const RIM: u8 = 30;
const LVL: u8 = 6;
const COLUMN: u8 = 250;

/// The upper floor's layout as a PDF.
fn layout_pdf() -> (Vec<u8>, Drawn) {
    layout_pdf_with(false)
}

/// A colour the layout draws the members it leaves to others in.
const OTHERS: u8 = 1;
/// The colours of the stair's stringers and its landing's framing (Q6864).
const STRINGER: u8 = 4;
const LANDING: u8 = 5;
const POST: u8 = 2;

/// The upper floor's layout as a PDF; with `by_others`, also two 2-ply 2x12 ledgers along the
/// south corridor wall in another colour, labelled as by others (Q6742).
fn layout_pdf_with(by_others: bool) -> (Vec<u8>, Drawn) {
    layout_pdf_opts(by_others, false)
}

/// The upper floor's layout as a PDF; with `stair`, the second bay's south joists leave the
/// stair's well open and the layout draws the stair's framing in it (Q6864): three stringers
/// along each flight of [`STAIR`] and its landing's rims and joists.
fn layout_pdf_opts(by_others: bool, stair: bool) -> (Vec<u8>, Drawn) {
    let mut d = Drawing::new_imperial();
    let mut n = Drawn::default();
    let h = 0.045;
    let quarter = std::f64::consts::FRAC_PI_2;
    // Joists: in each bay, each side of the corridor, at 24" o.c., from partition to partition
    // (the exterior wall at the ends), 0.05' short of each line.
    let mut lines = vec![0.0];
    lines.extend(partitions());
    lines.push(LEN_FT);
    let sides = [(1.0, CORRIDOR_FT[0]), (CORRIDOR_FT[1] + 1.0, WID_FT)];
    for w in lines.windows(2) {
        for (y0, y1) in sides {
            let mut y = y0;
            while y < y1 - 0.5 {
                let well = stair && w[0] > 12.0 && w[0] < 13.0 && y0 < 2.0 && (4.0..=16.5).contains(&y);
                if !well {
                    member(&mut d, JOIST, [w[0] + 0.05, y], [w[1] - 0.05, y], 2.5);
                    n.joists += 1;
                }
                y += 2.0;
            }
            // Its label in the bay, turned with the sheet.
            let at = paper([(w[0] + w[1]) / 2.0, y0 + 1.0]);
            text(&mut d, at, &format!("JA1- {} @ 24\"", ((y1 - y0) / 2.0).ceil()), h, quarter);
        }
    }
    // Rim boards on the partition lines, each side.
    for x in partitions() {
        for (y0, y1) in [(0.0, CORRIDOR_FT[0]), (CORRIDOR_FT[1], WID_FT)] {
            member(&mut d, RIM, [x, y0], [x, y1], 1.75);
            n.rims += 1;
        }
        let at = paper([x + 0.3, 10.0]);
        text(&mut d, at, "RB1", h, quarter);
    }
    // Three 3-ply LVL flush beams across the corridor, a column under each end of the middle one.
    for (i, x) in [31.25, 56.25, 81.25].iter().enumerate() {
        member(&mut d, LVL, [*x, CORRIDOR_FT[0] + 0.25], [*x, CORRIDOR_FT[1] - 0.25], 5.25);
        n.beams += 1;
        text(&mut d, paper([*x + 0.5, 30.0]), &format!("BM{}", i + 1), h, 0.0);
    }
    for y in CORRIDOR_FT {
        member(&mut d, COLUMN, [56.25 - 0.22, y], [56.25 + 0.22, y], 5.25);
        n.columns += 1;
    }
    text(&mut d, paper([56.85, CORRIDOR_FT[0] - 0.4]), "PC1", h, 0.0);
    // Blocking panels between the first bay's south joists, at mid-span.
    let mut y = 1.0;
    while y + 2.0 < CORRIDOR_FT[0] - 0.5 {
        member(&mut d, JOIST, [6.25, y + 0.15], [6.25, y + 1.85], 2.5);
        n.blocking += 1;
        y += 2.0;
    }
    text(&mut d, paper([6.6, 6.2]), "BK1", h, quarter);
    if by_others {
        for (x0, x1) in [(0.3, 12.2), (12.8, 24.7)] {
            member(&mut d, OTHERS, [x0, CORRIDOR_FT[0] - 0.2], [x1, CORRIDOR_FT[0] - 0.2], 3.0);
        }
        text(&mut d, paper([4.0, CORRIDOR_FT[0] + 0.1]), "(2) 2X12 BY OTHERS", h, quarter);
    }
    if stair {
        let ft = |v: f64| v / 12.0;
        for x in [183.5, 204.0, 224.5, 231.5, 252.0, 272.5] {
            member(&mut d, STRINGER, [ft(x), ft(60.0)], [ft(x), ft(148.0)], 1.75);
        }
        for x in [214.0, 262.0] {
            text(&mut d, paper([ft(x), ft(100.0)]), "ST1", h, quarter);
        }
        for y in [149.0, 191.0] {
            member(&mut d, LANDING, [ft(182.0), ft(y)], [ft(274.0), ft(y)], 1.75);
        }
        for x in [194.0, 218.0, 242.0, 266.0] {
            member(&mut d, LANDING, [ft(x), ft(150.5)], [ft(x), ft(189.5)], 1.75);
        }
        text(&mut d, paper([ft(230.0), ft(176.0)]), "LF1", h, quarter);
        // A post under the landing's outer rim.
        member(&mut d, POST, [ft(228.0 - 1.75), ft(191.0)], [ft(228.0 + 1.75), ft(191.0)], 3.5);
        text(&mut d, paper([ft(228.0), ft(196.0)]), "PC2", h, 0.0);
    }
    // Heading, scale note and material table.
    text(&mut d, [1.0, 20.5], "2ND FLOOR FRAMING", 0.27, 0.0);
    text(&mut d, [18.5, 20.5], "Scale 1/8 inch : 1 ft.", 0.09, 0.0);
    let mut rows: Vec<(&str, Vec<[String; 7]>)> = vec![
        ("Floor I-Joists", vec![["JA1".into(), "XJ 40".into(), "2.5".into(), "16".into(), String::new(), n.joists.to_string(), "14-0-0".into()]]),
        (
            "LVL Beams",
            (1..=3).map(|i| [format!("BM{i}"), "1.75 LVL".into(), "1.75".into(), "16".into(), "3".into(), "3".into(), "8-0-0".into()]).collect(),
        ),
        ("Blocking", vec![["BK1".into(), "XJ 40".into(), "2.5".into(), "16".into(), String::new(), "Varies".into(), "40-0-0".into()]]),
        (
            "Rim Board",
            vec![["RB1".into(), "1.75 LVL RIM".into(), "1.75".into(), "16".into(), String::new(), (n.rims * 2).to_string(), "16-0-0".into()]],
        ),
        ("Column", vec![["PC1".into(), "GLULAM COLUMN".into(), "5.25".into(), "5.25".into(), String::new(), "2".into(), "9-0-0".into()]]),
    ];
    if stair {
        rows.push((
            "LSL Stair Stringers",
            vec![["ST1".into(), "1.75 LSL".into(), "1.75".into(), "11.875".into(), String::new(), "6".into(), "10-0-0".into()]],
        ));
        rows.push((
            "LVL Landing Framing",
            vec![["LF1".into(), "1.75 LVL".into(), "1.75".into(), "9.5".into(), String::new(), "6".into(), "8-0-0".into()]],
        ));
        rows.push(("Landing Column", vec![["PC2".into(), "PSL POST".into(), "3.5".into(), "3.5".into(), String::new(), "1".into(), "6-0-0".into()]]));
    }
    let cols = [0.0, 0.5, 2.6, 3.3, 4.0, 4.6, 5.3];
    let heads = ["Label", "Description", "Width", "Depth", "Plies", "Pcs", "Length"];
    let mut y = 19.5;
    for (heading, rs) in &rows {
        text(&mut d, [26.0, y], heading, 0.08, 0.0);
        y -= 0.13;
        for (c, hd) in cols.iter().zip(heads) {
            text(&mut d, [26.0 + c, y], hd, 0.075, 0.0);
        }
        for r in rs {
            y -= 0.13;
            for (c, v) in cols.iter().zip(r.iter()) {
                if !v.is_empty() {
                    text(&mut d, [26.02 + c, y], v, 0.067, 0.0);
                }
            }
        }
        y -= 0.4;
    }
    let opts = json!({"layers": false, "fit": false, "center": false, "scale": 1.0, "width": 2592, "height": 1728, "lineweights": true});
    (cadaddy_io::pdf::plot(&d, &Space::Model, &opts).expect("plot"), n)
}

// ─── What was built ────────────────────────────────────────────────────────

fn count(s: &mut Session, kind: &str, level: &str) -> f64 {
    s.execute("bim.count", &json!({"trade": "framing", "kind": kind, "level": level})).unwrap()["count"].as_f64().unwrap_or(0.0)
}

/// The level's joists' plan boxes (drawing units).
fn joist_boxes(s: &Session, level: &str) -> Vec<([f64; 2], [f64; 2])> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:joist"))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for v in &m.vertices {
                lo = [lo[0].min(v.x), lo[1].min(v.y)];
                hi = [hi[0].max(v.x), hi[1].max(v.y)];
            }
            lo[0].is_finite().then_some((lo, hi))
        })
        .collect()
}

fn props_of(s: &mut Session, kind: &str) -> String {
    let h = {
        let d = s.doc().unwrap();
        d.model.iter().find(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}"))).map(|e| e.handle.hex()).unwrap()
    };
    s.execute("bim.props.get", &json!({"handle": h})).unwrap()["elements"][0].to_string()
}

/// The first `kind` piece's tags (its provenance and basis), joined.
fn tags_of(s: &Session, kind: &str) -> String {
    let d = s.doc().unwrap();
    let e = d.model.iter().find(|e| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{kind}"))).unwrap();
    e.common.xdata.iter().map(|t| t.value.clone()).collect::<Vec<_>>().join(" | ")
}

#[test]
fn each_member_the_layout_draws_is_built_as_itself_on_its_floor() {
    let _g = serial();
    real_pdf_reader();
    let mut s = building();
    let dir = folder("drawn");
    let (pdf, n) = layout_pdf();
    std::fs::write(dir.join("Submittal 061750-1 Sample I-Joist Layout.pdf"), pdf).unwrap();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let file = &r["files"][0];
    assert_eq!(file["layouts"].as_array().map(Vec::len), Some(1), "one layout page read: {r}");
    assert_eq!(file["layouts"][0]["levels"], json!(["2"]), "{r}");
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(notes.contains("framed as its framing layout draws it"), "{notes}");
    // Every drawn joist, and the corridor the layout leaves out framed across (Q6742).
    let corridor = across_corridor(&s, "2").len();
    assert!(corridor > 0, "{notes}");
    assert_eq!(count(&mut s, "joist", "2"), (n.joists + corridor) as f64, "every drawn joist: {notes}");
    assert_eq!(count(&mut s, "beam", "2"), n.beams as f64, "{notes}");
    assert_eq!(count(&mut s, "blocking", "2"), n.blocking as f64, "{notes}");
    assert_eq!(count(&mut s, "column", "2"), n.columns as f64, "{notes}");
    // Each 27' rim run cut to its 16' stock: two pieces a run.
    assert_eq!(count(&mut s, "rim", "2"), 2.0 * n.rims as f64, "{notes}");
    assert!(notes.contains("RB1 36/36") && notes.contains("JA1 260/260"), "the counts checked against the table: {notes}");
    // The joists run the long way (between the partitions), none across the floor box, each
    // ending on a partition or an outside wall; the corridor's members (Q6742) aside.
    let boxes: Vec<([f64; 2], [f64; 2])> = joist_boxes(&s, "2").into_iter().filter(|(lo, hi)| hi[0] - lo[0] > hi[1] - lo[1]).collect();
    assert_eq!(boxes.len(), n.joists, "{notes}");
    assert!(boxes.iter().all(|(lo, hi)| hi[0] - lo[0] > hi[1] - lo[1]), "every joist runs along x");
    assert!(boxes.iter().all(|(lo, hi)| (hi[0] - lo[0]) / 12.0 <= BAY_FT + 0.1), "no joist longer than a bay");
    let walls: Vec<f64> = std::iter::once(0.0).chain(partitions()).chain(std::iter::once(LEN_FT)).map(|x| x * 12.0).collect();
    // The building's west face: the first joist starts 0.05' (0.6") past it.
    let x0 = boxes.iter().map(|b| b.0[0]).fold(f64::INFINITY, f64::min) - 0.6;
    let landed = boxes.iter().filter(|(lo, hi)| [lo[0], hi[0]].iter().all(|e| walls.iter().any(|w| (e - x0 - w).abs() <= 9.0))).count();
    let mut xs: Vec<f64> = boxes.iter().flat_map(|(lo, hi)| [lo[0] - x0, hi[0] - x0]).map(|v| (v * 10.0).round() / 10.0).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    assert!(landed * 10 >= boxes.len() * 9, "the joists' ends on the bearing lines: {landed} of {}: ends at {xs:?}; {notes}", boxes.len());
    // Laid on by its walls: the sheet's quarter turn undone (not the mirror-like half turn that
    // also puts most ends on the partitions, slid a bay's difference).
    assert!(notes.contains("turned 270°"), "{notes}");
    // A member's source is the layout, its label and depth the table's; drawn, not inferred.
    let p = props_of(&mut s, "beam");
    assert!(p.contains("Sample I-Joist Layout") && p.contains("BM") && p.contains("16"), "{p}");
    assert!(!tags_of(&s, "beam").contains("status:inferred"), "a drawn member is drawn: {p}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_no_layout_the_rule_spans_the_joists_the_short_way_between_the_bearing_partitions() {
    let _g = serial();
    real_pdf_reader();
    let mut s = building();
    let dir = folder("rule");
    std::fs::write(dir.join("Sample Floor Joist Submittal.txt"), "--- page 1 of 1 ---\nI-JOISTS 16\" @ 24\" O.C.\n").unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let b: Value = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let boxes = joist_boxes(&s, "2");
    assert!(!boxes.is_empty(), "{b}");
    assert!(boxes.iter().all(|(lo, hi)| hi[0] - lo[0] > hi[1] - lo[1]), "the joists run between the partitions, not across the 60' box: {b}");
    assert!(boxes.iter().all(|(lo, hi)| (hi[0] - lo[0]) / 12.0 <= BAY_FT + 0.5), "cut at each partition: {b}");
    let t = tags_of(&s, "joist");
    assert!(t.contains("status:inferred") && t.contains("S-FLOOR-JOIST-BEARING"), "a rule joist says so: {t}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── Q6740: a layout registered by the structure it bears on ─────────────────
//
// A made-up two-storey box, 90' x 40', bearing walls every 15' across the long axis and a
// masonry stair tower (12' x 7') standing out of the north wall, which the floor's outline takes
// in but the framing layout does not frame. The upper floor's layout (another scale, not turned,
// its own origin, with a title block and grid bubbles of its own) draws I-joists at 16" o.c.
// spanning 15' between the bearing lines, rim boards on every bearing line and on the two end
// walls. Centred by its extents, the layout sat half the tower's depth north of the walls it
// bears on; laid on by its rim boards and member ends over the walls, each joist is on its drawn
// line.

const TL_FT: f64 = 90.0;
const TW_FT: f64 = 40.0;
const TBAY_FT: f64 = 15.0;
const TOWER_FT: [f64; 2] = [38.0, 50.0];
const TOWER_DEEP_FT: f64 = 7.0;
/// 3/16" = 1'-0", not turned, its own origin on the sheet.
const TK: f64 = 0.1875;
const TOX: f64 = 2000.0;

fn tpaper(p: [f64; 2]) -> [f64; 2] {
    [2.5 + p[0] * TK, 3.0 + p[1] * TK]
}

fn sheet_line(d: &mut Drawing, a: [f64; 2], b: [f64; 2]) {
    let v = |p: [f64; 2]| cadaddy_engine::geom::Vec3::new(p[0], p[1], 0.0);
    add(d, 7, EntityKind::Line(cadaddy_engine::doc::Line { a: v(a), b: v(b) }));
}

/// One storey at `ox`: the box with its tower, and the bearing walls across it.
fn tower_storey(s: &mut Session, ox: f64) {
    let (len, wid, deep) = (TL_FT * 12.0, TW_FT * 12.0, TOWER_DEEP_FT * 12.0);
    let (t0, t1) = (ox + TOWER_FT[0] * 12.0, ox + TOWER_FT[1] * 12.0);
    layer(s, "A-WALL");
    let outer = json!([[ox, 0.0], [ox + len, 0.0], [ox + len, wid], [t1, wid], [t1, wid + deep], [t0, wid + deep], [t0, wid], [ox, wid]]);
    s.execute("pline", &json!({"vertices": outer, "closed": true})).unwrap();
    rect(s, [ox + T, T], [ox + len - T, wid - T]);
    rect(s, [t0 + T, wid], [t1 - T, wid + deep - T]);
    for x in (1..6).map(|i| ox + i as f64 * TBAY_FT * 12.0) {
        for dx in [-C / 2.0, C / 2.0] {
            line(s, [x + dx, T], [x + dx, wid - T]);
        }
    }
}

fn tower_building() -> Session {
    let mut s = Session::new();
    let mut levels = Vec::new();
    for (i, name) in ["1", "2"].iter().enumerate() {
        let ox = i as f64 * TOX;
        tower_storey(&mut s, ox);
        levels.push(
            json!({"name": name, "elevation_ft": i as f64 * 10.0, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 1300.0, 800]}),
        );
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12, "stack": true, "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
        "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

/// The tower building's upper-floor layout with its bearing lines `bay_ft` apart: the PDF, each
/// drawn joist (x from, x to, y: building inches) and each rim board's line (x, building inches).
fn tower_layout_pdf(bay_ft: f64) -> (Vec<u8>, Vec<(f64, f64, f64)>, Vec<f64>) {
    let mut d = Drawing::new_imperial();
    let h = 0.045;
    let quarter = std::f64::consts::FRAC_PI_2;
    let tm = |d: &mut Drawing, colour: u8, a: [f64; 2], b: [f64; 2], w_in: f64| bar(d, colour, tpaper(a), tpaper(b), w_in / 12.0 * TK);
    let end = 6.0 * bay_ft;
    let lines: Vec<f64> = (0..=6).map(|i| i as f64 * bay_ft).collect();
    let mut joists = Vec::new();
    for w in lines.windows(2) {
        let mut y_in = 16.0;
        let mut n = 0;
        while y_in <= TW_FT * 12.0 - 16.0 {
            tm(&mut d, JOIST, [w[0] + 0.05, y_in / 12.0], [w[1] - 0.05, y_in / 12.0], 2.5);
            joists.push(((w[0] + 0.05) * 12.0, (w[1] - 0.05) * 12.0, y_in));
            y_in += 16.0;
            n += 1;
        }
        text(&mut d, tpaper([(w[0] + w[1]) / 2.0 - 2.0, 20.4]), &format!("JB1- {n} @ 16\""), h, 0.0);
    }
    // Rim boards: on every bearing line and on the end walls (flush with their outside faces).
    let rim_w = 1.75;
    let mut rims: Vec<f64> = lines.iter().copied().filter(|x| *x > 0.5 && *x < end - 0.5).collect();
    rims.insert(0, rim_w / 2.0 / 12.0);
    rims.push(end - rim_w / 2.0 / 12.0);
    for x in &rims {
        tm(&mut d, RIM, [*x, 0.0], [*x, TW_FT], rim_w);
        text(&mut d, tpaper([*x + 0.4, TW_FT / 2.0 + 3.0]), "RB2", h, quarter);
    }
    // The sheet's own frame and title strip, and grid bubbles of its own (off the bearing lines).
    for (a, b) in
        [([0.5, 0.5], [35.5, 0.5]), ([35.5, 0.5], [35.5, 23.5]), ([35.5, 23.5], [0.5, 23.5]), ([0.5, 23.5], [0.5, 0.5]), ([33.0, 0.5], [33.0, 23.5])]
    {
        sheet_line(&mut d, a, b);
    }
    for (i, x) in lines.iter().enumerate() {
        let c = [tpaper([*x, 0.0])[0] + 0.12, 12.2];
        add(&mut d, 7, EntityKind::Circle(cadaddy_engine::doc::Circle { center: cadaddy_engine::geom::Vec3::new(c[0], c[1], 0.0), radius: 0.22 }));
        text(&mut d, [c[0] - 0.04, c[1] - 0.05], &(i + 1).to_string(), 0.1, 0.0);
    }
    text(&mut d, [1.0, 20.5], "2ND FLOOR FRAMING", 0.27, 0.0);
    text(&mut d, [18.5, 20.5], "Scale 3/16 inch : 1 ft.", 0.09, 0.0);
    let rows: Vec<(&str, [String; 7])> = vec![
        ("Floor I-Joists", ["JB1".into(), "XJ 60".into(), "2.5".into(), "11.875".into(), String::new(), joists.len().to_string(), "16-0-0".into()]),
        (
            "Rim Board",
            ["RB2".into(), "1.75 LVL RIM".into(), "1.75".into(), "11.875".into(), String::new(), (rims.len() * 2).to_string(), "20-0-0".into()],
        ),
    ];
    let cols = [0.0, 0.5, 2.6, 3.3, 4.0, 4.6, 5.3];
    let heads = ["Label", "Description", "Width", "Depth", "Plies", "Pcs", "Length"];
    let mut y = 19.5;
    for (heading, r) in &rows {
        text(&mut d, [26.0, y], heading, 0.08, 0.0);
        y -= 0.13;
        for (c, hd) in cols.iter().zip(heads) {
            text(&mut d, [26.0 + c, y], hd, 0.075, 0.0);
        }
        y -= 0.13;
        for (c, v) in cols.iter().zip(r.iter()) {
            if !v.is_empty() {
                text(&mut d, [26.02 + c, y], v, 0.067, 0.0);
            }
        }
        y -= 0.4;
    }
    let opts = json!({"layers": false, "fit": false, "center": false, "scale": 1.0, "width": 2592, "height": 1728, "lineweights": true});
    (cadaddy_io::pdf::plot(&d, &Space::Model, &opts).expect("plot"), joists, rims.iter().map(|x| x * 12.0).collect())
}

/// The level's `kind` pieces' plan boxes (drawing units).
fn piece_boxes(s: &Session, kind: &str, level: &str) -> Vec<([f64; 2], [f64; 2])> {
    piece_boxes_where(s, kind, level, |_| true)
}

/// The plan boxes of the level's `kind` pieces whose tags (joined) pass `keep`.
fn piece_boxes_where(s: &Session, kind: &str, level: &str, keep: impl Fn(&str) -> bool) -> Vec<([f64; 2], [f64; 2])> {
    let d = s.doc().unwrap();
    let tag = format!("part:atom:{kind}");
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == tag))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .filter(|e| keep(&e.common.xdata.iter().map(|t| t.value.as_str()).collect::<Vec<_>>().join(" | ")))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for v in &m.vertices {
                lo = [lo[0].min(v.x), lo[1].min(v.y)];
                hi = [hi[0].max(v.x), hi[1].max(v.y)];
            }
            lo[0].is_finite().then_some((lo, hi))
        })
        .collect()
}

/// The residuals (inches) the build's notes give for the layouts it laid on.
fn residuals(notes: &str) -> Vec<f64> {
    notes.match_indices("residual ").filter_map(|(i, w)| notes.get(i + w.len()..)?.split(" in").next()?.trim().parse::<f64>().ok()).collect()
}

#[test]
fn a_layout_is_laid_on_by_the_walls_it_bears_on_not_by_its_extents() {
    let _g = serial();
    real_pdf_reader();
    let mut s = tower_building();
    let dir = folder("register");
    let (pdf, drawn, rims) = tower_layout_pdf(TBAY_FT);
    std::fs::write(dir.join("Submittal 061751-1 Sample Floor Joist Layout.pdf"), pdf).unwrap();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    assert_eq!(r["files"][0]["layouts"].as_array().map(Vec::len), Some(1), "one layout page read: {r}");
    assert_eq!(r["files"][0]["layouts"][0]["levels"], json!(["2"]), "{r}");
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(notes.contains("2: framed as its framing layout draws it"), "{notes}");
    // The layout's own joists: the tower it leaves out is floor (the floor's outline takes it in
    // and the model has no stair or hoistway there), so the gap fill frames it by its rule (Q6742).
    let gap = |t: &str| t.contains("S-FLOOR-FRAMING-GAP");
    let joists = piece_boxes_where(&s, "joist", "2", |t| !gap(t));
    assert_eq!(joists.len(), drawn.len(), "every drawn joist: {notes}");
    let tower = piece_boxes_where(&s, "joist", "2", gap);
    let (t0, t1, wid) = (TOWER_FT[0] * 12.0, TOWER_FT[1] * 12.0, TW_FT * 12.0);
    assert!(!tower.is_empty(), "the tower the layout leaves out is framed: {notes}");
    assert!(
        tower.iter().all(|(lo, hi)| lo[0] >= t0 - 1.0 && hi[0] <= t1 + 1.0 && lo[1] >= wid - 1.0 && hi[1] <= wid + TOWER_DEEP_FT * 12.0 + 1.0),
        "the gap's members all in the tower ({t0}..{t1} x {wid}..): {tower:?}; {notes}"
    );
    assert!(notes.contains(&format!("2: {} members framed where its framing layout draws none (1 areas", tower.len())), "{notes}");
    // Each joist on its drawn line: across the joists within 1" of the line, its ends within 1"
    // (the levels stack: the upper floor is built over the lower one's origin).
    let off: Vec<String> = joists
        .iter()
        .filter_map(|(lo, hi)| {
            let (y, x0, x1) = ((lo[1] + hi[1]) / 2.0, lo[0], hi[0]);
            let on = drawn.iter().any(|(a, b, dy)| (y - dy).abs() <= 1.0 && (x0 - a).abs() <= 1.0 && (x1 - b).abs() <= 1.0);
            (!on).then(|| format!("{x0:.1}..{x1:.1} at y {y:.1}"))
        })
        .collect();
    assert!(
        off.is_empty(),
        "{} of {} joists off their drawn lines (first drawn at y {:?}): {:?}; {notes}",
        off.len(),
        joists.len(),
        drawn.first().map(|j| j.2),
        off.iter().take(6).collect::<Vec<_>>()
    );
    // The rim boards on the bearing lines and end walls, inside the walls' width within 1".
    let rim_boxes = piece_boxes(&s, "rim", "2");
    assert!(!rim_boxes.is_empty(), "{notes}");
    for (lo, hi) in &rim_boxes {
        let x = (lo[0] + hi[0]) / 2.0;
        assert!(rims.iter().any(|r| (x - r).abs() <= 1.0), "a rim board at x {x:.1} is on no drawn rim line {rims:?}: {notes}");
        assert!(lo[1] >= -1.0 && hi[1] <= TW_FT * 12.0 + 1.0, "a rim board runs past the floor box across: {lo:?} {hi:?}: {notes}");
    }
    // How it was laid on is said, with its residual: within an inch.
    let res = residuals(&notes);
    assert!(!res.is_empty() && res.iter().all(|r| *r <= 1.0), "the fit's residual said and within 1\": {res:?}: {notes}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_layout_whose_bearing_lines_cannot_land_on_the_walls_is_refused_with_its_residual() {
    let _g = serial();
    real_pdf_reader();
    let mut s = tower_building();
    let dir = folder("refuse");
    // Its bearing lines 15'-5" apart over walls 15' apart: no slide puts them all on the walls.
    let (pdf, _, _) = tower_layout_pdf(TBAY_FT + 5.0 / 12.0);
    std::fs::write(dir.join("Submittal 061751-2 Sample Floor Joist Layout.pdf"), pdf).unwrap();
    let r = s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    assert_eq!(r["files"][0]["layouts"].as_array().map(Vec::len), Some(1), "one layout page read: {r}");
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(!notes.contains("2: framed as its framing layout draws it"), "a layout off its walls by inches is not laid on: {notes}");
    assert!(notes.contains("was not laid on this floor") && notes.contains("residual"), "why, with the residual: {notes}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── Q6742: what the layout leaves out ─────────────────────────────────────

/// The level's members running across the corridor (along y, the layout's joists run along x)
/// whose middle is between the corridor walls: (length ft, top, item, tags) each.
fn across_corridor(s: &Session, level: &str) -> Vec<(f64, f64, String, String)> {
    let d = s.doc().unwrap();
    // The building's south face on this floor: its layout joists' south edge less 1' (the first
    // joist is 1' in).
    let joists: Vec<&cadaddy_engine::doc::Entity> = d
        .model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:joist"))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .map(|e| &**e)
        .collect();
    let boxes: Vec<([f64; 3], [f64; 3], &cadaddy_engine::doc::Entity)> = joists
        .iter()
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for v in &m.vertices {
                lo = [lo[0].min(v.x), lo[1].min(v.y), lo[2].min(v.z)];
                hi = [hi[0].max(v.x), hi[1].max(v.y), hi[2].max(v.z)];
            }
            lo[0].is_finite().then_some((lo, hi, *e))
        })
        .collect();
    let y0 = boxes.iter().filter(|(lo, hi, _)| hi[0] - lo[0] > hi[1] - lo[1]).map(|b| b.0[1]).fold(f64::INFINITY, f64::min) + 1.25 - 12.0;
    let (c0, c1) = (y0 + CORRIDOR_FT[0] * 12.0, y0 + CORRIDOR_FT[1] * 12.0);
    boxes
        .iter()
        .filter(|(lo, hi, _)| hi[1] - lo[1] > hi[0] - lo[0])
        .filter(|(lo, hi, _)| ((lo[1] + hi[1]) / 2.0) > c0 && ((lo[1] + hi[1]) / 2.0) < c1)
        .map(|(lo, hi, e)| {
            let tags = e.common.xdata.iter().map(|t| t.value.clone()).collect::<Vec<_>>().join(" | ");
            let item = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("type:").map(str::to_string)).unwrap_or_default();
            ((hi[1] - lo[1]) / 12.0, hi[2], item, tags)
        })
        .collect()
}

/// The length (feet, along x) of the level's floor element.
fn floor_length(s: &Session, level: &str) -> f64 {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "floor"))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (x0, x1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.x), b.max(v.x)));
            (x1 > x0).then_some((x1 - x0) / 12.0)
        })
        .fold(0.0, f64::max)
}

/// The top of the layout's own joists (along x) on the level.
fn layout_joist_top(s: &Session, level: &str) -> f64 {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:joist"))
        .filter(|e| e.common.xdata.get(2).is_some_and(|t| t.value == level))
        .filter_map(|e| {
            let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
            let (x0, x1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.x), b.max(v.x)));
            let (y0, y1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.y), b.max(v.y)));
            // The layout's joists run along x.
            (x1 - x0 > y1 - y0).then(|| m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max))
        })
        .reduce(f64::max)
        .unwrap_or(f64::NAN)
}

/// Q6742: a floor framed by its supplier's layout is the union of that layout and the engineer's
/// framing plans. The layout frames the bays either side of the corridor and leaves the corridor
/// out (but for its three flush beams across it). With no other document, the corridor is framed
/// by the rule at the floor's joists (marked inferred); with the engineer's framing plan labelling
/// `2X8 @ 16" O.C.` there, by those (2x8 at 16" o.c., marked derived from the note), flush with the
/// layout's joists. Before, the corridor had no member under its sheathing.
#[test]
fn the_corridor_the_layout_leaves_out_is_framed_by_the_engineer_s_plan() {
    let _g = serial();
    real_pdf_reader();
    let mut s = building();
    let dir = folder("corridor");
    let (pdf, n) = layout_pdf();
    std::fs::write(dir.join("Submittal 061750-1 Sample I-Joist Layout.pdf"), pdf).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    let rule = across_corridor(&s, "2");
    let top = layout_joist_top(&s, "2");
    // The corridor along the floor's length at the layout's 24" o.c., less a line or two by each
    // beam across it.
    let len = floor_length(&s, "2");
    let lines = |o_c_in: f64| len * 12.0 / o_c_in;
    let fits = |n: usize, o_c_in: f64| n as f64 >= 0.85 * lines(o_c_in) && n as f64 <= lines(o_c_in) + 1.0;
    assert!(fits(rule.len(), 24.0), "the corridor ({len} ft) framed by the rule: {} members; {notes}", rule.len());
    assert!(rule.iter().all(|m| m.0 > 4.5 && m.0 < 8.5), "each spans the corridor: {:?}", rule.iter().map(|m| m.0).collect::<Vec<_>>());
    assert!(rule.iter().all(|m| (m.1 - top).abs() < 0.01), "flush with the layout's joists ({top}): {:?}", rule.first());
    assert!(rule.iter().all(|m| m.3.contains("status:inferred")), "a rule member says so: {:?}", rule.first());
    assert!(notes.contains("where its framing layout draws none"), "{notes}");
    // The layout's own members are as before.
    assert_eq!(count(&mut s, "beam", "2"), n.beams as f64, "{notes}");
    assert!(notes.contains("JA1 260/260"), "{notes}");

    // The engineer's framing plan labels the corridor's members.
    let ff = json!([{"level": "2", "member": "joist", "spacing_in": 24, "depth_in": 16, "source": "S-102: 16\" I-JOISTS @ 24\" O.C. TYP.",
        "area_members": [{"size": "2X8", "width_in": 1.5, "depth_in": 7.25, "spacing_in": 16, "plies": 1, "source": "S-102: 2X8 @ 16\" O.C."}]}]);
    s.execute("bspec.set", &json!({"spec": {"floor_framing": ff}})).unwrap();
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    let eng = across_corridor(&s, "2");
    assert!(fits(eng.len(), 16.0), "the corridor framed by the plan's 2x8s: {} members; {notes}", eng.len());
    assert!(eng.iter().all(|m| m.2.contains("2X8")), "2x8s: {:?}", eng.first());
    assert!(eng.iter().all(|m| (m.1 - layout_joist_top(&s, "2")).abs() < 0.01), "flush: {:?}", eng.first());
    let t = &eng.first().unwrap().3;
    assert!(t.contains("status:derived") && t.contains("2X8 @ 16"), "derived from the plan's note: {t}");
    assert_eq!(count(&mut s, "beam", "2"), n.beams as f64, "{notes}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q6742: members the layout draws in another colour and labels as by others (`(2) 2X12 BY
/// OTHERS`) are built as the label gives them, marked as by others; before, their bars took no
/// label (no row of the material table) and nothing was built.
#[test]
fn members_the_layout_marks_by_others_are_built_as_its_label_says() {
    let _g = serial();
    real_pdf_reader();
    let mut s = building();
    let dir = folder("others");
    let (pdf, n) = layout_pdf_with(true);
    std::fs::write(dir.join("Submittal 061750-1 Sample I-Joist Layout.pdf"), pdf).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(count(&mut s, "joist", "2") >= n.joists as f64, "{notes}");
    assert_eq!(count(&mut s, "beam", "2"), n.beams as f64 + 2.0, "the layout's beams and the two ledgers by others: {notes}");
    let d = s.doc().unwrap();
    let others: Vec<String> = d
        .model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:beam"))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect::<Vec<_>>().join(" | "))
        .filter(|t| t.to_ascii_uppercase().contains("BY OTHERS"))
        .collect();
    assert_eq!(others.len(), 2, "{others:?}; {notes}");
    assert!(others.iter().all(|t| t.contains("2X12") && t.contains("11 1/4")), "{others:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── Q6864: the stair's framing the layout draws ───────────────────────────
//
// A switchback stair in the second bay's south side climbs from the lower floor to the upper
// one: two 8-tread runs of 11" side by side, 44" wide, a 44" landing between, 18 risers over the
// 10' storey. The upper floor's layout leaves its well open and draws its framing: three
// stringers along each flight and the landing's rims and joists. Before, every one of them was
// laid flat at the upper floor's joist depth, in the headroom of the flight under it.

/// The stair, drawing inches on the lower storey's plan.
const STAIR: &str = r#"{"name": "STAIR 1", "level": "1", "width_in": 44, "confirmed": true,
    "runs": [{"from": [204, 60], "to": [204, 148], "treads": 8}, {"from": [252, 148], "to": [252, 60], "treads": 8}]}"#;
/// The stair's riser, inches.
const RISER: f64 = 120.0 / 18.0;

/// The building with the stair, its upper floor's layout read.
fn stair_building(dir: &std::path::Path) -> Session {
    let mut s = building_with(Some(serde_json::from_str::<Value>(STAIR).unwrap()));
    let (pdf, _) = layout_pdf_opts(false, true);
    std::fs::write(dir.join("Submittal 061750-1 Sample I-Joist Layout.pdf"), pdf).unwrap();
    s.execute("bim.atoms.docs", &json!({"paths": [dir.to_string_lossy()]})).unwrap();
    s
}

/// The stair's plan offset in the model (its body's lowest corner against the plan's).
fn stair_offset(s: &Session) -> [f64; 2] {
    let d = s.doc().unwrap();
    let e = d.model.iter().find(|e| e.common.xdata.get(1).is_some_and(|t| t.value == "stair")).expect("the stair is built");
    let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { panic!("a mesh") };
    let lo = m.vertices.iter().fold([f64::INFINITY; 2], |l, v| [l[0].min(v.x), l[1].min(v.y)]);
    [lo[0] - 182.0, lo[1] - 60.0]
}

/// The clear headroom's floor over the stair at plan `(x, y)` (drawing inches on its plan): the
/// line through a flight's nosings or the landing's surface.
fn walking(x: f64, y: f64) -> Option<f64> {
    let nosing = |s: f64| (RISER + RISER * s / 11.0).min(9.0 * RISER);
    if (182.0..=226.0).contains(&x) && (60.0..=148.0).contains(&y) {
        Some(nosing(y - 60.0))
    } else if (230.0..=274.0).contains(&x) && (60.0..=148.0).contains(&y) {
        Some(60.0 + nosing(148.0 - y))
    } else if (182.0..=274.0).contains(&x) && (148.0..=192.0).contains(&y) {
        Some(60.0)
    } else {
        None
    }
}

/// One framing piece over the stair: its plan ends (on the stair's plan), and its underside and
/// top at each end (inches).
#[derive(Debug)]
struct OverStair {
    a: [f64; 2],
    b: [f64; 2],
    bottom: [f64; 2],
    top: [f64; 2],
}

/// The upper floor's framing pieces whose middle is over the stair's treads or landing.
fn over_stair(s: &Session) -> Vec<OverStair> {
    let off = stair_offset(s);
    let d = s.doc().unwrap();
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| e.common.xdata.iter().any(|t| t.value.starts_with("part:atom:"))) {
        let member = ["joist", "beam", "rim", "blocking"].iter().any(|k| e.common.xdata.iter().any(|t| t.value == format!("part:atom:{k}")));
        if !member || e.common.xdata.get(2).is_none_or(|t| t.value != "2") {
            continue;
        }
        let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { continue };
        let pts: Vec<[f64; 3]> = m.vertices.iter().map(|v| [v.x - off[0], v.y - off[1], v.z]).collect();
        let (lo, hi) = pts.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(l, h), p| {
            ([l[0].min(p[0]), l[1].min(p[1]), l[2].min(p[2])], [h[0].max(p[0]), h[1].max(p[1]), h[2].max(p[2])])
        });
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        // Sheathing panels over the whole floor are no member.
        if walking(mid[0], mid[1]).is_none() || (hi[0] - lo[0]).min(hi[1] - lo[1]) > 6.0 {
            continue;
        }
        let along = if hi[0] - lo[0] >= hi[1] - lo[1] { 0 } else { 1 };
        let ends = [lo[along], hi[along]];
        let at_end = |i: usize| {
            let ps: Vec<&[f64; 3]> = pts.iter().filter(|p| (p[along] - ends[i]).abs() < 0.01).collect();
            (ps.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min), ps.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max))
        };
        let (b0, t0) = at_end(0);
        let (b1, t1) = at_end(1);
        let mut a = mid;
        let mut b = mid;
        a[along] = ends[0];
        b[along] = ends[1];
        out.push(OverStair { a, b, bottom: [b0, b1], top: [t0, t1] });
    }
    out
}

/// The pieces that stand in the stair's 80" clear headroom somewhere along them.
fn in_headroom(pieces: &[OverStair]) -> usize {
    pieces
        .iter()
        .filter(|p| {
            (1..20).any(|i| {
                let t = i as f64 / 20.0;
                let (x, y) = (p.a[0] + (p.b[0] - p.a[0]) * t, p.a[1] + (p.b[1] - p.a[1]) * t);
                let (lo, hi) = (p.bottom[0] + (p.bottom[1] - p.bottom[0]) * t, p.top[0] + (p.top[1] - p.top[0]) * t);
                walking(x, y).is_some_and(|z| hi > z + 0.1 && lo < z + 80.0 - 0.1)
            })
        })
        .count()
}

#[test]
fn a_stair_s_stringers_slope_along_its_flights_and_its_landing_is_framed_at_its_height() {
    let _g = serial();
    real_pdf_reader();
    let dir = folder("stair");
    let mut s = stair_building(&dir);
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(notes.contains("2: framed as its framing layout draws it"), "{notes}");
    let pieces = over_stair(&s);
    let clashes = in_headroom(&pieces);
    let stringers: Vec<&OverStair> = pieces.iter().filter(|p| (p.a[0] - p.b[0]).abs() < 1.0 && p.b[1] <= 149.0).collect();
    let landing: Vec<&OverStair> = pieces.iter().filter(|p| p.a[1] >= 148.0).collect();
    let said = format!("{} members over the stair, {clashes} in its headroom: {pieces:?}; {notes}", pieces.len());
    assert_eq!((stringers.len(), landing.len()), (6, 6), "{said}");
    // No member in the 80" clear headroom over a flight's nosings or the landing.
    assert_eq!(clashes, 0, "{said}");
    // Each stringer from the surface at its flight's foot to the one at its head, under the
    // nosings by the floor's 3/4" subfloor.
    for p in &stringers {
        let (foot, head) = if p.a[0] < 228.0 { (RISER, 60.0) } else { (60.0 + RISER, 120.0) };
        let (low, high) = (p.top[0].min(p.top[1]), p.top[0].max(p.top[1]));
        assert!((low - (foot - 0.75)).abs() < 0.3 && (high - (head - 0.75)).abs() < 0.3, "a stringer along its flight: {p:?}; {said}");
        assert!(p.bottom[0].min(p.bottom[1]) >= (if p.a[0] < 228.0 { 0.0 } else { 60.0 }) - 0.01, "seated on its foot: {p:?}");
    }
    // The landing's rims and joists: their top the landing's 60" less the finish.
    for p in &landing {
        assert!(p.top.iter().all(|z| (z - 59.25).abs() < 0.3), "landing framing at its height: {p:?}; {said}");
    }
    assert!(notes.contains("13 members the layout draws over STAIR 1 laid as the stair's framing"), "{notes}");
    assert!(notes.contains("6 landing") && notes.contains("6 stringer") && notes.contains("1 landing post"), "{notes}");
    // The post under the landing: from the floor under it up to the landing's 9 1/2" framing.
    let off = stair_offset(&s);
    let post: Vec<[f64; 2]> = {
        let d = s.doc().unwrap();
        d.model
            .iter()
            .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:column") && e.common.xdata.get(2).is_some_and(|t| t.value == "2"))
            .filter_map(|e| {
                let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return None };
                let near = m.vertices.iter().all(|v| (v.x - off[0] - 228.0).abs() < 3.0 && (v.y - off[1] - 191.0).abs() < 3.0);
                near.then(|| m.vertices.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |z, v| [z[0].min(v.z), z[1].max(v.z)]))
            })
            .collect()
    };
    assert_eq!(post.len(), 1, "{post:?}; {notes}");
    assert!((post[0][0] - 0.0).abs() < 0.3 && (post[0][1] - 49.75).abs() < 0.3, "the post stops under the landing: {post:?}");
    assert!(!notes.contains("clear headroom over a stair"), "{notes}");
    // Its place the layout's, its height the stair's: derived by the rule, never inferred.
    let d = s.doc().unwrap();
    let tags: Vec<String> = d
        .model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value.contains("S-STAIR-FRAMING")))
        .map(|e| e.common.xdata.iter().map(|t| t.value.clone()).collect::<Vec<_>>().join(" | "))
        .collect();
    assert_eq!(tags.len(), 12, "{tags:?}");
    assert!(tags.iter().all(|t| t.contains("status:derived") && t.contains("Sample I-Joist Layout")), "{tags:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── Q6974: the stair's well left open in the floor's subfloor ──────────────
//
// The layout leaves the stair's well open (its joists stop at it and it draws the stair's own
// framing in it). The upper floor's subfloor panels are cut at the well's edges, never laid
// across it (before: the 4x8 panels covered the well whole).

/// The plan area (sq in) of a mesh element's top faces inside the box `lo`-`hi`.
fn top_area_in_box(e: &cadaddy_engine::doc::Entity, lo: [f64; 2], hi: [f64; 2]) -> f64 {
    let cadaddy_engine::doc::EntityKind::Mesh(m) = &e.kind else { return 0.0 };
    let top = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    let mut sum = 0.0;
    for f in &m.faces {
        let v: Vec<Vec2> =
            f.v.iter().filter_map(|i| m.vertices.get(*i as usize)).filter(|p| (p.z - top).abs() < 1e-6).map(|p| Vec2::new(p.x, p.y)).collect();
        if v.len() < 3 || v.len() != f.v.len() {
            continue;
        }
        // Clipped to the box (Sutherland-Hodgman).
        let mut pts = v;
        for (n, c) in [(Vec2::new(1.0, 0.0), lo[0]), (Vec2::new(-1.0, 0.0), -hi[0]), (Vec2::new(0.0, 1.0), lo[1]), (Vec2::new(0.0, -1.0), -hi[1])] {
            let input = std::mem::take(&mut pts);
            for i in 0..input.len() {
                let (cur, prev) = (input[i], input[(i + input.len() - 1) % input.len()]);
                let (dc, dp) = (cur.dot(n) - c, prev.dot(n) - c);
                if (dc >= 0.0) != (dp >= 0.0) {
                    pts.push(prev + (cur - prev) * (dp / (dp - dc)));
                }
                if dc >= 0.0 {
                    pts.push(cur);
                }
            }
        }
        let k = pts.len();
        sum += (0..k).map(|i| pts[i].cross(pts[(i + 1) % k])).sum::<f64>().abs() / 2.0;
    }
    sum
}

#[test]
fn the_subfloor_is_cut_at_the_stair_s_well_the_layout_leaves_open() {
    let _g = serial();
    real_pdf_reader();
    let dir = folder("well");
    let mut s = stair_building(&dir);
    let b = s.execute("bim.atoms.build", &json!({"trades": ["framing"]})).unwrap();
    let notes = b["notes"].to_string();
    assert!(notes.contains("2: framed as its framing layout draws it"), "{notes}");
    // The well: the stair's plan (its flights and mid landing, 182"-274" by 60"-192" on its
    // plan), a quarter inch in (a panel cut at its edge may touch it).
    let off = stair_offset(&s);
    let (lo, hi) = ([182.25 + off[0], 60.25 + off[1]], [273.75 + off[0], 191.75 + off[1]]);
    let d = s.doc().unwrap();
    let panels: Vec<&cadaddy_engine::doc::Entity> = d
        .model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:atom:sheathing") && e.common.xdata.get(2).is_some_and(|t| t.value == "2"))
        .map(|e| &**e)
        .collect();
    assert!(!panels.is_empty(), "the upper floor's subfloor laid out: {notes}");
    let over: Vec<String> = panels
        .iter()
        .map(|e| (e.handle.hex(), top_area_in_box(e, lo, hi)))
        .filter(|(_, a)| *a > 1.0)
        .map(|(h, a)| format!("{h} ({a:.0} sq in)"))
        .collect();
    assert!(over.is_empty(), "{} subfloor panel(s) over the stair's well: {over:?}; {notes}", over.len());
    // Panels round the well are cut at its edge: the strip beside it is still covered.
    let beside = ([lo[0] - 24.0, lo[1]], [lo[0] - 0.5, hi[1]]);
    let covered: f64 = panels.iter().map(|e| top_area_in_box(e, beside.0, beside.1)).sum();
    let strip = (beside.1[0] - beside.0[0]) * (beside.1[1] - beside.0[1]);
    assert!((covered - strip).abs() < 0.01 * strip, "the floor beside the well is covered: {covered:.0} of {strip:.0} sq in");
    assert!(notes.contains("S-FLOOR-OPENING-LAYERS"), "the floor says its opening is left open: {notes}");
    let _ = std::fs::remove_dir_all(&dir);
}
