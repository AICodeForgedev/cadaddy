use super::*;

/// Q6675: devices the electrical plan draws apart (27 in: beyond the gang reach) that the
/// governing architectural plan letters as one gang under one height note (`S-S` under
/// `48" AFF`, no round symbol) all take that note's height, the architecture's spot (side by side
/// along their wall, the box's per-gang width apart, in the order drawn) and one gang key, which
/// goes into the model; a lone mark, or lettering nearer another note, gangs nothing.
#[test]
fn devices_one_architectural_note_letters_as_one_gang_take_its_height_spot_and_one_gang_key() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework (12' x 24', a cross wall every 4', stubs that tell its ends apart).
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit, and a general note sending locations and heights to the
    // architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 8.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    text(&mut s, [v[0] + 15.0, v[1] + 18.0], "18\" AFF", 4.0);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED TWIN SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's enlarged plan: `S-S` lettered under one `48" AFF` by the east wall
    // between the two switches; a lone `S` under a `44" AFF` by the west wall; and an `S-S`
    // lettered nearer a `40" AFF` by the north stub than the `30" AFF` over it.
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    text(&mut s, [w[0] + 112.0, w[1] + 168.0], "48\" AFF", 4.0);
    text(&mut s, [w[0] + 120.0, w[1] + 161.0], "S-S", 4.0);
    text(&mut s, [w[0] + 10.0, w[1] + 68.0], "44\" AFF", 4.0);
    text(&mut s, [w[0] + 14.0, w[1] + 61.0], "S", 4.0);
    text(&mut s, [w[0] + 104.0, w[1] + 236.0], "30\" AFF", 4.0);
    text(&mut s, [w[0] + 106.0, w[1] + 222.0], "S-S", 4.0);
    text(&mut s, [w[0] + 104.0, w[1] + 217.0], "40\" AFF", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        // (A second room of the type, not drawn on the floor: no fit there, nothing stamped.)
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: "switch".into(),
        at,
        sheet: "E-41".into(),
        level: "T".into(),
        ..Default::default()
    };
    // The electrical plan's switches: a three-way and a dimmer 27 in apart on the east wall, one
    // switch by the west wall, and two by the north stub.
    let mut rec = device("A", [v[0] + 8.0, v[1] + 20.0]);
    rec.kind = "receptacle".into();
    let read = [
        rec,
        device("S3", [v[0] + 136.0, v[1] + 150.0]),
        device("SD", [v[0] + 136.0, v[1] + 177.0]),
        device("S", [v[0] + 8.0, v[1] + 60.0]),
        device("SA", [v[0] + 120.0, v[1] + 216.0]),
        device("SB", [v[0] + 132.0, v[1] + 216.0]),
    ];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    stamped.retain(|d| d.room == "201");
    assert_eq!(stamped.len(), 6, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!(heights.deferring_sheets, ["E-41"], "{heights:?}");
    let get = |tag: &str| stamped.iter().find(|d| d.tag == tag).unwrap_or_else(|| panic!("{tag}: {stamped:?}"));
    // The three-way and the dimmer: one gang under the 48 in note.
    let (s3, sd) = (get("S3"), get("SD"));
    for d in [s3, sd] {
        assert_eq!(d.aff_in, Some(48.0), "{d:?}");
        assert!(d.aff_note.contains("A-77") && d.aff_note.contains("gang of 2"), "{d:?}");
        assert!(d.located.contains("A-77") && d.located.contains("gang of 2"), "{d:?}");
    }
    assert!(!s3.gang.is_empty() && s3.gang == sd.gang, "{s3:?} {sd:?}");
    // Side by side along the east wall at the lettering (about x 125, y 163 on the sheet), the
    // per-gang width apart, the three-way south of the dimmer as drawn.
    let step = super::super::walllayout::box_per_gang_in();
    assert!((s3.at[0] - sd.at[0]).abs() < 1e-6 && (s3.at[0] - 10_125.0).abs() < 3.0, "{s3:?} {sd:?}");
    assert!((sd.at[1] - s3.at[1] - step).abs() < 1e-6, "{s3:?} {sd:?}");
    assert!(((s3.at[1] + sd.at[1]) / 2.0 - 163.0).abs() < 3.0, "{s3:?} {sd:?}");
    // A lone mark: its note, no gang.
    let lone = get("S");
    assert_eq!(lone.aff_in, Some(44.0), "{lone:?}");
    assert!(lone.gang.is_empty(), "{lone:?}");
    // The lettering nearer the 40 in note is its gang, not the 30 in note's.
    let (sa, sb) = (get("SA"), get("SB"));
    assert_eq!((sa.aff_in, sb.aff_in), (Some(40.0), Some(40.0)), "{sa:?} {sb:?}");
    assert!(!sa.gang.is_empty() && sa.gang == sb.gang && sa.gang != s3.gang, "{sa:?} {sb:?}");
    assert_eq!(heights.lettered_gangs, 2, "{heights:?}");
    // Already side by side: the keynote gang step leaves them.
    assert_eq!(gang_together(&mut stamped, 12.0), 0);
    // Into the model: one gang key, from the plan.
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {"levels": [{"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [9000, -100, 12000, 1000], "base": [0, 0]}]}}),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for d in stamped.iter_mut() {
        d.level = "Level 2".into();
    }
    super::super::readers::place_devices(&mut s, &stamped, "test").unwrap_or_else(|e| panic!("{e}"));
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let keys: Vec<&str> = sp.tags.iter().filter_map(|t| t.fields.get("gang_with").filter(|f| f.source == "plan").map(|f| f.value.as_str())).collect();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 2, "{keys:?}");
    // The elements carry it, the plan its source: the gang steps see one key.
    super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
    let found = s.execute("bim.props.find", &json!({"kind": "device"})).unwrap_or_else(|e| panic!("{e}"));
    let got = s.execute("bim.props.get", &json!({"handles": found["handles"]})).unwrap_or_else(|e| panic!("{e}"));
    let els = got["elements"].as_array().cloned().unwrap_or_default();
    let key_of =
        |mark: &str| els.iter().find(|e| e["props"]["type_mark"]["value"] == mark).map(|e| e["props"]["gang_with"].clone()).unwrap_or_default();
    let (k3, kd) = (key_of("S3"), key_of("SD"));
    assert!(k3["value"].as_str().is_some_and(|k| k.contains("gang of 2")) && k3["value"] == kd["value"], "{k3:#} {kd:#}");
    assert_eq!(k3["source"]["kind"], "print", "{k3:#}");
}

#[test]
fn a_plans_lettering_of_several_switch_marks_is_one_gang() {
    assert_eq!(gang_marks("S-S"), Some((2, "switch")));
    assert_eq!(gang_marks("$$"), Some((2, "switch")));
    assert_eq!(gang_marks("$ $ $"), Some((3, "switch")));
    for none in ["S", "SD", "S-O", "48\" AFF", "", "-"] {
        assert_eq!(gang_marks(none), None, "{none}");
    }
}

#[test]
fn a_device_the_architectures_enlarged_plan_dimensions_takes_the_dimensioned_spot_not_its_drawn_symbol() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's linework (12' x 24', a cross wall every 4', stubs that tell its ends apart).
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit with a receptacle by the west wall (its own "18\" AFF"
    // by it) and a switch by the east wall, and a general note sending locations and heights
    // to the architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    s.execute("circle", &json!({"center": [v[0] + 8.0, v[1] + 20.0], "radius": 4.0})).unwrap();
    text(&mut s, [v[0] + 15.0, v[1] + 18.0], "18\" AFF", 4.0);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED TWIN SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's enlarged plan of the unit: the receptacle 40 in further north on its
    // wall ("44\" AFF"), the switch 20 in further north on its wall ("38\" AFF"), and a noted
    // symbol on the south wall nearer the receptacle than its own symbol is (another wall's).
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    for (c, note, at) in
        [([8.0, 60.0], "44\" AFF", [15.0, 58.0]), ([136.0, 150.0], "38\" AFF", [112.0, 148.0]), ([40.0, 8.0], "60\" AFF", [48.0, 10.0])]
    {
        s.execute("circle", &json!({"center": [w[0] + c[0], w[1] + c[1]], "radius": 4.0})).unwrap();
        text(&mut s, [w[0] + at[0], w[1] + at[1]], note, 4.0);
    }
    // Q6605: a dimension string west of the unit from the south wall's face to the
    // receptacle's symbol says 5'-6": the symbol (drawn 60 in up) is 6 in short of its spot.
    let dl = w[0] - 30.0;
    line(&mut s, [dl, w[1] - 3.0], [dl, w[1] + 63.0]);
    for y in [0.0, 60.0] {
        line(&mut s, [dl - 1.5, w[1] + y - 1.5], [dl + 1.5, w[1] + y + 1.5]);
        line(&mut s, [dl - 3.0, w[1] + y], [w[0] - 2.0, w[1] + y]);
    }
    line(&mut s, [w[0] - 2.0, w[1] + 60.0], [w[0] + 3.0, w[1] + 60.0]);
    s.execute("text", &json!({"at": [dl - 1.0, w[1] + 22.0], "text": "5'-6\"", "height": 4.0, "rotation": 90.0})).unwrap();
    // A microwave's receptacle symbol right by the switch, its note a label line over the
    // height with the leader from the label (a tick by the label, then down to the symbol):
    // an appliance's height, never the switch's.
    s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + 125.0], "radius": 4.0})).unwrap();
    text(&mut s, [w[0] + 60.0, w[1] + 140.0], "MICROWAVE", 4.0);
    text(&mut s, [w[0] + 60.0, w[1] + 133.6], "65\" AFF", 4.0);
    s.execute("pline", &json!({"vertices": [[w[0] + 132.0, w[1] + 125.0], [w[0] + 52.0, w[1] + 142.0], [w[0] + 59.6, w[1] + 142.0]]})).unwrap();
    // A reading of strokes as a giant "44\" AFF" by the north wall: no note.
    text(&mut s, [w[0] + 70.0, w[1] + 270.0], "44\" AFF", 40.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - TWIN SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    // Its interior elevation of the east wall (seen from inside: the north end at its left):
    // the faceplates of the switch and of the microwave's receptacle, and the wall luminaire's
    // bar 60 in up, 88 in from the north end, its tag's leader on it.
    let el = [xa + 1000.0, 200.0];
    for (a, b) in [
        ((0.0, 0.0), (288.0, 0.0)),
        ((288.0, 0.0), (288.0, 96.0)),
        ((288.0, 96.0), (0.0, 96.0)),
        ((0.0, 96.0), (0.0, 0.0)),
        ((20.0, 30.0), (60.0, 30.0)),
    ] {
        line(&mut s, [el[0] + a.0, el[1] + a.1], [el[0] + b.0, el[1] + b.1]);
    }
    s.execute("circle", &json!({"center": [el[0] - 12.0, el[1]], "radius": 3.0})).unwrap();
    text(&mut s, [el[0] - 20.0, el[1] + 4.0], "F.F.", 2.5);
    let boxed = |s: &mut crate::Session, c: [f64; 2], w: f64, h: f64| {
        let (x0, y0, x1, y1) = (c[0] - w / 2.0, c[1] - h / 2.0, c[0] + w / 2.0, c[1] + h / 2.0);
        s.execute("pline", &json!({"vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "closed": true})).unwrap();
    };
    boxed(&mut s, [el[0] + 138.0, el[1] + 38.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 163.0, el[1] + 65.0], 2.75, 4.5);
    boxed(&mut s, [el[0] + 88.0, el[1] + 60.0], 30.0, 2.0);
    text(&mut s, [el[0] + 120.0, el[1] + 80.0], "X-1", 2.5);
    line(&mut s, [el[0] + 119.0, el[1] + 80.5], [el[0] + 103.5, el[1] + 60.5]);
    text(&mut s, [el[0], el[1] - 19.0], "TWIN SUITE - EAST WALL", 7.4);
    text(&mut s, [el[0], el[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    // The electrical sheet first: its own note must not win.
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    let room = |n: &str, x: f64| json!({"name": "TWIN SUITE", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 20_000.0)]}));
    }
    // (A second room of the type, not drawn on the floor: no fit there, nothing stamped.)
    let device = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-41".into(),
        level: "T".into(),
        ..Default::default()
    };
    // (And a data outlet the notes don't speak of, by the north wall, and a wall luminaire by
    // the east wall.)
    let mut sconce = device("F1", [v[0] + 140.0, v[1] + 205.0]);
    sconce.kind = "wall luminaire".into();
    let read = [device("A", [v[0] + 8.0, v[1] + 20.0]), device("S", [v[0] + 136.0, v[1] + 130.0]), device("D", [v[0] + 72.0, v[1] + 280.0]), sconce];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let mut stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
    stamped.retain(|d| d.room == "201");
    assert_eq!(stamped.len(), 4, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!(heights.deferring_sheets, ["E-41"], "{heights:?}");
    let get = |tag: &str| stamped.iter().find(|d| d.tag == tag).unwrap_or_else(|| panic!("{tag}: {stamped:?}"));
    // The receptacle: the architecture's 44 in, at the dimensioned 66 in up the west wall (its
    // symbol is drawn at 60), and it says so; the switch stays at its undimensioned symbol.
    let a = get("A");
    assert_eq!(a.aff_in, Some(44.0), "{a:?}");
    // (Drawn, it would stand at ~61 in: the symbol plus the stamp's own offset of the device
    // from its symbol.)
    assert!((a.at[0] - 10_008.0).abs() < 4.0 && (a.at[1] - 66.0).abs() < 2.0, "{a:?} {heights:?}");
    assert!(a.located.contains("dimensioned 5'-6\"") && a.located.contains("A-77"), "{a:?}");
    let sw = get("S");
    assert!((sw.at[1] - 150.0).abs() < 4.0 && !sw.located.contains("dimensioned"), "{sw:?}");
    assert_eq!((heights.moved, heights.dimensioned), (2, 1), "{heights:?}");
}

#[test]
fn an_appliance_note_goes_to_the_receptacle_on_its_appliances_circuit_not_the_nearest() {
    // Q6344: the architecture's plan names each kitchenette receptacle's appliance
    // (`MICROWAVE 65" AFF`, `COOKTOP 30" AFF`); the electrical plan prints each receptacle's
    // circuit, and the panel schedule says what each circuit feeds. A note goes to the
    // receptacle on its appliance's circuit, not to whichever one stamps nearest its symbol
    // (the dishwasher's receptacle under the microwave's note).
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let unit = |s: &mut crate::Session, o: [f64; 2]| {
        let mut segs = vec![((0.0, 0.0), (144.0, 0.0)), ((144.0, 0.0), (144.0, 288.0)), ((144.0, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (144.0, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((100.0, 210.0), (144.0, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let sheet = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
    };
    let text = |s: &mut crate::Session, at: [f64; 2], t: &str, h: f64| {
        s.execute("text", &json!({"at": at, "text": t, "height": h})).unwrap();
    };
    // The electrical sheet: the unit, and its general note sending locations and heights to
    // the architecture's drawings.
    let (xe, xa) = (4234.0, 7000.0);
    let lo_e = s.doc().unwrap().handseed;
    sheet(&mut s, xe);
    let v = [xe + 300.0, 200.0];
    unit(&mut s, v);
    text(&mut s, [v[0], v[1] - 19.0], "ENLARGED STUDIO SUITE", 7.4);
    text(&mut s, [v[0], v[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    text(&mut s, [xe + 1200.0, 900.0], "GENERAL NOTES", 6.0);
    text(&mut s, [xe + 1200.0, 880.0], "1. SEE ARCHITECTURAL PLANS FOR DEVICE LOCATIONS AND", 4.0);
    text(&mut s, [xe + 1205.0, 872.0], "MOUNTING HEIGHTS.", 4.0);
    let hi_e = s.doc().unwrap().handseed;
    // The architecture's plan: on the east wall the microwave's receptacle (its symbol right
    // where the electrical plan drew the dishwasher's) and the cooktop's (right where it drew
    // the microwave's), each its label over its height.
    let lo_a = s.doc().unwrap().handseed;
    sheet(&mut s, xa);
    let w = [xa + 300.0, 200.0];
    unit(&mut s, w);
    for (y, label, height) in [(125.0, "MICROWAVE", "65\" AFF"), (163.0, "COOKTOP", "30\" AFF")] {
        s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + y], "radius": 4.0})).unwrap();
        text(&mut s, [w[0] + 110.0, w[1] + y + 4.4], label, 4.0);
        text(&mut s, [w[0] + 110.0, w[1] + y - 2.0], height, 4.0);
    }
    // And a counter receptacle's plain height note, its symbol nearer the electrical plan's
    // microwave receptacle than the microwave's own note is.
    s.execute("circle", &json!({"center": [w[0] + 136.0, w[1] + 150.0], "radius": 4.0})).unwrap();
    text(&mut s, [w[0] + 110.0, w[1] + 148.0], "44\" AFF", 4.0);
    text(&mut s, [w[0], w[1] - 19.0], "UNIT PLAN - STUDIO SUITE", 7.4);
    text(&mut s, [w[0], w[1] - 28.0], "SCALE: 1/4\" = 1'-0\"", 4.6);
    let hi_a = s.doc().unwrap().handseed;
    unit(&mut s, [10_000.0, 0.0]);
    let region = |number: &str, discipline: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: discipline.into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-41", "E", xe), region("A-77", "A", xa)];
    job.sheet_spans = vec![SheetSpan { sheet: "E-41".into(), lo: lo_e, hi: hi_e }, SheetSpan { sheet: "A-77".into(), lo: lo_a, hi: hi_a }];
    // (A second room of the type, not drawn on the floor: a typical room is one of several.)
    let room = |n: &str, x: f64| json!({"name": "STUDIO SUITE", "number": n, "level": "Level 3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("1801", 10_000.0), room("1802", 20_000.0)]}));
    }
    // The electrical plan's three east-wall receptacles, each with its circuit: the
    // dishwasher's under the microwave's note, the microwave's under the cooktop's, the
    // range's further north.
    let device = |circuit: &str, y: f64| super::super::readers::ReadDevice {
        tag: "REC".into(),
        at: [v[0] + 136.0, v[1] + y],
        sheet: "E-41".into(),
        level: "T".into(),
        circuit: circuit.into(),
        kind: "receptacle".into(),
        ..Default::default()
    };
    // (The range's is drawn on the west wall, 11 ft from the cooktop's spot: its circuit
    // says it is the cooktop's receptacle all the same.)
    let mut range = device("U-6", 200.0);
    range.at = [v[0] + 8.0, v[1] + 200.0];
    let read = [device("U-5", 128.0), device("U-2", 160.0), range];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let row = |n: &str, what: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: what.into(), ..Default::default() };
    let schedules = [cadaddy_walk3d::PanelSchedule {
        panel: "U".into(),
        circuits: vec![row("2", "MICROWAVE"), row("4", "BATH RCPT AND LIGHTS"), row("5", "DISHWASHER"), row("6", "RANGE")],
        ..Default::default()
    }];
    let fresh = || {
        let mut st = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced).devices;
        st.retain(|d| d.room == "1801");
        st
    };
    let mut stamped = fresh();
    assert_eq!(stamped.len(), 3, "{stamped:?}");
    let heights = typical_heights(s.doc().unwrap(), &job, &mut stamped, &schedules);
    let aff = |st: &[super::super::readers::ReadDevice], c: &str| st.iter().find(|d| d.circuit == c).and_then(|d| d.aff_in);
    assert_eq!(aff(&stamped, "U-2"), Some(65.0), "the microwave's circuit takes the microwave's note: {stamped:?} {heights:?}");
    assert_eq!(aff(&stamped, "U-6"), Some(30.0), "the range's circuit takes the cooktop's: {stamped:?}");
    assert_eq!(aff(&stamped, "U-5"), Some(44.0), "the dishwasher's takes neither appliance's, the counter's note: {stamped:?}");
    let mw = stamped.iter().find(|d| d.circuit == "U-2").unwrap();
    assert!((mw.at[1] - 125.0).abs() < 4.0, "at the microwave's symbol: {mw:?}");
    let rg = stamped.iter().find(|d| d.circuit == "U-6").unwrap();
    assert!((rg.at[0] - 10_136.0).abs() < 4.0 && (rg.at[1] - 163.0).abs() < 4.0, "at the cooktop's symbol: {rg:?}");
    // With no schedule to tell them apart, the nearest on its wall pairs as before.
    let mut stamped = fresh();
    typical_heights(s.doc().unwrap(), &job, &mut stamped, &[]);
    assert_eq!((aff(&stamped, "U-5"), aff(&stamped, "U-2"), aff(&stamped, "U-6")), (Some(65.0), Some(30.0), None), "{stamped:?}");
}

#[test]
fn a_circuits_schedule_line_says_which_appliance_it_feeds() {
    let row = |n: &str, what: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: what.into(), ..Default::default() };
    let schedules = [cadaddy_walk3d::PanelSchedule {
        panel: "U".into(),
        circuits: vec![
            row("2", "MICROWAVE"),
            row("4", "COOKTOP"),
            row("5", "DISHWASHER (GROUND FLOOR ONLY)"),
            row("7", "RANGE HOOD EXHAUST"),
            row("9", "ROOM RCPT AND LIGHTING"),
        ],
        ..Default::default()
    }];
    let a = |c: &str| circuit_appliance(c, &schedules);
    assert_eq!(a("U-2"), "microwave");
    assert_eq!(a("U-4"), "range", "a cooktop is on the range's circuit");
    assert_eq!(a("U-5,a"), "dishwasher", "a leg is no circuit");
    assert_eq!(a("U-31-5"), "dishwasher", "a unit's copy of the typical panel");
    assert_eq!(a("U-7"), "range_hood", "a range hood's exhaust is no range");
    assert_eq!(appliance_named("RANGE EXHAUST 52\" AFF"), "range_hood");
    assert_eq!(appliance_named("MICROWAVE BELOW 24\" AFF"), "microwave");
    assert_eq!((a("U-9"), a("U-11"), a("Q-2"), a("")), (String::new(), String::new(), String::new(), String::new()));
    assert_eq!(appliance_named(" MICROWAVE 65\" AFF "), "microwave");
    assert_eq!(appliance_named("DISHWASHER"), "dishwasher");
    assert_eq!(appliance_named("CLOTHES WASHER"), "washer");
    assert_eq!(appliance_named("44\" AFF"), "");
    let all = ["microwave".to_string(), String::new(), "dishwasher".to_string()];
    assert!(appliance_fits("microwave", "microwave", &all));
    assert!(!appliance_fits("microwave", "", &all), "the room has the microwave's receptacle");
    assert!(!appliance_fits("range", "dishwasher", &all), "never another appliance's");
    assert!(appliance_fits("range", "", &all), "no range circuit in the room: an unnamed one");
    assert!(appliance_fits("", "dishwasher", &all), "a note naming no appliance it knows");
}

#[test]
fn an_enlarged_plan_after_an_enlarged_rcp_stamps_every_room_of_its_type() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    // One view per sheet: a 144 x 288 plan, its title over a SCALE line under it.
    let sheet = |s: &mut crate::Session, x0: f64, title: &str| -> (u64, u64) {
        let lo = s.doc().unwrap().handseed;
        let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [a, b]})).unwrap();
        };
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            line(s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        let (vx, vy) = (x0 + 300.0, 200.0);
        for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
            line(s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
        }
        for k in 1..6 {
            line(s, [vx, vy + 48.0 * f64::from(k)], [vx + 144.0, vy + 48.0 * f64::from(k)]);
        }
        s.execute("text", &json!({"at": [vx, vy - 19.0], "text": title, "height": 7.4})).unwrap();
        s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
        (lo, s.doc().unwrap().handseed)
    };
    let rcp = sheet(&mut s, 0.0, "ENLARGED DOUBLE QUEEN RCP");
    let plan = sheet(&mut s, 4234.0, "ENLARGED DOUBLE QUEEN");
    let region = |number: &str, x0: f64| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: number.chars().take(1).collect(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![SheetRegion { kind: "rcp".into(), ..region("A621", 0.0) }, region("E-6", 4234.0)];
    job.sheet_spans = vec![SheetSpan { sheet: "A621".into(), lo: rcp.0, hi: rcp.1 }, SheetSpan { sheet: "E-6".into(), lo: plan.0, hi: plan.1 }];
    // Two DOUBLE QUEEN rooms on Level 2, the floor plan's own receptacle in the first.
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_200.0)]}));
    }
    let device = |tag: &str, at: [f64; 2], sheet: &str, level: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: sheet.into(),
        level: level.into(),
        ..Default::default()
    };
    // The floor plan's own copy of one receptacle in room 201, where the enlarged plan's lands
    // (on the room's panel): it stands for it. A corridor's on a house panel by another: not.
    let on = |mut d: super::super::readers::ReadDevice, circuit: &str| {
        d.circuit = circuit.into();
        d
    };
    let placed = vec![on(device("A", [10_020.0, 20.0], "E-2", "Level 2"), "G-5"), on(device("A", [10_120.0, 20.0], "E-2", "Level 2"), "H-3")];
    // The enlarged plan's three receptacles and a switch, in its view.
    let read: Vec<_> = [("A", [4534.0 + 20.0, 220.0]), ("A", [4534.0 + 120.0, 220.0]), ("A", [4534.0 + 20.0, 460.0]), ("S", [4534.0 + 130.0, 300.0])]
        .iter()
        .map(|(t, at)| on(device(t, *at, "E-6", "T"), if *t == "A" { "G-5" } else { "" }))
        .collect();
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &placed, &unplaced);
    let in_room = |n: &str, tag: &str| stamped.devices.iter().filter(|d| d.room.contains(n) && d.tag == tag).count();
    assert_eq!((in_room("201", "A"), in_room("202", "A")), (3, 3), "{:?}", stamped.report);
    assert_eq!((in_room("201", "S"), in_room("202", "S")), (1, 1));
    assert_eq!(stamped.report.get("E-6 ENLARGED DOUBLE QUEEN"), Some(&8), "{:?}", stamped.report);
    // The floor plan's copy where one landed is its duplicate; the corridor's is not.
    assert_eq!(stamped.duplicates.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([0]), "{:?}", stamped.duplicates);
    assert!(!stamped.report.keys().any(|k| k.contains("A621") || k.contains("no typical-room view")), "{:?}", stamped.report);
    // Each one inside its room.
    for d in &stamped.devices {
        let x0 = if d.room.contains("201") { 10_000.0 } else { 10_200.0 };
        assert!(d.at[0] >= x0 && d.at[0] <= x0 + 144.0 && d.at[1] >= 0.0 && d.at[1] <= 288.0, "{d:?}");
    }
}

