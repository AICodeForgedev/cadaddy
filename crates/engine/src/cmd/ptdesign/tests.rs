use super::*;
use cadaddy_doc::{Common, LwPolyline, Space, Text};
use cadaddy_geom::{PolyVertex, Vec3};

const H: f64 = 0.1;

fn put(d: &mut Drawing, kind: EntityKind) {
    let _ = d.add(&Space::Model, Common::default(), kind);
}

fn line(d: &mut Drawing, a: P, b: P) {
    put(d, EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
}

/// Text at `at`, turned `deg` degrees.
fn text(d: &mut Drawing, at: P, t: &str, deg: f64) {
    put(
        d,
        EntityKind::Text(Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: H,
            value: t.into(),
            rotation: deg.to_radians(),
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        }),
    );
}

fn closed(d: &mut Drawing, pts: &[P]) {
    let vertices = pts.iter().map(|p| PolyVertex { p: Vec2::new(p[0], p[1]), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
    put(d, EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
}

/// A dashed line from `a` to `b` (axis-aligned), dashes and gaps of `dash`, leaving out the
/// stretches in `skip` (along the line, from `a`).
fn dashed(d: &mut Drawing, a: P, b: P, dash: f64, skip: &[(f64, f64)]) {
    let l = dist(a, b);
    let u = mul(sub(b, a), 1.0 / l);
    let mut t = 0.0;
    while t < l {
        let e = (t + dash).min(l);
        if !skip.iter().any(|(s0, s1)| t < *s1 && e > *s0) {
            line(d, add(a, mul(u, t)), add(a, mul(u, e)));
        }
        t += 2.0 * dash;
    }
}

/// A rib as two dashed lines `w` apart about the centreline `a`-`b`.
fn rib(d: &mut Drawing, a: P, b: P, w: f64, skip: &[(f64, f64)]) {
    let u = mul(sub(b, a), 1.0 / dist(a, b));
    let n = mul([-u[1], u[0]], w / 2.0);
    dashed(d, add(a, n), add(b, n), 0.1, skip);
    dashed(d, sub(a, n), sub(b, n), 0.1, skip);
}

/// Pour 1's tendon layout, 11 x 12 page units (0.25 per foot: 44 ft x 48 ft): four slab tendons
/// up the page (two labelled), three beam tendons across (two labelled), each with its count
/// identifier past one end; the slab edge; a legend, a strand list turned a quarter, a title.
fn tendon_page(listed: (u32, u32)) -> Drawing {
    let mut d = Drawing::default();
    closed(&mut d, &[[0.0, 0.0], [11.0, 0.0], [11.0, 12.0], [0.0, 12.0]]);
    for (i, x) in [1.5, 4.0, 6.5, 9.0].into_iter().enumerate() {
        line(&mut d, [x, 0.0], [x, 12.0]);
        text(&mut d, [x - 0.15, -0.35], &format!("({})", i + 1), 0.0);
        if i % 2 == 0 {
            text(&mut d, [x + 0.05, 5.8], "S-48", 90.0);
        }
    }
    for (i, y) in [3.0, 6.0, 9.0].into_iter().enumerate() {
        line(&mut d, [0.0, y], [11.0, y]);
        text(&mut d, [11.15, y - 0.05], &format!("({})", i + 5), 0.0);
        if i != 1 {
            text(&mut d, [5.2, y + 0.02], "B-44", 0.0);
        }
    }
    text(&mut d, [14.0, 10.0], "S-XX = SLAB TENDONS", 0.0);
    text(&mut d, [14.0, 9.7], "B-XX = BANDED BEAM TENDONS", 0.0);
    // The strand list read up the page: QTY before MARK along the header.
    text(&mut d, [14.0, 2.0], "QTY.", 90.0);
    text(&mut d, [14.0, 3.0], "MARK", 90.0);
    text(&mut d, [14.0, 4.0], "ELONG.", 90.0);
    for (i, (m, q)) in [("S-48", listed.0), ("B-44", listed.1)].into_iter().enumerate() {
        let x = 14.3 + 0.3 * i as f64;
        text(&mut d, [x, 2.0], &q.to_string(), 90.0);
        text(&mut d, [x, 3.0], m, 90.0);
        text(&mut d, [x, 4.0], "3 1/2\"", 90.0);
    }
    text(&mut d, [1.0, -1.5], "TENDON PLACEMENT LAYOUT - POUR 1", 0.0);
    text(&mut d, [1.0, -1.8], "SCALE: 1/8\" = 1'-0\"", 0.0);
    text(&mut d, [14.0, 8.0], "A. SLAB THICKNESS = 5\"", 0.0);
    d
}

/// The forming plan of the whole slab, drawn a quarter turn from the model (12 x 20 page units,
/// 0.25 per foot: 48 ft x 80 ft): perimeter ribs and two crossing interior ribs as dashed pairs
/// (10" = 0.21), footing squares with their marks, a footing schedule in another column order,
/// two pour labels with the joint between them, the slab and rib notes.
fn forming_page() -> Drawing {
    let mut d = Drawing::default();
    let w = 0.21;
    let e = w / 2.0;
    rib(&mut d, [e, 0.0], [e, 20.0], w, &[]);
    rib(&mut d, [12.0 - e, 0.0], [12.0 - e, 20.0], w, &[]);
    rib(&mut d, [0.0, e], [12.0, e], w, &[]);
    rib(&mut d, [0.0, 20.0 - e], [12.0, 20.0 - e], w, &[]);
    rib(&mut d, [6.0, 0.3], [6.0, 19.7], w, &[(9.5, 10.1)]);
    rib(&mut d, [0.3, 10.0], [11.7, 10.0], w, &[(5.5, 6.1)]);
    // Footings: 3'-0" squares (0.75) and a 4'-0" one (1.0), each mark inside its square.
    for (c, s, m) in [([1.0, 1.0], 0.75, "F2A"), ([8.0, 15.0], 0.75, "F2A"), ([4.0, 7.0], 1.0, "P5.0")] {
        let h = s / 2.0;
        closed(&mut d, &[[c[0] - h, c[1] - h], [c[0] + h, c[1] - h], [c[0] + h, c[1] + h], [c[0] - h, c[1] + h]]);
        text(&mut d, [c[0] - 0.8 * H * m.len() as f64 / 2.0, c[1] - H / 2.0], m, 0.0);
    }
    // The schedule: QTY, MARK, SIZE, REINFORCEMENT (two lines in a row).
    text(&mut d, [14.0, 18.0], "FOOTING SCHEDULE - POUR 1", 0.0);
    for (x, t) in [(14.0, "QTY"), (14.6, "MARK"), (15.6, "SIZE"), (17.8, "REINFORCEMENT")] {
        text(&mut d, [x, 17.7], t, 0.0);
    }
    for (y, q, m, s, r) in [
        (17.4, "2", "F2A", "3'-0\" X 3'-0\" X 1'-6\"", "#5 @ 12\" EW BOT."),
        (17.0, "1", "F5.0/P5.0", "5'-0\" X 5'-0\" X 2'-0\"", "#6 @ 10\" EW BOT."),
    ] {
        text(&mut d, [14.0, y], q, 0.0);
        text(&mut d, [14.6, y], m, 0.0);
        text(&mut d, [15.6, y], s, 0.0);
        text(&mut d, [17.8, y], r, 0.0);
        text(&mut d, [17.8, y - 0.12], "#4 CHAIRS @ 4'-0\" STANDEE", 0.0);
    }
    // A detail callout of the same footing is no footing on the plan.
    text(&mut d, [14.0, 5.0], "(F2A)", 0.0);
    text(&mut d, [5.7, 5.0], "POUR 1", 0.0);
    text(&mut d, [5.7, 15.0], "POUR 2", 0.0);
    line(&mut d, [0.0, 11.0], [12.0, 11.0]);
    text(&mut d, [2.0, 3.0], "6\" THICK SLAB ON GRADE", 0.0);
    text(&mut d, [2.0, 12.0], "12\" WIDE X 30\" DEEP RIBS", 0.0);
    text(&mut d, [1.0, -1.0], "FOUNDATION REINFORCEMENT PLAN", 0.0);
    text(&mut d, [1.0, -1.3], "SCALE - 1/8\"=1'-0\"", 0.0);
    d
}

/// The model's floor: 80 ft along x, 48 ft along y (inches), less a 10 ft x 8 ft notch at the
/// lower right.
fn floor() -> Vec<Vec<Vec2>> {
    vec![[[0.0, 0.0], [840.0, 0.0], [840.0, 96.0], [960.0, 96.0], [960.0, 576.0], [0.0, 576.0]].iter().map(|p| Vec2::new(p[0], p[1])).collect()]
}

#[test]
fn rules_parse_with_working_tolerances() {
    let r = rules();
    let k = &r.text_height_units;
    for v in [k.identifier_reach, k.tendon_min_length, k.dash_gap, k.rib_pair_max, k.rib_join_gap, k.footing_reach, k.table_rows, r.fit.min_inside] {
        assert!(v > 0.0);
    }
    assert!(r.min_identifiers > 0 && !r.file_words.is_empty() && !r.basis.default_slab.is_empty() && r.rib_default.depth_in > 0.0);
}

#[test]
fn printed_values_parse() {
    assert_eq!(length_in("2'-6\""), Some(30.0));
    assert_eq!(length_in("0'-11\""), Some(11.0));
    assert_eq!(length_in("3'-6 1/2\""), Some(42.5));
    assert_eq!(length_in("4'"), Some(48.0));
    assert_eq!(length_in("abc"), None);
    assert_eq!(size_of("3'-0\" X 3'-0\" X 1'-6\""), Some([36.0, 36.0, 18.0]));
    assert_eq!(identifiers("(62)(63)"), Some(vec![62, 63]));
    assert_eq!(identifiers("(TYP.)"), None);
    assert!(tendon_mark("S-40") && tendon_mark("B-112A") && !tendon_mark("F2A") && !tendon_mark("2-#4"));
    assert_eq!(footing_marks("F2B/P2B"), Some(vec!["F2B".to_string(), "P2B".to_string()]));
    assert_eq!(footing_marks("SECTION-3"), None);
    assert_eq!(scale_of("SCALE: 1/8\" = 1'-0\""), Some(0.125));
    assert_eq!(scale_of("SCALE - 1\"=1'-0\""), Some(1.0));
    let words = vec!["POUR".to_string()];
    assert_eq!(pour_of("TENDON LAYOUT, AREA A , POUR 1", &words).as_deref(), Some("1"));
    assert_eq!(pour_of("FOOTING SCHEDULE: POUR 2", &words).as_deref(), Some("2"));
}

#[test]
fn a_tendon_layout_reads_each_drawn_tendon_its_mark_and_the_strand_list() {
    let rd = read_page(&tendon_page((4, 3)), "PT p.1").expect("a design page");
    let p = &rd.page;
    assert_eq!(p.kind, "tendon_layout");
    assert_eq!(p.pour, "1");
    assert_eq!(p.tendons.len(), 7, "{:?}", p.tendons);
    assert!(p.tendons.iter().all(|t| t.path.len() == 2), "{:?}", p.tendons);
    assert_eq!(p.listed_tendons, 7);
    // Labelled or not, each takes its mark, and its kind by the legend.
    let ups: Vec<&DesignTendon> = p.tendons.iter().filter(|t| t.number <= 4).collect();
    assert!(ups.iter().all(|t| t.mark == "S-48" && t.kind == "slab"), "{ups:?}");
    let across: Vec<&DesignTendon> = p.tendons.iter().filter(|t| t.number > 4).collect();
    assert!(across.iter().all(|t| t.mark == "B-44" && t.kind == "beam"), "{across:?}");
    // Tendon 1 is the line at x = 1.5.
    let t1 = p.tendons.iter().find(|t| t.number == 1).expect("tendon 1");
    assert!(t1.path.iter().all(|q| (q[0] - 1.5).abs() < 1e-6), "{t1:?}");
    assert!((p.plan[2] - p.plan[0] - 11.0).abs() < 1e-6 && (p.plan[3] - p.plan[1] - 12.0).abs() < 1e-6, "{:?}", p.plan);
    assert_eq!(p.scale_in_per_ft, 0.125);
    assert_eq!(rd.slab.map(|s| s.0), Some(5.0));
    assert!(rd.notes.is_empty(), "{:?}", rd.notes);
    // A strand list that disagrees with the drawing is said.
    let rd = read_page(&tendon_page((5, 3)), "PT p.1").expect("a design page");
    assert_eq!(rd.page.listed_tendons, 8);
    assert!(rd.notes.iter().any(|n| n.contains("8 tendons")), "{:?}", rd.notes);
}

#[test]
fn a_forming_plan_reads_its_ribs_footings_schedule_pours_and_sections() {
    let rd = read_page(&forming_page(), "FD p.2").expect("a design page");
    let p = &rd.page;
    assert_eq!(p.kind, "foundation_plan");
    assert!(p.tendons.is_empty());
    // Four perimeter ribs and the two interior ones, each joined across the crossing.
    assert_eq!(p.ribs.len(), 6, "{:?}", p.ribs);
    assert!(p.ribs.iter().all(|r| (r.width - 0.21).abs() < 0.01), "{:?}", p.ribs);
    let interior = p.ribs.iter().filter(|r| r.path.iter().all(|q| (q[0] - 6.0).abs() < 1e-6)).count();
    assert_eq!(interior, 1);
    assert!((p.plan[0]).abs() < 0.02 && (p.plan[2] - 12.0).abs() < 0.02 && (p.plan[3] - 20.0).abs() < 0.02, "{:?}", p.plan);
    // The schedule, read in its own column order, rows of two lines.
    assert_eq!(rd.schedules.len(), 2, "{:?}", rd.schedules);
    let a = rd.schedules.iter().find(|s| s.marks == ["F2A"]).expect("F2A");
    assert_eq!((a.qty, a.size_in, a.pour.as_str()), (2, [36.0, 36.0, 18.0], "1"));
    assert!(a.reinforcement.contains("EW BOT") && a.reinforcement.contains("STANDEE"), "{}", a.reinforcement);
    let b = rd.schedules.iter().find(|s| s.marks == ["F5.0", "P5.0"]).expect("F5.0/P5.0");
    assert_eq!((b.qty, b.size_in), (1, [60.0, 60.0, 24.0]));
    // The plan's marks at their squares; the schedule's cells and the detail callout aren't.
    assert_eq!(p.footings.len(), 3, "{:?}", p.footings);
    assert!(p.footings.iter().all(|f| f.on_symbol), "{:?}", p.footings);
    let p4 = p.footings.iter().find(|f| f.mark == "P5.0").expect("P5.0");
    assert!(dist(p4.at, [4.0, 7.0]) < 1e-6);
    assert_eq!(p.pour_labels.iter().map(|l| l.mark.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    assert_eq!(p.joints.len(), 1);
    assert_eq!(rd.slab.map(|s| s.0), Some(6.0));
    assert_eq!(rd.rib.map(|r| (r.0, r.1)), Some((12.0, 30.0)));
}

#[test]
fn the_forming_plan_alone_is_turned_onto_the_floor_and_split_at_its_joint() {
    let design = combine(vec![read_page(&forming_page(), "FD p.2").expect("page")]);
    let pl = place(&design, "1", &floor(), 12.0).expect("placed");
    // A quarter turn the notch decides: page (1, 1) is the floor's upper left.
    let f: Vec<&ConcreteElement> = pl.elements.iter().filter(|e| e.kind == "footing").collect();
    assert_eq!(f.len(), 3, "{:?}", pl.notes);
    let first = f.iter().find(|e| (e.min[0] + e.max[0]) / 2.0 < 100.0).expect("the footing at page (1, 1)");
    let c = [(first.min[0] + first.max[0]) / 2.0, (first.min[1] + first.max[1]) / 2.0];
    assert!(dist(c, [48.0, 528.0]) < 1.0, "{c:?}");
    assert!((first.max[0] - first.min[0] - 36.0).abs() < 1e-6 && first.depth_in == 18.0);
    let p4 = f.iter().find(|e| e.id.contains("P5.0")).expect("P5.0");
    assert!((p4.max[0] - p4.min[0] - 60.0).abs() < 1e-6 && p4.depth_in == 24.0, "{p4:?}");
    // Ribs at the note's section, on their lines.
    let ribs: Vec<&ConcreteElement> = pl.elements.iter().filter(|e| e.kind == "grade_beam").collect();
    assert_eq!(ribs.len(), 6);
    assert!(ribs.iter().all(|r| r.width_in == 12.0 && r.depth_in == 30.0));
    // The interior rib across page y = 10 is the floor's x = 480.
    assert!(ribs.iter().any(|r| r.path.iter().all(|q| (q[0] - 480.0).abs() < 1.0)), "{ribs:?}");
    // Two pours, cut at the joint (page y = 11: the floor's x = 528).
    assert_eq!(pl.pours.len(), 2);
    let area = |pp: &PlacedPour| pp.polys.iter().map(|p| cadaddy_geom::shoelace(p).abs()).sum::<f64>();
    let one = pl.pours.iter().find(|p| p.name == "1").expect("pour 1");
    let two = pl.pours.iter().find(|p| p.name == "2").expect("pour 2");
    assert!((area(one) - 528.0 * 576.0).abs() < 1.0, "{}", area(one));
    assert!((area(two) - (432.0 * 576.0 - 120.0 * 96.0)).abs() < 1.0, "{}", area(two));
    assert_eq!(f.iter().filter(|e| e.pour == "1").count(), 2);
}

#[test]
fn a_pours_tendon_layout_goes_into_its_corner_with_its_drawn_tendons() {
    let design = combine(vec![read_page(&forming_page(), "FD p.2").expect("page"), read_page(&tendon_page((4, 3)), "PT p.1").expect("page")]);
    let pl = place(&design, "1", &floor(), 12.0).expect("placed");
    let one = pl.pours.iter().find(|p| p.name == "1").expect("pour 1");
    assert_eq!(one.tendons.len(), 7);
    assert_eq!(one.listed, 7);
    // Tendon 1 (page x = 1.5) runs the floor's height at x = 72; the beam tendons across pour 1.
    let t1 = one.tendons.iter().find(|t| t.number == 1).expect("tendon 1");
    assert!(t1.path.iter().all(|q| (q.x - 72.0).abs() < 1.0), "{t1:?}");
    let ys: Vec<f64> = t1.path.iter().map(|q| q.y).collect();
    assert!(ys.iter().any(|y| y.abs() < 1.0) && ys.iter().any(|y| (y - 576.0).abs() < 1.0), "{ys:?}");
    for t in one.tendons.iter().filter(|t| t.kind == "beam") {
        assert!(t.path.iter().all(|q| q.x > -1.0 && q.x < 529.0), "{t:?}");
    }
    // Pour 2 has no layout of its own: no tendons drawn for it.
    let two = pl.pours.iter().find(|p| p.name == "2").expect("pour 2");
    assert!(two.tendons.is_empty());
}

#[test]
fn nothing_to_read_or_place_is_none_never_a_panic() {
    assert!(read_page(&Drawing::default(), "x").is_none());
    let mut d = Drawing::default();
    line(&mut d, [f64::NAN, 0.0], [1.0, f64::INFINITY]);
    text(&mut d, [f64::NAN, 1.0], "(1)", 0.0);
    text(&mut d, [0.0, 0.0], "(2)", 0.0);
    let _ = read_page(&d, "x");
    let mut design = FoundationDesign::default();
    assert!(place(&design, "1", &floor(), 12.0).is_none());
    design.pages.push(DesignPage { plan: [0.0, 0.0, f64::NAN, 1e300], pour: "1".into(), ..DesignPage::default() });
    design.pages.push(DesignPage { plan: [0.0, 0.0, 0.0, 0.0], ..DesignPage::default() });
    let _ = place(&design, "1", &floor(), 12.0);
    let _ = place(&design, "1", &[], f64::NAN);
}

#[test]
fn an_identifier_with_no_line_found_takes_its_neighbours_line() {
    let mut d = tendon_page((5, 3));
    // Tendon 8's identifier past the slab's edge where no line was drawn (a broken line).
    text(&mut d, [7.85, -0.35], "(8)", 0.0);
    let rd = read_page(&d, "PT p.1").expect("a design page");
    let p = &rd.page;
    assert_eq!(p.tendons.len(), 8);
    let t8 = p.tendons.iter().find(|t| t.number == 8).expect("tendon 8");
    assert!(t8.derived, "{t8:?}");
    assert!(t8.path.iter().all(|q| (q[0] - 7.97).abs() < 0.05), "{t8:?}");
    assert_eq!(t8.mark, "S-48");
    assert!(rd.notes.iter().any(|n| n.contains("derived")), "{:?}", rd.notes);
    assert!(p.tendons.iter().filter(|t| t.number != 8).all(|t| !t.derived));
}
