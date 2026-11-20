//! Q6712 (fix-wall-material-ignores-wall-types): a set with no wall type legend gets its walls'
//! build-up from the rest of its documents: block walls where a note names block walls of the
//! width they are drawn at, the scheduled finishes' plywood and FRP where the finishes name them
//! and no board. Board stays only where a type or a finish says board. A made-up one-storey set in
//! inches, one drawing unit an inch of the building.

use serde_json::{Value, json};

use super::*;
use cadaddy_doc::{Common, EntityKind, Line, Space, Text};
use cadaddy_geom::Vec3;

fn add(s: &mut Session, layer: &str, kind: EntityKind) {
    let d = s.doc_mut().expect("doc");
    d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind).expect("add");
}

fn line(s: &mut Session, layer: &str, a: (f64, f64), b: (f64, f64)) {
    add(s, layer, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
}

fn text(s: &mut Session, layer: &str, v: &str, x: f64, y: f64, h: f64) {
    let t = Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height: h,
        value: v.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: Default::default(),
        valign: Default::default(),
    };
    add(s, layer, EntityKind::Text(t));
}

/// The floor plan's region (level 1) and a structural notes sheet beside it.
const PLAN: [f64; 4] = [0.0, 0.0, 1200.0, 800.0];
const NOTES: [f64; 4] = [2000.0, 0.0, 2600.0, 400.0];

fn region(number: &str, discipline: &str, kind: &str, rect: [f64; 4]) -> SheetRegion {
    SheetRegion {
        number: number.into(),
        level: "1".into(),
        discipline: discipline.into(),
        kind: kind.into(),
        rect,
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }
}

/// A closed box of walls `t` thick (their centrelines a 40' x 25' rectangle) drawn as line pairs
/// on the wall layer, with a partition across it.
fn walls(s: &mut Session, t: f64) {
    let (x0, y0, x1, y1) = (100.0, 100.0, 580.0, 400.0);
    let h = t / 2.0;
    // Outer and inner faces of the four walls, then the partition's two faces between the inner
    // faces.
    for (a, b) in [
        ((x0 - h, y0 - h), (x1 + h, y0 - h)),
        ((x1 + h, y0 - h), (x1 + h, y1 + h)),
        ((x1 + h, y1 + h), (x0 - h, y1 + h)),
        ((x0 - h, y1 + h), (x0 - h, y0 - h)),
    ] {
        line(s, "A-WALL", a, b);
    }
    for (a, b) in [
        ((x0 + h, y0 + h), (x1 - h, y0 + h)),
        ((x1 - h, y0 + h), (x1 - h, y1 - h)),
        ((x1 - h, y1 - h), (x0 + h, y1 - h)),
        ((x0 + h, y1 - h), (x0 + h, y0 + h)),
    ] {
        line(s, "A-WALL", a, b);
    }
    line(s, "A-WALL", (340.0 - h, y0 + h), (340.0 - h, y1 - h));
    line(s, "A-WALL", (340.0 + h, y0 + h), (340.0 + h, y1 - h));
}

/// The set: walls `t` thick typed by their thickness alone (`<t> walls`, no legend), `note` on
/// the structural notes sheet, `wall_finish` the building's wall finish.
fn set(t: f64, note: Option<&str>, wall_finish: Option<&str>) -> (Session, GuidedJob) {
    let mut s = Session::new();
    walls(&mut s, t);
    if let Some(n) = note {
        text(&mut s, "S-ANNO", "GENERAL NOTES", 2050.0, 350.0, 6.0);
        text(&mut s, "S-ANNO", n, 2050.0, 330.0, 4.0);
    }
    let ty = format!("{} walls", walltypes::frac(t));
    let mut spec = json!({
        "version": 1,
        "units_per_foot": 12.0,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": PLAN}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": ty}],
        "wall_types": [{"name": ty, "thickness_in": t, "from": "pairs"}]
    });
    if let Some(w) = wall_finish {
        spec["materials"] = json!({"wall": w});
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![region("A-101", "A", "plan", PLAN), region("S-001", "S", "notes", NOTES)];
    (s, job)
}

