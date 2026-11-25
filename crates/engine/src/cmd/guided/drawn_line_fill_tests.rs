//! Q6883: a line a plan of a level draws is inferred there only as each fixture's leg and arm; a
//! fixture farther from its line is asked about, one outside the building is piped not at all.
use super::*;
use crate::cmd::readers::ReadDevice;
use cadaddy_mepfix::fixture_schedule::{FixtureSchedule, ScheduledFixture};
use cadaddy_walk3d::{BuildingSpec, MepRun};

fn run(system: &str, points: Vec<[f64; 2]>) -> MepRun {
    serde_json::from_value(json!({
        "system": system, "level": "Level 1", "points": points, "size_in": [2.0, 0.0],
        "bottoms_ft": vec![9.0; points.len().saturating_sub(1).max(1)], "source_sheet": "P-101",
    }))
    .unwrap_or_else(|e| panic!("{e}"))
}

fn lavatory(at: [f64; 2]) -> ReadDevice {
    // (Read off a plan that names its level by its number alone.)
    ReadDevice { tag: "L-1".into(), at, kind: "plumbing fixture".into(), level: "1".into(), handle: "1A".into(), ..ReadDevice::default() }
}

fn schedule() -> FixtureSchedule {
    FixtureSchedule {
        rows: vec![ScheduledFixture { tag: "L-1".into(), fixture: "LAVATORY".into(), ..ScheduledFixture::default() }],
        ..FixtureSchedule::default()
    }
}

/// A one-storey building 50 x 33 ft (inches), whose plumbing plan draws its water, waste and vent
/// along its south wall (y 0); four lavatories: one 5 ft off the lines, one 12 ft off them (in a
/// fixture's connection reach, past the longest arm), one 25 ft off them, one read 49 ft south of
/// the building.
fn job() -> (BuildingSpec, Vec<ReadDevice>) {
    let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
    sp.levels = serde_json::from_value(json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0}])).unwrap_or_else(|e| panic!("{e}"));
    sp.shells.insert("Level 1".into(), vec![[-12.0, -12.0, 612.0, 400.0]]);
    sp.mep.runs = ["CW", "HW", "SAN", "V"].iter().map(|s| run(s, vec![[0.0, 0.0], [600.0, 0.0]])).collect();
    (sp, vec![lavatory([120.0, 60.0]), lavatory([450.0, 144.0]), lavatory([300.0, 300.0]), lavatory([120.0, -600.0])])
}

/// The plumbing build's fill-in passes in their order, each fixture's legs last.
fn fill(sp: &mut BuildingSpec, devices: &[ReadDevice], fp: &BuildingFootprint) -> (GuidedJob, Value, Value) {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let sch = schedule();
    let none: BTreeMap<String, (String, String)> = BTreeMap::new();
    let inferred = infer_missing_water(&mut job, sp, fp, &[], &none, devices, &[], Some(&sch), &[]);
    let _ = fill_in_rest(&mut job, sp, fp, devices, &[], Some(&sch), &[]);
    let legs = fixture_legs_step(&mut job, None, sp, fp, devices, &[], Some(&sch), &[], &crate::cmd::plumbing::DrainSlopes::default());
    (job, inferred, legs)
}

/// Whether an inferred run of `sp` comes within a foot of `p`.
fn piped_to(sp: &BuildingSpec, p: [f64; 2]) -> bool {
    sp.mep.runs.iter().filter(|r| r.made == cadaddy_walk3d::Made::Inferred).any(|r| r.points.iter().any(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 12.0))
}

