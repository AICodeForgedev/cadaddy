//! Q6812 (fix-wall-type-not-from-tags): every wall typed from the plans' type tags (on leaders,
//! and on an enlarged plan registered onto the level's plan), else by the legend thickness its
//! drawn line pair matches; never a type made up from a measured thickness. A made-up set in
//! inches, one drawing unit an inch of the building on the floor plan.

use serde_json::json;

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

/// The legend sheet's x offset and region.
const LEGEND_X: f64 = 3000.0;
const LEGEND: [f64; 4] = [2950.0, -50.0, 3450.0, 250.0];
/// The floor plan's region (level 1).
const PLAN: [f64; 4] = [0.0, 0.0, 1200.0, 800.0];
/// The enlarged plan sheet: twice the floor plan's scale, its origin here.
const ENLARGED_AT: f64 = 5000.0;
const ENLARGED: [f64; 4] = [5000.0, 0.0, 7400.0, 1600.0];

/// A made-up partition legend (two families, three marks of different thickness), drawn as
/// sections with callouts on leaders and a schedule row per mark.
fn draw_legend(s: &mut Session) {
    let x = |v: f64| LEGEND_X + v;
    let h = 2.0;
    let l = "A-ANNO";
    text(s, l, "5/8\" TYPE-X GYP. BD.", x(130.0), 200.0, h);
    text(s, l, "EACH SIDE", x(130.0), 197.0, h);
    line(s, l, (x(129.0), 201.0), (x(99.0), 190.0));
    line(s, l, (x(129.0), 201.0), (x(111.0), 190.0));
    text(s, l, "1/2\" RESILIENT CHANNEL", x(130.0), 185.0, h);
    text(s, l, "@ 16\" O.C.", x(130.0), 182.0, h);
    line(s, l, (x(129.0), 186.0), (x(125.0), 186.0));
    line(s, l, (x(125.0), 186.0), (x(110.5), 180.0));
    text(s, l, "WOOD STUDS", x(130.0), 170.0, h);
    line(s, l, (x(129.0), 171.0), (x(105.0), 165.0));
    text(s, l, "SUITE SEPARATION WALL", x(90.0), 135.0, h);
    text(s, l, "TYPE Q PARTITION", x(90.0), 128.0, 3.0);
    text(s, l, "Q4B", x(92.0), 118.0, h);
    text(s, l, "3 1/2\"", x(102.0), 118.0, h);
    text(s, l, "1 HOUR", x(115.0), 118.0, h);
    text(s, l, "(2) LAYERS 5/8\" TYPE-X", x(130.0), 60.0, h);
    text(s, l, "GYP. BD. EACH SIDE", x(130.0), 57.0, h);
    line(s, l, (x(129.0), 61.0), (x(99.0), 50.0));
    line(s, l, (x(129.0), 61.0), (x(113.0), 50.0));
    text(s, l, "2X6 WOOD STUDS", x(130.0), 30.0, h);
    line(s, l, (x(129.0), 31.0), (x(106.0), 25.0));
    text(s, l, "TYPE W PARTITION", x(90.0), 10.0, 3.0);
    text(s, l, "W4A", x(92.0), 0.0, h);
    text(s, l, "3 1/2\"", x(102.0), 0.0, h);
    text(s, l, "2 HOUR", x(115.0), 0.0, h);
    text(s, l, "W6A", x(92.0), -4.0, h);
    text(s, l, "5 1/2\"", x(102.0), -4.0, h);
    text(s, l, "2 HOUR", x(115.0), -4.0, h);
}

/// A wall's two face lines on the wall layer: from `a` to `b` (its centreline), `t` thick.
fn wall(s: &mut Session, a: (f64, f64), b: (f64, f64), t: f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    let (nx, ny) = (-dy / len * t / 2.0, dx / len * t / 2.0);
    for k in [1.0, -1.0] {
        line(s, "A-WALL", (a.0 + k * nx, a.1 + k * ny), (b.0 + k * nx, b.1 + k * ny));
    }
}