/// Q6159: every symbol of a typical room's plan goes into every room of its type, the ones the
/// device reading left too: the legend's symbols drawn loose in the view (a block in one
/// legend row, loose lines in another; turned in the view), the circuit labels no read device
/// took (a fixture mark over one, the legend's switch-leg rule, a receptacle's GFCI), a label
/// naming two switches. The views' devices are never placed by the sheet's registration, and
/// the per-type table counts each kind against the views.
#[test]
fn a_typical_views_loose_symbols_and_labels_go_into_every_room_of_its_type() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let text = |s: &mut crate::Session, at: [f64; 2], v: &str| {
        s.execute("text", &json!({"at": at, "text": v, "height": 5.0})).unwrap();
    };
    // A receptacle drawn the plan's way: a circle, two bars through it, a stub to its wall
    // (turned `k` quarters, at `o`).
    let duplex = |s: &mut crate::Session, o: [f64; 2], k: u8| {
        let p = |x: f64, y: f64| {
            let (x, y) = match k % 4 {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            [o[0] + x, o[1] + y]
        };
        s.execute("circle", &json!({"center": p(0.0, 0.0), "radius": 3.0})).unwrap();
        for (a, b) in [((-1.5, -3.5), (-1.5, 3.5)), ((1.5, -3.5), (1.5, 3.5)), ((3.0, 0.0), (6.0, 0.0))] {
            s.execute("line", &json!({"points": [p(a.0, a.1), p(b.0, b.1)]})).unwrap();
        }
    };
    // A special purpose one: a circle, a fork in it, a base bar under it.
    let special = |s: &mut crate::Session, o: [f64; 2], k: u8| {
        let p = |x: f64, y: f64| {
            let (x, y) = match k % 4 {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            [o[0] + x, o[1] + y]
        };
        s.execute("circle", &json!({"center": p(0.0, 1.0), "radius": 3.5})).unwrap();
        for (a, b) in [((0.0, 1.0), (2.5, 3.5)), ((0.0, 1.0), (-2.5, 3.5)), ((0.0, 1.0), (0.0, -5.0)), ((-2.0, -5.0), (2.0, -5.0))] {
            s.execute("line", &json!({"points": [p(a.0, a.1), p(b.0, b.1)]})).unwrap();
        }
    };
    let outlet = |s: &mut crate::Session, o: [f64; 2]| {
        s.execute("pline", &json!({"vertices": [o, [o[0] + 7.0, o[1]], [o[0] + 3.5, o[1] + 6.0]], "closed": true})).unwrap();
    };
    let border = |s: &mut crate::Session, x0: f64| {
        for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])]
        {
            s.execute("line", &json!({"points": [[x0 + a[0], a[1]], [x0 + b[0], b[1]]]})).unwrap();
        }
    };
    // E-8: the legend. Its duplex is a block, its other symbols loose lines.
    let lo8 = s.doc().unwrap().handseed;
    border(&mut s, 0.0);
    text(&mut s, [100.0, 1300.0], "SYMBOL");
    text(&mut s, [160.0, 1300.0], "DESCRIPTION");
    let b0 = s.doc().unwrap().handseed;
    duplex(&mut s, [0.0, 0.0], 0);
    let handles: Vec<String> = s.doc().unwrap().model.iter().filter(|e| e.handle.0 >= b0).map(|e| e.handle.hex()).collect();
    s.execute("block", &json!({"name": "LEGEND-RCPT", "base": [0, 0], "handles": handles})).unwrap();
    s.execute("insert", &json!({"name": "LEGEND-RCPT", "at": [110.0, 1272.0]})).unwrap();
    text(&mut s, [160.0, 1270.0], "DUPLEX RECEPTACLE - 20A");
    special(&mut s, [110.0, 1252.0], 0);
    text(&mut s, [160.0, 1250.0], "SPECIAL PURPOSE RECEPTACLE");
    text(&mut s, [160.0, 1210.0], "LOWER CASE LETTER BY A CIRCUIT IS THE FIXTURE'S SWITCH LEG");
    // Beside it the low voltage devices' table.
    text(&mut s, [600.0, 1300.0], "SYMBOL");
    text(&mut s, [660.0, 1300.0], "DESCRIPTION - LOW VOLTAGE DEVICES");
    outlet(&mut s, [606.0, 1269.0]);
    text(&mut s, [660.0, 1270.0], "DATA OUTLET");
    let hi8 = s.doc().unwrap().handseed;
    // E-9: the unit's enlarged plan.
    let x0 = 4234.0;
    let lo9 = s.doc().unwrap().handseed;
    border(&mut s, x0);
    let (vx, vy) = (x0 + 300.0, 200.0);
    for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
        line(&mut s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
    }
    s.execute("text", &json!({"at": [vx, vy - 19.0], "text": "ENLARGED STUDIO KING", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    // On the window wall a special purpose receptacle turned a quarter, its circuit on a
    // leader below a keynote; a data outlet with its mark; a duplex turned half round with its
    // circuit and GFCI by it; a fixture's mark over its circuit; a circuit with a leg alone; a
    // label naming two switches; a receptacle the device reading took (its block), by its label.
    special(&mut s, [vx + 70.0, vy + 280.0], 1);
    text(&mut s, [vx + 60.0, vy + 245.0], "K-13,15");
    outlet(&mut s, [vx + 130.0, vy + 150.0]);
    text(&mut s, [vx + 122.0, vy + 162.0], "2X");
    duplex(&mut s, [vx + 20.0, vy + 60.0], 2);
    text(&mut s, [vx + 28.0, vy + 62.0], "K-4");
    text(&mut s, [vx + 28.0, vy + 55.0], "GFCI");
    text(&mut s, [vx + 70.0, vy + 108.0], "H9");
    text(&mut s, [vx + 70.0, vy + 100.0], "K-1,a");
    text(&mut s, [vx + 10.0, vy + 200.0], "K-1,d");
    text(&mut s, [vx + 100.0, vy + 15.0], "3,D,a");
    text(&mut s, [vx + 116.0, vy + 32.0], "K-1");
    // A data outlet drawn inside a symbol block no device was read from; a TV outlet's block
    // drawn twice, read once (by its mark) as a device.
    let block_of = |s: &mut crate::Session, name: &str, draw: &dyn Fn(&mut crate::Session)| {
        let b0 = s.doc().unwrap().handseed;
        draw(s);
        let handles: Vec<String> = s.doc().unwrap().model.iter().filter(|e| e.handle.0 >= b0).map(|e| e.handle.hex()).collect();
        s.execute("block", &json!({"name": name, "base": [0, 0], "handles": handles})).unwrap();
    };
    let insert = |s: &mut crate::Session, name: &str, at: [f64; 2]| -> String {
        s.execute("insert", &json!({"name": name, "at": at})).unwrap();
        s.doc().unwrap().model.iter().last().map(|e| e.handle.hex()).unwrap_or_default()
    };
    block_of(&mut s, "VIEW-OUTLET", &|s| outlet(s, [0.0, 0.0]));
    insert(&mut s, "VIEW-OUTLET", [vx + 40.0, vy + 150.0]);
    block_of(&mut s, "VIEW-TV", &|s| {
        s.execute("circle", &json!({"center": [0.0, 0.0], "radius": 4.0})).unwrap();
        s.execute("line", &json!({"points": [[4.0, 0.0], [7.0, 0.0]]})).unwrap();
    });
    let tv_read = insert(&mut s, "VIEW-TV", [vx + 135.0, vy + 120.0]);
    insert(&mut s, "VIEW-TV", [vx + 135.0, vy + 220.0]);
    let hi9 = s.doc().unwrap().handseed;
    let region = |number: &str, x0: f64, kind: &str| SheetRegion {
        number: number.into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: kind.into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    };
    job.sheet_regions = vec![region("E-8", 0.0, "legend"), region("E-9", x0, "enlarged_plan")];
    job.sheet_spans = vec![SheetSpan { sheet: "E-8".into(), lo: lo8, hi: hi8 }, SheetSpan { sheet: "E-9".into(), lo: lo9, hi: hi9 }];
    job.luminaire_types = vec!["H9".into()];
    let room =
        |n: &str, x: f64| json!({"name": "STUDIO KING", "number": n, "level": "3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("301", 10_000.0), room("302", 10_200.0)]}));
    }
    let read = super::super::readers::ReadDevice {
        tag: "REC".into(),
        at: [vx + 120.0, vy + 40.0],
        sheet: "E-9".into(),
        level: "T".into(),
        circuit: "K-1".into(),
        kind: "receptacle".into(),
        handle: "9999".into(),
        ..Default::default()
    };
    // (The TV read off the view was moved onto a floor's plan by an earlier reading.)
    let tv = super::super::readers::ReadDevice {
        tag: "TV".into(),
        at: [90_000.0, 50.0],
        sheet: "E-9".into(),
        level: "T".into(),
        kind: "low voltage outlet".into(),
        handle: tv_read,
        ..Default::default()
    };
    job.devices = vec![read.clone(), tv];
    let d = s.doc().unwrap();
    // Put back where its symbol is drawn on the view.
    assert_eq!(restore_typical_symbols(d, &mut job), 1);
    let back = job.devices.iter().find(|dv| dv.tag == "TV").map(|dv| dv.at);
    assert!(back.is_some_and(|p| (p[0] - (vx + 136.5)).abs() < 2.0 && (p[1] - (vy + 120.0)).abs() < 2.0), "{back:?}");
    assert_eq!(restore_typical_symbols(d, &mut job), 0);
    let pages = legend_pages(d, &job);
    let typical = typical_view_marks(d, &job, &pages);
    let mut got: Vec<String> = typical.added.iter().map(|dv| format!("{} {} {}", dv.tag, super::super::unitmarks::kind_of(dv), dv.circuit)).collect();
    got.sort();
    assert_eq!(
        got,
        [
            "2X data_outlet ",
            "DATA_OUTLET data_outlet ",
            "GFCI receptacle K-4",
            "H9 luminaire K-1,a",
            "LUMINAIRE luminaire K-1,d",
            "REC receptacle K-13,15",
            "S3D switch ",
            "TV low voltage outlet "
        ],
        "{:#?}",
        typical.added
    );
    // Each a legend row's, a list's or a designation's, where its symbol is drawn.
    let special_at = typical.added.iter().find(|dv| dv.circuit == "K-13,15").map(|dv| dv.at);
    assert!(special_at.is_some_and(|p| (p[0] - (vx + 69.0)).abs() < 3.0 && (p[1] - (vy + 280.0)).abs() < 3.0), "{special_at:?}");
    assert!(typical.added.iter().all(|dv| !dv.kind_source.is_empty()));
    assert!(typical.added.iter().any(|dv| dv.kind_source == "E-8 legend: SPECIAL PURPOSE RECEPTACLE"));
    // The view's devices are its rooms', never the floor's by the sheet's registration.
    assert!(typical.holds(&read) && !typical.holds(&super::super::readers::ReadDevice { at: [x0 + 10.0, 10.0], ..read.clone() }));
    // The TV where its block's second copy is drawn, by what the first was read as.
    let tv_at = typical.added.iter().find(|dv| dv.tag == "TV").map(|dv| dv.at);
    assert!(tv_at.is_some_and(|p| (p[0] - (vx + 136.5)).abs() < 2.0 && (p[1] - (vy + 220.0)).abs() < 2.0), "{tv_at:?}");
    // Into each room of the type: all ten, the same kinds the view shows (its 3-way dimmer
    // one switch).
    let mut all = job.devices.clone();
    all.extend(typical.added.iter().cloned());
    let unplaced: Vec<&super::super::readers::ReadDevice> = all.iter().collect();
    job.devices = all.clone();
    let stamped = stamp_typical_rooms(d, &job, &[], &unplaced);
    for n in ["301", "302"] {
        assert_eq!(stamped.devices.iter().filter(|dv| dv.room == n).count(), 10, "room {n}: {:?}", stamped.devices);
    }
    let table = unit_type_table(&job, &typical, &stamped.devices, &[]);
    let line = table.iter().find(|l| l.unit_type == "KING-STUDIO");
    assert!(line.is_some_and(|l| l.rooms == 2 && l.kinds.values().all(|k| k.sheets > 0 && k.fewest == k.sheets && k.most == k.sheets)), "{table:?}");
    assert_eq!(line.map(|l| l.kinds.values().map(|k| k.sheets).sum::<usize>()), Some(10));
    // A device two trades' plans showed at one place is held once for both: a room whose
    // copy merged with another trade's holds it all the same.
    let mut fewer = stamped.devices.clone();
    let at = fewer.iter().position(|dv| dv.room == "301" && dv.tag == "TV");
    let Some(gone) = at.map(|i| fewer.remove(i)) else { panic!("a TV in 301") };
    let short = unit_type_table(&job, &typical, &fewer, &[]);
    let tv = |t: &[super::super::unitmarks::TypeLine]| t.first().and_then(|l| l.kinds.get("low voltage outlet")).map(|k| k.rooms_short);
    assert_eq!(tv(&short), Some(1));
    assert_eq!(tv(&unit_type_table(&job, &typical, &fewer, &[gone])), Some(0));
    // Read again with what it read: nothing new.
    assert!(typical_view_marks(d, &job, &pages).added.is_empty());
}

/// Q6159: a device the floor's plans show in a typical room is the typical plan's copy of the
/// same mark AND kind nearest it (the copy stays, the floor plan's device is its duplicate); a
/// floor plan's device of another kind under the same mark (a fire alarm plan's smoke detector
/// `S`) is no switch `S`'s duplicate.
#[test]
fn a_floor_plans_device_stands_for_the_nearest_typical_copy_of_its_kind() {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let (vx, vy) = (x0 + 300.0, 200.0);
    for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
        line(&mut s, [vx + a[0], vy + a[1]], [vx + b[0], vy + b[1]]);
    }
    s.execute("text", &json!({"at": [vx, vy - 19.0], "text": "ENLARGED STUDIO KING", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [vx, vy - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "E-9".into(),
        level: "T".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-9".into(), lo, hi }];
    let room = |n: &str, x: f64| json!({"name": "STUDIO KING", "number": n, "level": "Level 3", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("301", 10_000.0), room("302", 10_200.0)]}));
    }
    let device = |tag: &str, kind: &str, at: [f64; 2], sheet: &str, level: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        at,
        sheet: sheet.into(),
        level: level.into(),
        ..Default::default()
    };
    // The typical plan: two receptacles along the bottom wall, a switch.
    let read = [
        device("R1", "receptacle", [vx + 20.0, vy + 20.0], "E-9", "T"),
        device("R1", "receptacle", [vx + 120.0, vy + 20.0], "E-9", "T"),
        device("S", "switch", [vx + 130.0, vy + 100.0], "E-9", "T"),
    ];
    let unplaced: Vec<&super::super::readers::ReadDevice> = read.iter().collect();
    // Where the copies land with nothing on the floor's plans: three in each room.
    let alone = stamp_typical_rooms(s.doc().unwrap(), &job, &[], &unplaced);
    let at = |n: &str, tag: &str| -> Vec<[f64; 2]> { alone.devices.iter().filter(|d| d.room == n && d.tag == tag).map(|d| d.at).collect() };
    let (switch, recs) = (at("301", "S"), at("302", "R1"));
    assert_eq!((switch.len(), recs.len()), (1, 2), "{:?}", alone.devices);
    let (Some(sw), Some(far), Some(near)) = (switch.first(), recs.first(), recs.get(1)) else { panic!("copies") };
    // The floor's plans: a smoke detector marked S on 301's switch; in 302 a receptacle a
    // foot from one of the two.
    let placed = vec![device("S", "fire alarm device", *sw, "E-3", "Level 3"), device("R1", "receptacle", [far[0] + 12.0, far[1]], "E-3", "Level 3")];
    let stamped = stamp_typical_rooms(s.doc().unwrap(), &job, &placed, &unplaced);
    let of = |n: &str, tag: &str| -> Vec<[f64; 2]> { stamped.devices.iter().filter(|d| d.room == n && d.tag == tag).map(|d| d.at).collect() };
    assert_eq!(of("301", "S").len(), 1, "the smoke detector takes no switch: {:?}", stamped.devices);
    assert_eq!(of("301", "R1").len(), 2);
    assert_eq!(of("302", "S").len(), 1);
    // 302 keeps both copies; the floor's receptacle by the far one is that copy's duplicate.
    assert_eq!(of("302", "R1"), vec![*far, *near], "every typical copy stays");
    assert_eq!(stamped.duplicates.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([1]), "{:?}", stamped.duplicates);
    assert_eq!(stamped.report.get("E-9 ENLARGED STUDIO KING"), Some(&6), "{:?}", stamped.report);
}

#[test]
fn a_rooms_fixtures_come_from_its_own_floors_plans_or_the_room_it_stacks_with() {
    let (s, job) = stacked_floors();
    let fixture = |tag: &str, level: &str, at: [f64; 2], sheet: &str| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        sheet: sheet.into(),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}{level}"),
        ..Default::default()
    };
    let placed = vec![
        // Floor 3's plan letters a water closet, a lavatory and a sink in room 371.
        fixture("WC-1", "Level 3", [10_020.0, 40.0], "P-201/3"),
        fixture("LAV-1", "Level 3", [10_100.0, 40.0], "P-201/3"),
        fixture("SK-2", "Level 3", [10_100.0, 200.0], "P-201/3"),
        // Floor 4's own plan letters room 471 otherwise: a water closet and a sink of its own type.
        fixture("WC-1", "Level 4", [30_020.0, 40.0], "P-371/4"),
        fixture("SK-1", "Level 4", [30_100.0, 200.0], "P-371/4"),
    ];
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &BTreeMap::new());
    let mut got: Vec<(String, String, bool)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone(), !c.derived.is_empty())).collect();
    got.sort();
    let mut want: Vec<(String, String, bool)> = [
        // Floor 3's other room: floor 3's set.
        ("372", "WC-1", false),
        ("372", "SK-2", false),
        ("372", "LAV-1", false),
        // Floor 4's other room: floor 4's set, never floor 3's lavatory or sink.
        ("472", "WC-1", false),
        ("472", "SK-1", false),
        // Floor 6 (no plan of its own): the rooms of floor 4 they stand on, marked derived.
        ("671", "WC-1", true),
        ("671", "SK-1", true),
        ("672", "WC-1", true),
        ("672", "SK-1", true),
    ]
    .iter()
    .map(|(r, t, d)| (r.to_string(), t.to_string(), *d))
    .collect();
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // Room 471 has floor 4's plan's fixtures only: no tag of floor 3's goes in with them.
    assert!(!copies.iter().any(|c| c.room == "471"), "{report:?}");
    // The turned room on floor 5 stacks with none: nothing goes in it.
    assert!(!copies.iter().any(|c| c.room == "571"), "{report:?}");
    // A derived copy is where the room it stands on has it, on its own floor, saying so.
    let w = copies.iter().find(|c| c.room == "671" && c.tag == "SK-1").unwrap();
    assert!((w.at[0] - 50_100.0).abs() < 1e-6 && (w.at[1] - 200.0).abs() < 1e-6, "{:?}", w.at);
    assert_eq!((w.level.as_str(), w.sheet.as_str()), ("6", "P-371/4"));
    assert!(w.derived.starts_with("derived from 4: room 471") && w.derived.contains("trade practice"), "{}", w.derived);
}