#[test]
fn a_line_the_plan_draws_is_inferred_only_as_each_fixtures_leg_and_arm() {
    let (mut sp, devices) = job();
    let fp = BuildingFootprint::of(&cadaddy_doc::Drawing::default(), &sp);
    assert_eq!(fp.outside_ft("Level 1", [120.0, 60.0]), None);
    assert!(fp.outside_ft("1", [120.0, -600.0]).is_some_and(|ft| ft > 40.0), "the storey's footprint by its number too");
    let (_, inferred, legs) = fill(&mut sp, &devices, &fp);
    // Nothing invented to the lavatory 25 ft from its lines (before: 25 ft branches of each from
    // the lines, 150 ft reach), nor to the one outside the building (before: 50 ft branches).
    assert!(!piped_to(&sp, [300.0, 300.0]), "no branch invented to a fixture 25 ft from what the plan draws: {inferred}");
    assert!(!piped_to(&sp, [450.0, 144.0]), "nor a 12-ft arm: {inferred}");
    assert!(!piped_to(&sp, [120.0, -600.0]), "no pipe to a fixture outside the building: {inferred}");
    assert_eq!(inferred["Level 1"]["outside"], json!(["L-1 (49 ft out)"]), "{inferred}");
    // The near one: its legs and 5-ft arms to the drawn lines.
    assert!(piped_to(&sp, [120.0, 60.0]), "{legs}");
    assert_eq!(legs["arms"], json!(4), "one arm per line: {legs}");
    let report = inferred_pipe_report(&sp);
    let h = report["horizontal_ft"].as_f64().unwrap_or(f64::NAN);
    assert!((19.0..=21.0).contains(&h), "four 5-ft arms, nothing else level: {report}");
    assert_eq!(report["horizontal_by_reason"], json!({"fixture arm": h}), "{report}");
    assert!(report["vertical_ft"].as_f64().is_some_and(|v| v > 0.0), "the legs: {report}");
    // The far ones asked about, one RFI per line of their level.
    assert_eq!(legs["beyond_arm"], json!(8), "{legs}");
    let asked: Vec<&cadaddy_walk3d::Rfi> = sp.rfis.iter().filter(|r| r.topic == FAR_FROM_RUN_TOPIC).collect();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(
        asked.iter().all(|r| r.level == "Level 1"
            && r.issue.starts_with("2 ")
            && r.issue.contains("L-1 (12 ft off), L-1 (none in reach)")
            && r.issue.contains("within 10 ft")),
        "{asked:?}"
    );
    // A rerun asks the same RFIs, not new ones.
    let n = sp.rfis.len();
    let (mut again, _) = job();
    again.rfis = sp.rfis.clone();
    let _ = fill(&mut again, &devices, &fp);
    assert_eq!(again.rfis.len(), n);
}

#[test]
fn a_line_no_plan_of_the_level_draws_is_still_inferred_from_the_nearest_pipe() {
    // The plan draws only the waste: water and vent are inferred from the nearest pipe of theirs.
    let (mut sp, devices) = job();
    sp.mep.runs.retain(|r| r.system == "SAN");
    // The building's water and vent come down a riser at its west end (a stack draws no routing).
    for sys in ["CW", "HW", "V"] {
        let mut r = run(sys, vec![[0.0, 360.0]]);
        r.top_ft = Some(30.0);
        sp.mep.runs.push(r);
    }
    let (_, inferred, _) = fill(&mut sp, &devices, &BuildingFootprint::none());
    let ft = &inferred["Level 1"]["ft"];
    for sys in ["CW", "HW", "V"] {
        assert!(ft[sys].as_f64().is_some_and(|f| f > 20.0), "{sys} filled in: {inferred}");
    }
    assert!(ft.get("SAN").is_none(), "the drawn waste is not: {inferred}");
    // The waste of the two lavatories it passes farther off than a fixture's connection reaches.
    assert_eq!(inferred["Level 1"]["drawn_left_to_legs"], json!(2), "{inferred}");
}

/// A service a fixture's schedule row leaves blank is asked about nowhere (Q6877): with no water
/// drawn on the floor, the lavatory whose row fills its hot water is asked for it, the cold-only
/// one whose row's hot water cell is `-` is not (its cold water still is).
#[test]
fn a_service_the_fixtures_row_leaves_blank_is_not_asked_for() {
    let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
    sp.levels = serde_json::from_value(json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0}])).unwrap_or_else(|e| panic!("{e}"));
    sp.shells.insert("Level 1".into(), vec![[-12.0, -12.0, 612.0, 400.0]]);
    sp.mep.runs = ["SAN", "V"].iter().map(|s| run(s, vec![[0.0, 0.0], [600.0, 0.0]])).collect();
    let mut cold_only = lavatory([300.0, 30.0]);
    cold_only.tag = "L-2".into();
    cold_only.handle = "1B".into();
    let devices = vec![lavatory([120.0, 30.0]), cold_only];
    let row = |tag: &str, hw: &str| ScheduledFixture {
        tag: tag.into(),
        fixture: "LAVATORY".into(),
        connections: [("waste", "1-1/2\""), ("vent", "1-1/4\""), ("cw", "1/2\""), ("hw", hw)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..ScheduledFixture::default()
    };
    let sch = FixtureSchedule { rows: vec![row("L-1", "1/2\""), row("L-2", "-")], ..FixtureSchedule::default() };
    let fp = BuildingFootprint::of(&cadaddy_doc::Drawing::default(), &sp);
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    let none: BTreeMap<String, (String, String)> = BTreeMap::new();
    let inferred = infer_missing_water(&mut job, &mut sp, &fp, &[], &none, &devices, &[], Some(&sch), &[]);
    let text = inferred.to_string();
    assert!(text.contains("HW for fixture L-1") && text.contains("CW for fixture L-2"), "{inferred}");
    assert!(!text.contains("HW for fixture L-2"), "a blank cell is no connection, nothing asked: {inferred}");
}
