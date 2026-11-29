use super::*;
use crate::cmd::readers::ReadDevice;
use cadaddy_doc::{Drawing, Entity, EntityKind, Line};
use cadaddy_geom::Vec3;
use cadaddy_mepfix::fixture_schedule::{FixtureSchedule, ScheduledFixture};
use cadaddy_walk3d::MepRun;

/// One room (inches) walled by 2x4 partitions (4.5 in with their board) drawn as line pairs on
/// the wall layer: inside 0..200 x 0..150. A lavatory (20 in deep) against the south wall,
/// cold and hot water and the vent over the ceiling 5 ft into the room, the waste main under
/// the floor.
fn lavatory_room() -> (crate::Session, cadaddy_walk3d::BuildingSpec, Vec<ReadDevice>, FixtureSchedule) {
    let mut d = Drawing::default();
    let mut rect = |(x0, y0): (f64, f64), (x1, y1): (f64, f64)| {
        for (a, b) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
            let h = cadaddy_doc::Handle(d.handseed.max(0x100));
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        }
    };
    rect((-4.5, -4.5), (204.5, 154.5));
    rect((0.0, 0.0), (200.0, 150.0));
    let mut s = crate::Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "region": [-300, -300, 600, 600]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "P-1"}],
        "wall_types": [{"name": "P-1", "thickness_in": 4.5}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap_or_else(|e| panic!("{e}"));
    let (mut sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
    for name in ["CW", "HW", "SAN", "V"] {
        sp.mep.systems.push(
            serde_json::from_value(json!({"name": name, "kind": "pipe", "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
    }
    for (system, y, size, bottom) in [("CW", 60.0, 1.0, 9.3), ("HW", 66.0, 0.75, 9.3), ("V", 54.0, 2.0, 9.2), ("SAN", 40.0, 3.0, -0.8)] {
        sp.mep.runs.push(
            serde_json::from_value::<MepRun>(json!({
                "system": system, "level": "Level 2", "points": [[10.0, y], [190.0, y]], "size_in": [size, 0.0], "bottoms_ft": [bottom],
            }))
            .unwrap_or_else(|e| panic!("{e}")),
        );
    }
    let devices = vec![ReadDevice {
        tag: "L-1".into(),
        at: [60.0, 10.0],
        kind: "plumbing fixture".into(),
        level: "Level 2".into(),
        handle: "7B".into(),
        ..ReadDevice::default()
    }];
    let sch = FixtureSchedule {
        rows: vec![ScheduledFixture { tag: "L-1".into(), fixture: "LAVATORY".into(), ..ScheduledFixture::default() }],
        ..FixtureSchedule::default()
    };
    (s, sp, devices, sch)
}

#[test]
fn a_lavatorys_legs_stand_in_the_partition_its_plan_draws_not_at_its_middle() {
    let (s, mut sp, devices, sch) = lavatory_room();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let n0 = sp.mep.runs.len();
    let out = fixture_legs_step(
        &mut job,
        Some(d),
        &mut sp,
        &BuildingFootprint::none(),
        &devices,
        &[],
        Some(&sch),
        &[],
        &crate::cmd::plumbing::DrainSlopes::default(),
    );
    let legs: Vec<&MepRun> = sp.mep.runs.iter().skip(n0).filter(|r| r.top_ft.is_some() && r.points.len() == 1).collect();
    assert_eq!(legs.len(), 4, "{out} {legs:?}");
    // CHECK: every vertical leg stands in the south partition (its middle line at y -2.25),
    // none at the lavatory's middle 10 in into the room.
    for r in &legs {
        let p = r.points[0];
        assert!((-4.5..=0.0).contains(&p[1]) && (55.0..=65.0).contains(&p[0]), "{} leg at {p:?}, not in the wall: {out}", r.system);
    }
    assert_eq!(out["in_wall"], 4, "{out}");
    assert_eq!(out["free_standing"], 0, "{out}");
    // The finding says where they stand and why.
    let findings: Vec<&str> = job.findings.iter().map(|f| f.why.as_str()).collect();
    assert!(findings.iter().any(|f| f.contains("in the wall behind their fixture") && f.contains("stud cavity")), "{findings:?}");
}

#[test]
fn a_pipe_the_build_inferred_passes_no_panels_dedicated_space() {
    let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    for (name, kind) in [("CW", "pipe"), ("SA", "duct")] {
        sp.mep.systems.push(
            serde_json::from_value(json!({"name": name, "kind": kind, "layer": name, "size_in": [1.0, 0.0], "bottom_ft": 0.0}))
                .unwrap_or_else(|e| panic!("{e}")),
        );
    }
    let run = |system: &str, points: Vec<[f64; 2]>, top: Option<f64>| -> MepRun {
        serde_json::from_value(
            json!({"system": system, "level": "Level 2", "points": points, "size_in": [1.0, 0.0], "bottoms_ft": [1.75], "top_ft": top}),
        )
        .unwrap_or_else(|e| panic!("{e}"))
    };
    // A drawn cold water line, a fixture's inferred leg, an inferred duct.
    sp.mep.runs.push(run("CW", vec![[0.0, 0.0], [120.0, 0.0]], None));
    let mut leg = run("CW", vec![[24.0, 0.0]], Some(9.0));
    leg.height_source = format!("{} L-1 CW from its rough-in 21 in to its run)", super::super::plumbing::LEG_SOURCE);
    super::super::provenance::set_run(&mut leg, cadaddy_walk3d::Made::Inferred, "trade practice");
    sp.mep.runs.push(leg);
    let mut duct = run("SA", vec![[0.0, 24.0], [120.0, 24.0]], None);
    super::super::provenance::set_run(&mut duct, cadaddy_walk3d::Made::Inferred, "trade practice");
    sp.mep.runs.push(duct);
    let low = dedicated_space_runs(&sp, 12.0);
    let paths: Vec<usize> = low.get("level 2").into_iter().flatten().map(|(_, p)| p.len()).collect();
    // The drawn pipe and the duct count; the inferred leg moves for a panel, never the panel.
    assert_eq!(paths, [2, 2], "{low:?}");
}

/// A fixture's legs are the services its schedule row fills (Q6877): a lavatory whose row leaves
/// its hot water blank (`—`) gets none; a floor sink whose row fills only a 1/2" cold water (its
/// trap primer) gets that and its waste (kept by the code where the row leaves it blank), no vent
/// and no hot water; a row that fills no connection column takes its kind's lines.
#[test]
fn a_fixtures_legs_are_the_services_its_schedule_row_fills() {
    let (s, mut sp, _, _) = lavatory_room();
    let device = |tag: &str, x: f64, handle: &str| ReadDevice {
        tag: tag.into(),
        at: [x, 10.0],
        kind: "plumbing fixture".into(),
        level: "Level 2".into(),
        handle: handle.into(),
        ..ReadDevice::default()
    };
    let devices = vec![device("L-1", 40.0, "7B"), device("FS-4", 100.0, "7C"), device("X-2", 160.0, "7D")];
    let row = |tag: &str, fixture: &str, cells: &[(&str, &str)]| ScheduledFixture {
        tag: tag.into(),
        fixture: fixture.into(),
        connections: cells.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
        ..ScheduledFixture::default()
    };
    let sch = FixtureSchedule {
        rows: vec![
            row("L-1", "LAVATORY", &[("waste", "1-1/2\""), ("vent", "1-1/4\""), ("cw", "1/2\""), ("hw", "—")]),
            row("FS-4", "FLOOR SINK", &[("waste", "-"), ("vent", "-"), ("cw", "1/2\""), ("hw", "N/A")]),
            row("X-2", "SERVICE BASIN", &[]),
        ],
        headers: vec!["MARK".into(), "FIXTURE".into(), "W".into(), "V".into(), "CW".into(), "HW".into()],
        ..FixtureSchedule::default()
    };
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
    let n0 = sp.mep.runs.len();
    let out = fixture_legs_step(
        &mut job,
        Some(d),
        &mut sp,
        &BuildingFootprint::none(),
        &devices,
        &[],
        Some(&sch),
        &[],
        &crate::cmd::plumbing::DrainSlopes::default(),
    );
    let mut by_system: BTreeMap<String, usize> = BTreeMap::new();
    for r in sp.mep.runs.iter().skip(n0).filter(|r| r.top_ft.is_some() && r.points.len() == 1) {
        *by_system.entry(r.system.clone()).or_default() += 1;
    }
    let want: BTreeMap<String, usize> = [("CW", 3), ("HW", 1), ("SAN", 3), ("V", 2)].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    // (Before: the lavatory's hot water leg, the floor sink's cold water missed: CW 2, HW 2.)
    assert_eq!(by_system, want, "{out}");
    // The log names which fixtures took their row's services and which their kind's, and why.
    let sv = &out["services"];
    assert_eq!(sv["by_schedule_row"]["tags"], json!(["FS-4", "L-1"]), "{out}");
    assert_eq!(sv["by_kind_no_row_connections"]["tags"], json!(["X-2"]), "{out}");
    assert_eq!(sv["no_connection_blank_cell"], json!(["L-1 HW"]), "{out}");
    assert_eq!(sv["added_by_row"], json!(["FS-4 CW"]), "{out}");
    assert_eq!(sv["kept_by_code_blank_cell"], json!(["FS-4 SAN"]), "{out}");
    assert!(sv["kept_basis"].as_str().is_some_and(|b| b.contains("IPC 301.3")), "{out}");
}