/// Q6629: four stacked floors of one unit plan (TWIN SUITE, 144 x 288), every floor's
/// plumbing plan drawing its rooms' fixtures and no typical view of the type, so each room
/// goes by the room it stacks with. Floor 3's tag of one room is misread (`B12`). A room's
/// own fixtures, wherever the build has them, keep the stack's copies out: floor 2's baths
/// lie beside the area their tags traced (no room's outline holds them), floor 4's first
/// room has its set from a typical view's stamping, its second its plan's tags written
/// otherwise (`LAV 1`) or a water closet of another tag. Where floors 2 and 4 have their
/// third unit, floor 3 has a closet its plan tags with the unit's name: no unit is derived
/// from it. Those two units, no plan furnishing them, take the set of floor 5's unit they
/// stack with, never within 3 ft of one drawn.
#[test]
fn a_stacked_room_takes_no_fixture_of_a_kind_it_holds() {
    let s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let fixture = |tag: &str, level: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        level: level.into(),
        sheet: format!("P-10{level}"),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}@{}", at[0]),
        ..Default::default()
    };
    let room = |number: &str, level: &str, x: f64, y0: f64| json!({"name": "TWIN SUITE", "number": number, "level": level, "outline": [[x, y0], [x + 144.0, y0], [x + 144.0, 288], [x, 288]]});
    let set = |level: &str, x: f64, bath_y: f64| {
        vec![fixture("WC-1", level, [x + 20.0, bath_y]), fixture("LAV-1", level, [x + 100.0, bath_y]), fixture("SK-1", level, [x + 100.0, 200.0])]
    };
    let (two, three, four, five) = (0.0, 20_000.0, 40_000.0, 60_000.0);
    let mut rooms = Vec::new();
    let mut placed = Vec::new();
    let mut already = Vec::new();
    // Floor 3: the source, each unit's set inside its outline; its first room's tag misread.
    for (n, k) in [("B12", 0.0), ("372", 200.0)] {
        rooms.push(room(n, "3", three + 10_000.0 + k, 0.0));
        placed.extend(set("Level 3", three + 10_000.0 + k, 40.0));
    }
    // ... and a closet its plan names like the unit (40 x 60), with a mop sink, where floor 2's
    // and 4's third unit stands.
    let c = [three + 10_472.0, 144.0];
    rooms.push(json!({"name": "TWIN SUITE", "number": "3C", "level": "3",
        "outline": [[c[0] - 20.0, c[1] - 30.0], [c[0] + 20.0, c[1] - 30.0], [c[0] + 20.0, c[1] + 30.0], [c[0] - 20.0, c[1] + 30.0]]}));
    placed.push(fixture("MS-1", "Level 3", c));
    // Floor 5: three units, each with its set.
    for (n, k) in [("571", 0.0), ("572", 200.0), ("573", 400.0)] {
        rooms.push(room(n, "5", five + 10_000.0 + k, 0.0));
        placed.extend(set("Level 5", five + 10_000.0 + k, 40.0));
    }
    // Floor 2: the units traced short of their bath (y 36 up), the bath drawn below it.
    for (n, k) in [("271", 0.0), ("272", 200.0), ("273", 400.0)] {
        rooms.push(room(n, "2", two + 10_000.0 + k, 36.0));
    }
    placed.extend(set("Level 2", two + 10_000.0, 20.0));
    placed.extend(set("Level 2", two + 10_200.0, 20.0));
    // Floor 4: 471's set a typical view stamped; 472's tags written otherwise, its water
    // closet another tag of the schedule's water closets.
    for (n, k) in [("471", 0.0), ("472", 200.0), ("473", 400.0)] {
        rooms.push(room(n, "4", four + 10_000.0 + k, 0.0));
    }
    already.extend(set("Level 4", four + 10_000.0, 40.0));
    placed.push(fixture("WC-2", "Level 4", [four + 10_220.0, 40.0]));
    placed.push(fixture("LAV 1", "Level 4", [four + 10_300.0, 40.0]));
    placed.push(fixture("sk1", "Level 4", [four + 10_300.0, 200.0]));
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    let names: BTreeMap<String, String> =
        [("WC-1", "WATER CLOSET"), ("WC-2", "WATER CLOSET, ADA"), ("LAV-1", "LAVATORY"), ("SK-1", "SINK"), ("MS-1", "MOP SINK")]
            .iter()
            .map(|(t, n)| (t.to_string(), n.to_string()))
            .collect();
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &already, &names);
    let mut got: Vec<(String, String)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone())).collect();
    got.sort();
    let mut want: Vec<(String, String)> = [("273", "LAV-1"), ("273", "SK-1"), ("273", "WC-1"), ("473", "LAV-1"), ("473", "SK-1"), ("473", "WC-1")]
        .iter()
        .map(|(r, t)| (r.to_string(), t.to_string()))
        .collect();
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // Each derived from the unit it stacks with, never the closet, and never within 3 ft of a
    // fixture of its tag on its floor.
    for c in &copies {
        assert!(c.derived.starts_with("derived from 5: room 573 "), "{}", c.derived);
        let near = placed.iter().chain(&already).any(|p| {
            plain_tag(&p.tag) == plain_tag(&c.tag) && same_storey(&p.level, &c.level) && (p.at[0] - c.at[0]).hypot(p.at[1] - c.at[1]) <= 36.0
        });
        assert!(!near, "{c:?}");
    }
    // The rooms kept from a second set are counted in the report.
    assert!(report.iter().any(|(k, n)| k.contains("the room holds one of their kind") && *n >= 12), "{report:?}");
}

