use super::*;
use crate::cmd::fixturefit::{self, Fit};
use crate::cmd::readers::ReadDevice;
use cadaddy_doc::{Circle, Common, Drawing, EntityKind, LwPolyline, Space};
use cadaddy_geom::{PolyVertex, Vec2, Vec3};
use cadaddy_mepfix::fixture_schedule::{FixtureSchedule, ScheduledFixture};
use cadaddy_walk3d::{BuildingSpec, MepRun};

/// The bath as its architectural plan draws it (inches): a 60 x 30 in tub along x, its back
/// against the wall at y 30, its drain drawn at its west end.
fn plan() -> Drawing {
    let mut d = Drawing::default();
    let common = || Common { layer: "A-FIXTURE".into(), ..Common::default() };
    let v: Vec<PolyVertex> = [[0.0, 0.0], [60.0, 0.0], [60.0, 30.0], [0.0, 30.0]].iter().map(|p| PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
    let _ = d.add(
        &Space::Model,
        common(),
        EntityKind::LwPolyline(LwPolyline { vertices: v, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }),
    );
    let _ = d.add(&Space::Model, common(), EntityKind::Circle(Circle { center: Vec3::new(5.0, 15.0, 0.0), radius: 0.9 }));
    d
}

fn run(system: &str, points: Vec<[f64; 2]>, top: Option<f64>) -> MepRun {
    serde_json::from_value(json!({
        "system": system, "level": "Level 2", "points": points, "size_in": [3.0, 0.0],
        "bottoms_ft": vec![-1.0; points.len().saturating_sub(1).max(1)], "top_ft": top,
    }))
    .unwrap_or_else(|e| panic!("{e}"))
}

fn schedule() -> FixtureSchedule {
    FixtureSchedule {
        rows: vec![ScheduledFixture { tag: "P-3".into(), fixture: "TUB SHOWER".into(), ..ScheduledFixture::default() }],
        ..FixtureSchedule::default()
    }
}

/// The tub read off the plumbing plan (its tag set beside it), fitted onto the drawn tub; the
/// spec holding its tag and `drains` (its floor's drainage); its drain end settled.
fn bath(drains: Vec<MepRun>) -> (BuildingSpec, Vec<ReadDevice>, Vec<Fit>) {
    let d = plan();
    let mut devices = vec![ReadDevice {
        tag: "P-3".into(),
        at: [30.0, 45.0],
        kind: "plumbing fixture".into(),
        level: "Level 2".into(),
        handle: "7A".into(),
        ..ReadDevice::default()
    }];
    let names: BTreeMap<String, String> = [("P-3".to_string(), "TUB SHOWER".to_string())].into();
    let rep = fixturefit::fit_fixtures(&d, &[(0, u64::MAX, "A-201".into())], &names, &mut devices, 12.0, fixturefit::rules());
    assert_eq!(devices[0].at, [30.0, 15.0], "the tub is built on its drawn outline, its point its middle");
    let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
    let mut t = cadaddy_walk3d::tags::ElementTag {
        id: "device:Level 2:2.5,1.25".into(),
        kind: "plumbing_fixture".into(),
        level: "Level 2".into(),
        at_ft: [30.0 / 12.0, 15.0 / 12.0],
        ..Default::default()
    };
    t.set("type", "P-3", "plan");
    sp.tags.push(t);
    sp.mep.runs = drains;
    let mut fits = rep.fits;
    fixturefit::settle_drain_ends(
        &mut fits,
        &sp.mep.runs,
        &super::super::plumbing::drainage_systems(),
        &|a, b| storey_key(a) == storey_key(b),
        12.0,
        fixturefit::rules(),
    );
    (sp, devices, fits)
}

/// The waste arms laid in (inferred, system SAN): each one's end nearest `p`, and its length.
fn arms(sp: &BuildingSpec, before: usize, p: [f64; 2]) -> Vec<(f64, f64)> {
    sp.mep
        .runs
        .iter()
        .skip(before)
        .filter(|r| r.system == "SAN")
        .map(|r| {
            let near = r.points.iter().map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f64::INFINITY, f64::min);
            let len = r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
            (near, len)
        })
        .collect()
}