fn region(number: &str, kind: &str, rect: [f64; 4]) -> SheetRegion {
    SheetRegion {
        number: number.into(),
        level: "1".into(),
        discipline: "A".into(),
        kind: kind.into(),
        rect,
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }
}

/// The set: the legend; a floor plan with three walls (W4A-thick at y 200, Q4B-thick at y 330,
/// W6A-thick at x 900), the W4A tag standing above the Q4B wall with its leader running down to
/// the W4A wall, the W6A wall untagged; an enlarged plan at twice the scale whose Q4B tag (on a
/// leader) lands on the Q4B wall. The legend's thicknesses by mark.
fn set() -> (Session, GuidedJob, cadaddy_walk3d::BuildingSpec, BTreeMap<String, f64>) {
    let mut s = Session::new();
    draw_legend(&mut s);
    let read = super::super::walltypes::read_legend(s.doc().expect("doc"), Some(LEGEND), "A-001", None);
    // Each type's total thickness: its layers but the cavity's insulation.
    let total =
        |t: &cadaddy_walk3d::WallType| t.assembly.as_ref().map(|a| a.layers.iter().filter(|l| !l.in_cavity).map(|l| l.thickness_in).sum::<f64>());
    let thick: BTreeMap<String, f64> = read.types.iter().filter_map(|t| Some((t.name.clone(), total(t)?))).collect();
    assert_eq!(thick.keys().cloned().collect::<Vec<_>>(), vec!["Q4B", "W4A", "W6A"], "{:?}", read.report);
    let t = |m: &str| thick.get(m).copied().unwrap_or(f64::NAN);
    assert!(t("Q4B") + 0.5 < t("W4A") && t("W4A") + 0.5 < t("W6A"), "three thicknesses apart: {thick:?}");
    wall(&mut s, (100.0, 200.0), (700.0, 200.0), t("W4A"));
    wall(&mut s, (100.0, 330.0), (700.0, 330.0), t("Q4B"));
    wall(&mut s, (900.0, 100.0), (900.0, 700.0), t("W6A"));
    // The W4A tag 2.5' below the Q4B wall, 8' above its own: its leader runs down to its wall.
    text(&mut s, "A-ANNO", "W4A", 400.0, 296.0, 4.0);
    line(&mut s, "A-ANNO", (404.0, 292.5), (404.0, 200.0 + t("W4A") / 2.0 + 0.5));
    // The enlarged plan: (x, y) on the floor plan is (5000 + 2x, 2y) on it. Its Q4B tag stands
    // 2.5' above the Q4B wall, its leader down to the wall's face.
    let e = |x: f64, y: f64| (ENLARGED_AT + 2.0 * x, 2.0 * y);
    let (tx, ty) = e(250.0, 360.0);
    text(&mut s, "A-ANNO", "Q4B", tx, ty, 8.0);
    let (lx, ly) = e(254.0, 357.0);
    let (_, ly1) = e(254.0, 330.0 + t("Q4B") / 2.0 + 0.3);
    line(&mut s, "A-ANNO", (lx, ly), (lx, ly1));
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheet_regions = vec![region("A-001", "legend", LEGEND), region("A-101", "plan", PLAN), region("A-501", "enlarged_plan", ENLARGED)];
    job.sheets = Some(json!({"sheets": [
        {"number": "A-001", "type": "legend", "discipline": "A"},
        {"number": "A-101", "type": "plan", "discipline": "A", "level": "1"},
        {"number": "A-501", "type": "enlarged_plan", "discipline": "A", "level": "1"}
    ]}));
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "region": PLAN}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "7 in walls"}],
        "wall_types": [{"name": "7 in walls", "thickness_in": 7.0, "from": "pairs"}]
    }))
    .expect("spec");
    (s, job, sp, thick)
}