/// Q6632: six rooms of one type (TWIN SUITE) on one floor under a typical view, the plumbing
/// plan lettering only some. One of them is the accessible unit, typed with the standard ones:
/// its kitchen sink is the accessible variant (`S-1A`, the schedule's sink family) where the
/// others have `S-1`. Every room of the standard ones also has a bar sink (`S-2`, a sink too).
/// The set is what most of the lettered rooms share: no room takes the accessible sink, the
/// accessible unit takes no standard sink beside its own, a room lettered with its kitchen
/// sink only still takes the bar sink, and the report names the accessible sink as its room's own.
#[test]
fn one_rooms_variant_fixture_stays_out_of_its_types_set() {
    let (s, mut job) = stacked_floors();
    // The six rooms stacked_floors() draws, all typed on floor 3.
    let xs = [10_000.0, 10_200.0, 30_000.0, 30_200.0, 50_000.0, 50_200.0];
    let rooms: Vec<Value> = xs
        .iter()
        .enumerate()
        .map(|(k, x)| {
            json!({"name": "TWIN SUITE", "number": format!("37{}", k + 1), "level": "3",
            "outline": [[*x, 0], [x + 144.0, 0], [x + 144.0, 288], [*x, 288]]})
        })
        .collect();
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    let fixture = |tag: &str, x: f64, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at: [x + at[0], at[1]],
        level: "Level 3".into(),
        sheet: "P-201".into(),
        kind: "plumbing fixture".into(),
        handle: format!("{tag}@{x}"),
        ..Default::default()
    };
    let bath = |x: f64| vec![fixture("WC-1", x, [20.0, 40.0]), fixture("L-1", x, [100.0, 40.0]), fixture("T-1", x, [60.0, 20.0])];
    let mut placed = Vec::new();
    // 371: the accessible unit, its accessible kitchen sink where the others have theirs.
    placed.extend(bath(xs[0]));
    placed.push(fixture("S-1A", xs[0], [100.0, 200.0]));
    placed.push(fixture("S-2", xs[0], [40.0, 240.0]));
    // 372, 373: the standard set.
    for x in [xs[1], xs[2]] {
        placed.extend(bath(x));
        placed.push(fixture("S-1", x, [100.0, 200.0]));
        placed.push(fixture("S-2", x, [40.0, 240.0]));
    }
    // 374: only its kitchen sink lettered. 375, 376: none.
    placed.push(fixture("S-1", xs[3], [100.0, 200.0]));
    let names: BTreeMap<String, String> = [
        ("WC-1", "WATER CLOSET"),
        ("L-1", "LAVATORY"),
        ("T-1", "BATHTUB"),
        ("S-1", "KITCHEN SINK"),
        ("S-1A", "KITCHEN SINK, ADA"),
        ("S-2", "BAR SINK"),
    ]
    .iter()
    .map(|(t, n)| (t.to_string(), n.to_string()))
    .collect();
    let (copies, report) = copy_room_fixtures(s.doc().unwrap(), &job, &placed, &[], &names);
    let mut got: Vec<(String, String)> = copies.iter().map(|c| (c.room.clone(), c.tag.clone())).collect();
    got.sort();
    let accessible = copies.iter().filter(|c| c.tag == "S-1A").count();
    let sinks_in_371 = 2 + copies.iter().filter(|c| c.room == "371" && c.tag.starts_with('S')).count();
    eprintln!("Q6632 copies {} (accessible sinks laid {accessible}, sinks in the accessible unit {sinks_in_371}): {got:?}", copies.len());
    let mut want: Vec<(String, String)> = Vec::new();
    for t in ["WC-1", "L-1", "T-1", "S-2"] {
        want.push(("374".into(), t.into()));
    }
    for r in ["375", "376"] {
        for t in ["WC-1", "L-1", "T-1", "S-1", "S-2"] {
            want.push((r.into(), t.into()));
        }
    }
    want.sort();
    assert_eq!(got, want, "{report:?}");
    // The accessible sink is named as its room's own, the set keeping the standard one.
    let (said, n) = report.iter().find(|(k, _)| k.contains("left out of the set")).expect("the variant is reported");
    assert!(said.contains("\"S-1A\"") && said.contains("\"371\"") && *n == 1, "{report:?}");
    assert!(report.keys().any(|k| k.contains("set [") && !k.contains("S-1A")), "{report:?}");
    // The unit check after the build: one kitchen sink and one bar sink a unit, none off.
    let all: Vec<super::super::readers::ReadDevice> = placed.iter().cloned().chain(copies.iter().cloned()).collect();
    let (sets, off) = unit_plumbing_check(&job, &all, &names);
    eprintln!("Q6632 unit check: {sets:?} off {off:?}");
    assert!(off.is_empty(), "{off:?}");
    assert!(sets.iter().all(|u| u.set.get("sink") == Some(&2)), "{sets:?}");
}

