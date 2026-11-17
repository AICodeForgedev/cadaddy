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
    let mut s = Session::new();
    let mut levels = Vec::new();
    for (i, name) in ["1", "2"].iter().enumerate() {
        let ox = i as f64 * 2000.0;
        storey(&mut s, ox);
        levels.push(
            json!({"name": name, "elevation_ft": i as f64 * 10.0, "height_ft": 10, "ceiling_ft": 9, "region": [ox - 100.0, -100, ox + 1600.0, 900]}),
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
    let (a, b) = (paper(a), paper(b));
    let w = w_in / 12.0 * K;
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

/// The upper floor's layout as a PDF; with `by_others`, also two 2-ply 2x12 ledgers along the
/// south corridor wall in another colour, labelled as by others (Q6742).
fn layout_pdf_with(by_others: bool) -> (Vec<u8>, Drawn) {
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
                member(&mut d, JOIST, [w[0] + 0.05, y], [w[1] - 0.05, y], 2.5);
                n.joists += 1;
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
    // Heading, scale note and material table.
    text(&mut d, [1.0, 20.5], "2ND FLOOR FRAMING", 0.27, 0.0);
    text(&mut d, [18.5, 20.5], "Scale 1/8 inch : 1 ft.", 0.09, 0.0);
    let rows: Vec<(&str, Vec<[String; 7]>)> = vec![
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