#[test]
fn a_tubs_waste_arm_runs_from_the_stack_behind_its_drain_end_to_its_drain() {
    // The waste stack (and its vent) in the end wall behind the tub's west end.
    let drains = || vec![run("SAN", vec![[-3.0, 15.0]], Some(9.0)), run("V", vec![[-3.0, 15.0]], Some(9.0))];
    let sch = schedule();
    // As it was: the stack is within the connect reach of the tub's middle, so nothing is
    // laid: the tub has no arm and no trap.
    let (mut sp, devices, _) = bath(drains());
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let n0 = sp.mep.runs.len();
    let _ = fill_in_rest(&mut job, &mut sp, &BuildingFootprint::none(), &devices, &[], Some(&sch), &[]);
    assert!(arms(&sp, n0, [5.0, 15.0]).is_empty(), "the tub's arm was left out: {:?}", &sp.mep.runs[n0..]);
    // Now: its drain is where the plan draws it, and its arm runs there from the stack.
    let (mut sp, devices, fits) = bath(drains());
    let dr = fixturefit::drain_at(&fits, "Level 2", [30.0, 15.0], 0.12, &|a, b| a == b).expect("its drain");
    assert_eq!((dr.at, dr.provenance), ([5.0, 15.0], "drawn"));
    let n0 = sp.mep.runs.len();
    let _ = fill_in_rest(&mut job, &mut sp, &BuildingFootprint::none(), &devices, &fits, Some(&sch), &[]);
    let laid = arms(&sp, n0, [5.0, 15.0]);
    assert_eq!(laid.len(), 1, "one arm: {:?}", &sp.mep.runs[n0..]);
    let (end, len) = laid[0];
    assert!(end <= 3.0, "the arm ends at the tub's drain end: {end:.1} in off");
    assert!(len <= 12.0, "a few inches from the stack: {len:.1} in");
    let arm = &sp.mep.runs[n0];
    assert!(arm.made == cadaddy_walk3d::Made::Inferred && arm.basis.contains("SAN branch to fixture P-3"), "{arm:?}");
    assert_eq!(arm.size_in[0], 1.5, "the tub's trap size, not the stack's: {arm:?}");
}

#[test]
fn a_tubs_arm_from_a_drain_line_out_of_reach_ends_at_its_drain_end_not_its_middle() {
    // The floor's drain line runs along the corridor, 20 ft from the tub, copied from the floor
    // below's plan (no plan of this floor draws its waste, so the fill-in runs: Q6883).
    let drains = || {
        let mut r = run("SAN", vec![[-120.0, -240.0], [600.0, -240.0]], None);
        r.made = cadaddy_walk3d::Made::Derived;
        vec![r]
    };
    let sch = schedule();
    let none: BTreeMap<String, (String, String)> = BTreeMap::new();
    // As it was: the arm to the tub's middle, 30 in along it (25 in from its drain).
    let (mut sp, devices, _) = bath(drains());
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let n0 = sp.mep.runs.len();
    let _ = infer_missing_water(&mut job, &mut sp, &BuildingFootprint::none(), &[], &none, &devices, &[], Some(&sch), &[]);
    let before = arms(&sp, n0, [30.0, 15.0]);
    assert!(!before.is_empty() && before.iter().all(|(end, _)| *end <= 0.5), "the arm went to its middle: {before:?}");
    // Now: to its drain end.
    let (mut sp, devices, fits) = bath(drains());
    let n0 = sp.mep.runs.len();
    let _ = infer_missing_water(&mut job, &mut sp, &BuildingFootprint::none(), &[], &none, &devices, &fits, Some(&sch), &[]);
    let after = arms(&sp, n0, [5.0, 15.0]);
    assert!(!after.is_empty() && after.iter().all(|(end, _)| *end <= 3.0), "every tub arm ends at its drain end: {after:?}");
    // The fill-in leaves it no second waste arm.
    let n1 = sp.mep.runs.len();
    let _ = fill_in_rest(&mut job, &mut sp, &BuildingFootprint::none(), &devices, &fits, Some(&sch), &[]);
    assert!(arms(&sp, n1, [5.0, 15.0]).is_empty(), "{:?}", &sp.mep.runs[n1..]);
    // Its trap's leg stands at its drain, and its water's (its valve on the drain end's wall)
    // there too: none at its middle.
    let n2 = sp.mep.runs.len();
    let _ = fixture_legs_step(
        &mut job,
        None,
        &mut sp,
        &BuildingFootprint::none(),
        &devices,
        &fits,
        Some(&sch),
        &[],
        &crate::cmd::plumbing::DrainSlopes::default(),
    );
    let legs: Vec<&MepRun> = sp.mep.runs.iter().skip(n2).filter(|r| r.top_ft.is_some()).collect();
    let at = |r: &MepRun, p: [f64; 2]| r.points.first().is_some_and(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 1.0);
    assert!(legs.iter().any(|r| r.system == "SAN" && at(r, [5.0, 15.0])), "the waste leg at the drain: {legs:?}");
    assert!(!legs.iter().any(|r| at(r, [30.0, 15.0])), "no leg at the tub's middle: {legs:?}");
}