/// Two source rooms, one standard and one variant: as many hold each sink, so the set keeps
/// the one found first and leaves the other to its room, never both.
#[test]
fn a_type_set_keeps_one_of_two_rival_fixtures_of_a_kind() {
    let held = RoomFixtures::new(
        &[],
        &[],
        &[],
        &[("S-1", "KITCHEN SINK"), ("S-1A", "KITCHEN SINK, ADA")].iter().map(|(t, n)| (t.to_string(), n.to_string())).collect(),
        0.0,
    );
    let dv = |tag: &str| super::super::readers::ReadDevice { tag: tag.into(), kind: "plumbing fixture".into(), ..Default::default() };
    let (wc, s1, s1a) = (dv("WC-1"), dv("S-1"), dv("S-1A"));
    let found = vec![vec![([0.0, 0.0], &wc), ([1.0, 0.0], &s1)], vec![([0.0, 0.0], &wc), ([1.0, 0.0], &s1a)]];
    let (set, left) = type_fixture_set(&found, &held);
    let tags: Vec<&str> = set.iter().map(|(_, f)| f.tag.as_str()).collect();
    assert_eq!(tags, vec!["WC-1", "S-1"]);
    assert_eq!(left.iter().map(|f| f.tag.as_str()).collect::<Vec<_>>(), vec!["S-1A"]);
    // Two of a kind every room holds together are both the set's (a kitchen and a bar sink).
    let s2 = dv("S-2");
    let both = vec![vec![([1.0, 0.0], &s1), ([2.0, 0.0], &s2)], vec![([1.0, 0.0], &s1), ([2.0, 0.0], &s2)]];
    assert_eq!(type_fixture_set(&both, &held).0.len(), 2);
}