/// The takeoff's lines: (trade, item, quantity).
fn takeoff(s: &mut Session) -> Vec<(String, String, f64)> {
    s.execute("model.build", &json!({})).expect("build");
    let v = s.execute("bim.takeoff", &json!({})).expect("takeoff");
    let mut out = Vec::new();
    for l in v["csv"].as_str().unwrap_or_default().lines().skip(1) {
        let f: Vec<String> = split_csv(l);
        let (Some(trade), Some(item), Some(q)) = (f.get(1), f.get(4), f.get(7).and_then(|q| q.parse::<f64>().ok())) else { continue };
        out.push((trade.clone(), item.clone(), q));
    }
    out
}

/// A CSV line's fields (quoted fields with doubled quotes).
fn split_csv(l: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    let mut it = l.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if q && it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn sum(lines: &[(String, String, f64)], pick: impl Fn(&str, &str) -> bool) -> f64 {
    lines.iter().filter(|(t, i, _)| pick(t, i)).map(|l| l.2).sum()
}

fn wall_type(s: &Session) -> Value {
    let (sp, _) = super::bspec::current(s, "test").expect("spec");
    serde_json::to_value(&sp.wall_types).unwrap_or_default()
}

#[test]
fn walls_drawn_at_a_named_blocks_width_are_block_walls_with_no_board() {
    let (mut s, job) = set(7.625, Some("8\" CMU WALLS, REINFORCED PER STRUCTURAL"), Some("XP-9 PAINT"));
    let lines = wall_buildup_step(&mut s, &job).expect("step");
    let types = wall_type(&s);
    let t = takeoff(&mut s);
    let wall_board = sum(&t, |tr, i| tr == "drywall" && i.starts_with("Board") && !i.contains("ceiling"));
    let block = sum(&t, |tr, _| tr == "masonry");
    assert!(wall_board < 1.0, "no gypsum board on block walls: {wall_board} sf\n{t:#?}");
    assert!(block > 0.0, "the block walls' units are taken off: {t:#?}");
    assert!(lines.iter().any(|l| l.contains("concrete masonry") && l.contains("8\" CMU WALLS, REINFORCED PER STRUCTURAL")), "{lines:?}\n{types}");
    assert!(types[0]["assembly"]["source"].as_str().is_some_and(|t| t.starts_with("derived: ") && t.contains("S-001")), "{types}");
    // The wall's form shows the build-up as derived (a rule's), not a legend's.
    s.execute("bim.props.fill", &json!({})).expect("fill");
    let walls = s.execute("bim.props.find", &json!({"kind": "wall", "limit": 1})).expect("find");
    let h = walls["handles"][0].as_str().unwrap_or_default().to_string();
    let e = s.execute("bim.element", &json!({"handle": h})).expect("element");
    let asm = e["form"]["fields"].as_array().into_iter().flatten().find(|f| f["key"] == "assembly").cloned().unwrap_or_default();
    assert_eq!(asm["status"], "derived", "{asm}");
    assert!(asm["value"].as_str().is_some_and(|v| v.contains("concrete masonry")), "{asm}");
}

#[test]
fn a_block_note_of_another_width_or_none_leaves_the_stud_and_board_default() {
    // A 12" block note does not make 7 5/8" walls block; nor does a note with no width.
    for note in ["12\" CMU WALLS, REINFORCED PER STRUCTURAL", "CMU WALLS AS SHOWN"] {
        let (mut s, job) = set(7.625, Some(note), None);
        let lines = wall_buildup_step(&mut s, &job).expect("step");
        assert!(lines.iter().all(|l| !l.contains("concrete masonry")), "{note}: {lines:?}");
        let t = takeoff(&mut s);
        assert!(sum(&t, |tr, i| tr == "drywall" && i.starts_with("Board") && i.contains("gypsum")) > 100.0, "{note}: {t:#?}");
    }
}

#[test]
fn scheduled_plywood_and_frp_finishes_replace_the_wall_board() {
    let (mut s, job) = set(6.0, None, Some("XW-7 FIBERGLASS REINFORCED PANEL; XW-8 1/2\" CDX PLYWOOD"));
    let lines = wall_buildup_step(&mut s, &job).expect("step");
    let t = takeoff(&mut s);
    let gypsum = sum(&t, |tr, i| tr == "drywall" && i.contains("gypsum") && !i.contains("ceiling"));
    let plywood = sum(&t, |tr, i| tr == "drywall" && i.contains("plywood"));
    let frp = sum(&t, |tr, i| tr == "finishes" && i.contains("FRP"));
    assert!(gypsum < 1.0, "no gypsum board where the finishes name plywood and FRP: {gypsum}\n{t:#?}");
    assert!(plywood > 100.0, "the walls' faces are plywood: {t:#?}");
    assert!(frp > 100.0, "with FRP over it: {t:#?}");
    // Plywood under FRP is fastened, not taped and beaded as board is.
    assert!(sum(&t, |tr, i| tr == "drywall" && i.contains("corner bead")) < 1e-6, "no corner bead on plywood: {t:#?}");
    assert!(lines.iter().any(|l| l.contains("scheduled wall finishes")), "{lines:?}");
}

/// A finish legend in sections (`FLOOR`, `WALL`, `CEILING` rows under a `TAG` heading, no room
/// schedule): its wall finishes are the building's.
#[test]
fn a_finish_legends_wall_section_is_the_buildings_wall_finish() {
    let t = |x: f64, y: f64, v: &str| cadaddy_mepfix::sheet_facts::TextItem {
        value: v.into(),
        at: cadaddy_geom::Vec2::new(x, y),
        height: 4.5,
        rotation: 0.0,
    };
    let texts = vec![
        cadaddy_mepfix::sheet_facts::TextItem {
            value: "FINISH SCHEDULE".into(),
            at: cadaddy_geom::Vec2::new(150.0, 540.0),
            height: 12.0,
            rotation: 0.0,
        },
        t(40.0, 520.0, "TAG"),
        t(70.0, 520.0, "FIN. DESCRIPTION"),
        t(190.0, 520.0, "REMARKS"),
        t(36.0, 505.0, "FLOOR"),
        t(40.0, 492.0, "XF-3"),
        t(70.0, 492.0, "QUARRY TILE"),
        // The tile's setting materials, each a line of its row: a cell running on far past the
        // next mark's usual place is no end of the legend.
        t(110.0, 484.0, "GROUT"),
        t(110.0, 476.0, "BOND COAT"),
        t(110.0, 468.0, "SEALANT"),
        t(110.0, 460.0, "WATERPROOFING"),
        t(40.0, 450.0, "XF-4"),
        t(70.0, 450.0, "EPOXY FLOORING"),
        t(36.0, 438.0, "WALL"),
        t(70.0, 428.0, "FIBERGLASS"),
        t(40.0, 424.0, "XW-7"),
        t(70.0, 420.0, "REINFORCED PANEL"),
        t(190.0, 424.0, "SEE SPECS"),
        t(40.0, 410.0, "XW-8"),
        t(70.0, 410.0, "1/2\" CDX PLYWOOD"),
        t(36.0, 396.0, "CEILING"),
        t(40.0, 384.0, "XC-5"),
        t(70.0, 384.0, "LAY-IN CEILING PANEL"),
    ];
    let read = super::finishsched::read_sheet(&texts, &[], "A-6");
    let walls = building_wall_finishes(&read);
    assert!(walls.contains("XW-7") && walls.contains("XW-8") && walls.contains("CDX"), "{walls:?}\n{:#?}", read.codes);
    assert!(!walls.contains("XF-3") && !walls.contains("XF-4") && !walls.contains("XC-5"), "only the wall section: {walls}");
    assert!(read.codes.iter().any(|c| c.code == "XC-5"), "the legend read on past the tall cell to its end: {:#?}", read.codes);
}