/// The enlarged plan's registration onto the floor plan (what the job's sheet placer gives).
fn placer(p: [f64; 2], _level: &str) -> Option<cadaddy_mepfix::tagid::Sim> {
    (p[0] >= ENLARGED[0] && p[0] <= ENLARGED[2]).then(|| cadaddy_mepfix::tagid::Sim::scale_offset(0.5, [-ENLARGED_AT / 2.0, 0.0]))
}

#[test]
fn each_wall_takes_its_tag_on_a_leader_its_enlarged_plan_tag_or_its_legend_thickness() {
    let (s, job, mut sp, _) = set();
    let place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> = &placer;
    let report = apply_wall_legend(&s, &mut sp, &job, Some(place)).expect("legend");
    // The type each wall is built with (the spec's mark on its centreline).
    let of = |y_or_x: (Option<f64>, Option<f64>)| -> Vec<(String, cadaddy_walk3d::MarkStatus, String)> {
        sp.walls
            .iter()
            .filter(|m| {
                let mid = [(m.a[0] + m.b[0]) / 2.0, (m.a[1] + m.b[1]) / 2.0];
                y_or_x.0.is_none_or(|y| (mid[1] - y).abs() < 1.0) && y_or_x.1.is_none_or(|x| (mid[0] - x).abs() < 1.0)
            })
            .map(|m| (m.wall_type.clone(), m.status(), m.source.clone()))
            .collect()
    };
    let w4 = of((Some(200.0), None));
    let q4 = of((Some(330.0), None));
    let w6 = of((None, Some(900.0)));
    assert_eq!(
        w4.iter().map(|w| (w.0.as_str(), w.1)).collect::<Vec<_>>(),
        vec![("W4A", cadaddy_walk3d::MarkStatus::Drawing)],
        "{report:#?}\n{:#?}",
        sp.walls
    );
    assert_eq!(
        q4.iter().map(|w| (w.0.as_str(), w.1)).collect::<Vec<_>>(),
        vec![("Q4B", cadaddy_walk3d::MarkStatus::Drawing)],
        "{report:#?}\n{:#?}",
        sp.walls
    );
    assert!(q4.iter().all(|w| w.2.starts_with("A-501")), "typed by the enlarged plan's tag: {q4:?}");
    assert_eq!(
        w6.iter().map(|w| (w.0.as_str(), w.1)).collect::<Vec<_>>(),
        vec![("W6A", cadaddy_walk3d::MarkStatus::Guess)],
        "{report:#?}\n{:#?}",
        sp.walls
    );
    // No wall typed outside the legend, none left untyped.
    assert!(sp.walls.iter().all(|m| ["Q4B", "W4A", "W6A"].contains(&m.wall_type.as_str())), "{:#?}", sp.walls);
    assert_eq!(sp.walls.len(), 3, "{:#?}", sp.walls);
    assert!(report.iter().any(|l| l.contains("1 plan tags, 1 on leaders; 1 enlarged-plan tags")), "{report:#?}");
}

/// With no registration for the enlarged plan its tags reach no wall, and the walls are still
/// typed from the legend (the Q4B-thick wall by its thickness), never by a made-up name.
#[test]
fn with_no_registration_the_walls_still_take_legend_types() {
    let (s, job, mut sp, _) = set();
    let report = apply_wall_legend(&s, &mut sp, &job, None).expect("legend");
    let q4: Vec<&cadaddy_walk3d::WallMark> = sp.walls.iter().filter(|m| (m.a[1] - 330.0).abs() < 1.0 && (m.b[1] - 330.0).abs() < 1.0).collect();
    assert_eq!(
        q4.iter().map(|m| (m.wall_type.as_str(), m.status())).collect::<Vec<_>>(),
        vec![("Q4B", cadaddy_walk3d::MarkStatus::Guess)],
        "{report:#?}"
    );
    assert!(sp.walls.iter().all(|m| ["Q4B", "W4A", "W6A"].contains(&m.wall_type.as_str())), "{:#?}", sp.walls);
}