/// fix-ceiling-heights-from-rcp-rule (Q6512): each room's ceiling height by the rule's order
/// (A-CEILING-HEIGHT). A made-up floor: R-11's own RCP tag says 9'-0" but its type's unit RCP
/// says 8'-6" (before the fix the unit RCP, read last, won); R-12 has only the unit RCP and a
/// section (both 8'-6"), its ceiling type C1 has no height in the legend; R-14's finish
/// schedule names type C2, whose legend gives 8'-0"; R-13 and R-15 have nothing, so they are
/// derived at the assembly's underside, marked inferred.
#[test]
fn room_ceiling_heights_follow_the_rule_order() {
    use super::*;
    use cadaddy_walk3d::CeilingArea;
    let mut sp = cadaddy_walk3d::BuildingSpec::from_json(
        r#"{"version":1,"units_per_foot":12,
                "levels":[{"name":"L1","elevation_ft":0,"height_ft":10,"ceiling_ft":8},{"name":"L2","elevation_ft":10,"height_ft":10,"ceiling_ft":8}],
                "ceiling_types":[{"name":"C1","description":"5/8 GYP BD"},{"name":"C2","height_ft":8.0}],
                "rooms":[
                    {"name":"Suite A","number":"R-11","level":"L1"},
                    {"name":"Suite A","number":"R-12","level":"L1"},
                    {"name":"Store","number":"R-13","level":"L1"},
                    {"name":"Office","number":"R-14","level":"L1","materials":{"ceiling":"C2 GYP BD"}},
                    {"name":"Lounge","number":"R-15","level":"L1","materials":{"ceiling":"C1"}},
                    {"name":"Corridor","level":"L2"},
                    {"name":"Lobby","number":"R-16"}
                ]}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let area = |room: &str, ft: f64, ty: Option<&str>, src: &str| CeilingArea {
        level: "L1".into(),
        room: Some(room.into()),
        outline: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        height_ft: ft,
        ceiling_type: ty.map(str::to_string),
        source: Some(src.into()),
        grid: None,
        guess: None,
    };
    let overall = vec![
        area("R-11", 9.0, None, "9'-0\" ceiling tag on SAMPLE FLOOR RCP"),
        area("Corridor", 8.0, None, "8'-0\" ceiling tag on SAMPLE FLOOR RCP"),
    ];
    let typical = vec![
        area("R-11", 8.5, Some("C1"), "8'-6\" ceiling tag on Q-5 SUITE A RCP"),
        area("R-12", 8.5, Some("C1"), "8'-6\" ceiling tag on Q-5 SUITE A RCP"),
    ];
    let measured = vec![(type_words("Suite A", None), 8.5, "8'-6\" measured on Q-6 SUITE A SECTION".to_string())];
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    // R-16's spec record names no level: the rooms stage found it on L1.
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [{"name": "Lobby", "number": "R-16", "level": "L1", "outline": [[0, 0], [100, 0], [100, 100], [0, 100]]}]}));
    }
    assert_eq!(spec_room_levels(&sp, &job).last().cloned().flatten().as_deref(), Some("L1"));
    let (cands, other_level) = room_ceiling_candidates(&sp, &overall, &typical, &measured, &job);
    // The corridor on L2 is not the L1 RCP's corridor.
    assert_eq!(other_level, 1);
    let rule = crate::cmd::ceilheight::Rule::load();
    let room_levels = spec_room_levels(&sp, &job);
    let settled = crate::cmd::ceilheight::settle(&mut sp, &cands, &rule, &room_levels);
    let get = |n: &str| {
        let r = sp.rooms.iter().find(|r| r.number.as_deref() == Some(n)).unwrap_or_else(|| panic!("{n}"));
        (r.ceiling_ft.unwrap_or_default(), r.ceiling_source.clone().unwrap_or_default())
    };
    let (h101, s101) = get("R-11");
    assert_eq!(h101, 9.0, "{s101}");
    assert!(s101.starts_with("room RCP: "), "{s101}");
    let (h102, s102) = get("R-12");
    assert_eq!(h102, 8.5);
    assert!(s102.starts_with("unit RCP: "), "{s102}");
    let (h104, s104) = get("R-14");
    assert_eq!(h104, 8.0);
    assert!(s104.starts_with("ceiling type legend: C2"), "{s104}");
    for n in ["R-13", "R-15"] {
        let (h, src) = get(n);
        // 10' floor to floor less the usual 24" assembly (L2's framing is not read).
        assert!((h - 8.0).abs() < 1e-9, "{n} {h}");
        assert!(src.starts_with("derived: ") && src.contains("inferred") && src.contains("A-CEILING-HEIGHT"), "{src}");
    }
    // L2's corridor: under the roof (no level over it: the usual assembly), not L1's 8'-0" tag.
    let corridor = sp.rooms.iter().find(|r| r.name == "Corridor").and_then(|r| r.ceiling_source.clone()).unwrap_or_default();
    assert!(corridor.starts_with("derived: "), "{corridor}");
    let lobby = sp.rooms.iter().find(|r| r.name == "Lobby").map(|r| (r.ceiling_ft, r.ceiling_source.clone().unwrap_or_default()));
    assert!(lobby.as_ref().is_some_and(|(h, src)| *h == Some(8.0) && src.starts_with("derived: ")), "{lobby:?}");
    assert_eq!(settled.derived.len(), 4);
    assert_eq!(settled.unset, 0);
    // R-11's unit RCP and section disagree with its own tag: reported beside it.
    assert!(settled.disagree.iter().all(|d| d.0 == "R-11") && settled.disagree.len() == 2, "{:?}", settled.disagree);
    let j = settled.to_json();
    assert_eq!(j["by_source"]["room_rcp"], json!(1));
    assert_eq!(j["by_source"]["unit_rcp"], json!(1));
    assert_eq!(j["by_source"]["legend"], json!(1));
    assert_eq!(j["by_source"]["derived"], json!(4));
}
