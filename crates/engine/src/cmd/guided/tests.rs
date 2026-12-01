mod devices_marks;
mod devices_marks2;
mod driver;
mod keynote_steps;
mod mech_runs;
mod mep_runs;
mod model_build;
mod model_documents;
mod plumbing_runs;
mod questions;
mod registration;
mod reports;
mod schedule_tables;
mod sheet_index;
mod tag_prefix_rows;
mod typical_units;
mod typical_units2;
mod unit_codes;
mod view_scales;
mod walls_rooms;

use cadaddy_doc::{Attrib, AttribModes, AttribProps, Block, Circle, Common, EntityKind, HAlign, Insert, Space, Text, VAlign};
use cadaddy_geom::Vec3;
use cadaddy_mepfix::device_types::TagVerdict;

fn text(v: &str, x: f64, y: f64, h: f64) -> Text {
    Text {
        insert: Vec3::new(x, y, 0.0),
        align_pt: None,
        height: h,
        value: v.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: HAlign::default(),
        valign: VAlign::default(),
    }
}

/// One sheet's import: its texts and its device symbols (`PDF-SYM-1` inserts, `tag` in TAG).
fn add_sheet(s: &mut crate::Session, texts: &[(&str, f64, f64, f64)], symbols: &[(&str, f64, f64)]) {
    let Ok(d) = s.doc_mut() else { panic!("no drawing") };
    let mut b = Block::new("PDF-SYM-1");
    b.entities.push(cadaddy_doc::Entity {
        handle: d.new_handle(),
        common: Common::default(),
        kind: EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 3.0 }),
    });
    d.blocks.insert("PDF-SYM-1".into(), std::sync::Arc::new(b));
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    for (v, x, y, h) in texts {
        d.add(&Space::Model, common(), EntityKind::Text(text(v, *x, *y, *h))).ok();
    }
    for (tag, x, y) in symbols {
        let attribs = if tag.is_empty() {
            Vec::new()
        } else {
            vec![Attrib {
                tag: "TAG".into(),
                text: text(tag, *x, *y, 2.0),
                invisible: false,
                constant: false,
                prompt: String::new(),
                props: AttribProps::default(),
                multiline: None,
                modes: AttribModes::default(),
            }]
        };
        let ins = Insert {
            block: "PDF-SYM-1".into(),
            insert: Vec3::new(*x, *y, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs,
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, common(), EntityKind::Insert(ins)).ok();
    }
}

/// A sheet's keynote list as a page of the print set: its heading and notes (each line a
/// text, 9 high), and markers (the number in a drawn square, its middle at `at`).
fn keynote_page(at_x: f64, notes: &[(&str, &[&str])], markers: &[(&str, f64, f64)]) -> cadaddy_doc::Drawing {
    let mut d = cadaddy_doc::Drawing::default();
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let (x0, mut y) = (at_x + 1500.0, 900.0);
    d.add(&Space::Model, common(), EntityKind::Text(text("ELECTRICAL KEYNOTES:", x0, y, 15.0))).ok();
    for (n, lines) in notes {
        y -= 14.0;
        d.add(&Space::Model, common(), EntityKind::Text(text(&format!("{n}."), x0, y, 9.0))).ok();
        for (i, l) in lines.iter().enumerate() {
            if i > 0 {
                y -= 12.0;
            }
            d.add(&Space::Model, common(), EntityKind::Text(text(l, x0 + 20.0, y, 9.0))).ok();
        }
    }
    for (n, cx, cy) in markers {
        d.add(&Space::Model, common(), EntityKind::Text(text(n, cx - 2.7, cy - 4.5, 9.0))).ok();
        let (a, b, c, e) = ([cx - 9.0, cy - 9.0], [cx + 9.0, cy - 9.0], [cx + 9.0, cy + 9.0], [cx - 9.0, cy + 9.0]);
        for (p, q) in [(a, b), (b, c), (c, e), (e, a)] {
            let l = cadaddy_doc::Line { a: Vec3::new(p[0], p[1], 0.0), b: Vec3::new(q[0], q[1], 0.0) };
            d.add(&Space::Model, common(), EntityKind::Line(l)).ok();
        }
    }
    d
}

/// A grid bubble as a PDF import makes it: a symbol (a circle of 10, its label in its TAG
/// attribute) at `at`, and, with `line_off`, a 390-long line ending at its edge, that far off
/// its centre (0: the grid's own line, pointing through it; a wall's passes by).
fn add_bubble(s: &mut crate::Session, tag: &str, at: (f64, f64), line_off: Option<f64>) {
    let Ok(d) = s.doc_mut() else { panic!("no drawing") };
    if d.block("PDF-SYM-77").is_none() {
        let mut b = Block::new("PDF-SYM-77");
        b.entities.push(cadaddy_doc::Entity {
            handle: d.new_handle(),
            common: Common::default(),
            kind: EntityKind::Circle(Circle { center: Vec3::ZERO, radius: 10.0 }),
        });
        d.blocks.insert("PDF-SYM-77".into(), std::sync::Arc::new(b));
    }
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let attrib = Attrib {
        tag: "TAG".into(),
        text: text(tag, at.0, at.1, 2.0),
        invisible: false,
        constant: false,
        prompt: String::new(),
        props: AttribProps::default(),
        multiline: None,
        modes: AttribModes::default(),
    };
    let ins = Insert {
        block: "PDF-SYM-77".into(),
        insert: Vec3::new(at.0, at.1, 0.0),
        scale: Vec3::new(1.0, 1.0, 1.0),
        rotation: 0.0,
        attribs: vec![attrib],
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
        clip: None,
    };
    d.add(&Space::Model, common(), EntityKind::Insert(ins)).ok();
    if let Some(off) = line_off {
        let line = cadaddy_doc::Line { a: Vec3::new(at.0 + 10.0, at.1 + off, 0.0), b: Vec3::new(at.0 + 400.0, at.1 + off, 0.0) };
        d.add(&Space::Model, common(), EntityKind::Line(line)).ok();
    }
}

/// A page of a luminaire table drawn with its grid ([`super::super::lightsched::drawn_schedule`])
/// under `title`, and `more` texts printed away from it.
fn schedule_page(title: &str, cols: &[(&str, &str, &[&str])], more: &[(&str, f64, f64)]) -> cadaddy_doc::Drawing {
    let (mut texts, segs) = super::super::lightsched::drawn_schedule(0.2, cols);
    if let Some(t) = texts.first_mut() {
        t.value = title.into();
    }
    let mut page = cadaddy_doc::Drawing::new_imperial();
    for t in &texts {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(&t.value, t.at.x, t.at.y, t.height))).ok();
    }
    for (v, x, y) in more {
        page.add(&Space::Model, Common::default(), EntityKind::Text(text(v, *x, *y, 0.12))).ok();
    }
    for (a, b) in &segs {
        let l = cadaddy_doc::Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) };
        page.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
    }
    page
}

/// A three-storey set with a room of one name on each floor (201, 301, 401) and one enlarged
/// view of it on an electrical sheet, titled `title`: the session, the job and the devices
/// read off the view (a 2-pole receptacle, a fan's connection and a switch, with the view's
/// labels), and where the view's receptacle lands in a room at `x` (all rooms drawn alike).
fn one_room_view_set(title: &str) -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>, impl Fn(f64) -> [f64; 2]) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let room_lines = |s: &mut crate::Session, o: [f64; 2]| {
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
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    room_lines(&mut s, v);
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": title, "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    for x in [10_000.0, 10_400.0, 10_800.0] {
        room_lines(&mut s, [x, 0.0]);
    }
    job.sheet_regions = vec![SheetRegion {
        number: "E-7".into(),
        level: "2".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-7".into(), lo, hi }];
    let room = |n: &str, level: &str, x: f64| json!({"name": "STORAGE", "number": n, "level": level, "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", "Level 2", 10_000.0), room("301", "Level 3", 10_400.0), room("401", "Level 4", 10_800.0)]}));
    }
    let device = |tag: &str, kind: &str, circuit: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        circuit: circuit.into(),
        at: [v[0] + at[0], v[1] + at[1]],
        sheet: "E-7".into(),
        level: "Level 2".into(),
        ..Default::default()
    };
    let read = vec![
        device("6-20R", "receptacle", "P1-15,17", [20.0, 20.0]),
        device("EF", "equipment connection", "P1-4", [120.0, 270.0]),
        device("S", "switch", "", [130.0, 120.0]),
    ];
    (s, job, read, |x: f64| [x + 20.0, 20.0])
}

/// Q6834: a unit plan sheet with one enlarged view ("ENLARGED QUEEN") of a 12' x 24' unit
/// inside 6 in walls drawn on both faces (inches), and the floor's units of the type drawn the
/// same at `rooms` (where the unit's inner corner lies, and whether it is drawn mirrored across
/// its width): places no six-inch grid holds. `features`: the unit's tub, closet wall and
/// vanity (without them the unit reads the same every way); `swing`: a door swing at the
/// entry. The session, the job and the view's devices (a receptacle, a luminaire, a switch,
/// at the unit points [`UNIT_DEVICES`]).
fn unit_fit_set(rooms: &[([f64; 2], bool)], features: bool, swing: bool) -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    // The unit's lines, at `o`, mirrored across its width or not.
    let unit = |s: &mut crate::Session, o: [f64; 2], mirrored: bool| {
        let x = |v: f64| if mirrored { 144.0 - v } else { v };
        let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for (a, b) in [(0.0, 144.0), (-6.0, 150.0)] {
            let (lo, hi) = (a * 2.0, 288.0 - a);
            let (lo, hi) = (if a < 0.0 { -6.0 } else { lo }, if a < 0.0 { 294.0 } else { hi });
            segs.extend([([a, lo], [b, lo]), ([b, lo], [b, hi]), ([b, hi], [a, hi]), ([a, hi], [a, lo])]);
        }
        if features {
            segs.extend([([2.0, 2.0], [32.0, 2.0]), ([32.0, 2.0], [32.0, 62.0]), ([32.0, 62.0], [2.0, 62.0])]);
            segs.extend([([100.0, 210.0], [144.0, 210.0]), ([100.0, 214.0], [144.0, 214.0]), ([100.0, 210.0], [100.0, 214.0])]);
            segs.push(([0.0, 120.0], [24.0, 120.0]));
        }
        for (a, b) in segs {
            line(s, [o[0] + x(a[0]), o[1] + a[1]], [o[0] + x(b[0]), o[1] + b[1]]);
        }
        if swing {
            let (start, end) = if mirrored { (180.0, 270.0) } else { (270.0, 360.0) };
            s.execute("arc", &json!({"center": [o[0] + x(108.0), o[1] + 288.0], "radius": 32.0, "start": start, "end": end})).unwrap();
        }
    };
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    unit(&mut s, v, false);
    s.execute("text", &json!({"at": [v[0], v[1] - 25.0], "text": "ENLARGED QUEEN", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 34.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    for (o, mirrored) in rooms {
        unit(&mut s, *o, *mirrored);
    }
    job.sheet_regions = vec![SheetRegion {
        number: "E-7".into(),
        level: "2".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-7".into(), lo, hi }];
    let outlines: Vec<Value> = rooms
        .iter()
        .enumerate()
        .map(|(i, (o, _))| {
            json!({"name": "QUEEN", "number": format!("2{:02}", i + 1), "level": "Level 2",
                "outline": [[o[0], o[1]], [o[0] + 144.0, o[1]], [o[0] + 144.0, o[1] + 288.0], [o[0], o[1] + 288.0]]})
        })
        .collect();
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": outlines }));
    }
    let read = UNIT_DEVICES
        .iter()
        .map(|(handle, kind, at)| super::super::readers::ReadDevice {
            tag: kind.to_ascii_uppercase(),
            kind: (*kind).into(),
            circuit: "U-1".into(),
            handle: (*handle).into(),
            at: [v[0] + at[0], v[1] + at[1]],
            sheet: "E-7".into(),
            level: "Level 2".into(),
            ..Default::default()
        })
        .collect();
    (s, job, read)
}

/// The devices [`unit_fit_set`]'s view draws: handle, kind, the unit point.
const UNIT_DEVICES: [(&str, &str, [f64; 2]); 3] =
    [("REC", "receptacle", [3.0, 150.0]), ("LUM", "luminaire", [72.0, 160.0]), ("SW", "switch", [141.0, 250.0])];

/// Where [`unit_fit_set`]'s room `o` (mirrored or not) has the unit point `p`.
fn unit_point(o: [f64; 2], mirrored: bool, p: [f64; 2]) -> [f64; 2] {
    [o[0] + if mirrored { 144.0 - p[0] } else { p[0] }, o[1] + p[1]]
}

/// Q6721: one unit plan sheet with two enlarged views drawn alike (12' x 24', inches): the
/// typical unit's (`typical`), a receptacle at (20, 20), and its accessible variant's
/// (`accessible`), a receptacle at (120, 260); rooms named `names` at x = 10000, 10400,
/// 10800... on one floor, drawn as the views are. The session, the job and the views' devices.
fn variant_plans_set(typical: &str, accessible: &str, names: &[&str]) -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let room_lines = |s: &mut crate::Session, o: [f64; 2]| {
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
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let views = [([x0 + 300.0, 200.0], typical), ([x0 + 1000.0, 200.0], accessible)];
    for (v, title) in views {
        room_lines(&mut s, v);
        s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": title, "height": 7.4})).unwrap();
        s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    }
    let hi = s.doc().unwrap().handseed;
    let xs: Vec<f64> = (0..names.len()).map(|i| 10_000.0 + 400.0 * i as f64).collect();
    for x in &xs {
        room_lines(&mut s, [*x, 0.0]);
    }
    job.sheet_regions = vec![SheetRegion {
        number: "E-7".into(),
        level: "2".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-7".into(), lo, hi }];
    let rooms: Vec<Value> = names
        .iter()
        .zip(&xs)
        .enumerate()
        .map(|(i, (n, x))| json!({"name": n, "number": format!("2{:02}", i + 1), "level": "Level 2", "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]}))
        .collect();
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    let device = |handle: &str, v: [f64; 2], at: [f64; 2]| super::super::readers::ReadDevice {
        tag: "R".into(),
        kind: "receptacle".into(),
        circuit: "U-1".into(),
        handle: handle.into(),
        at: [v[0] + at[0], v[1] + at[1]],
        sheet: "E-7".into(),
        level: "Level 2".into(),
        ..Default::default()
    };
    let read = vec![
        device("TYP", views[0].0, [20.0, 20.0]),
        device("ACC", views[1].0, [120.0, 260.0]),
        // A third so the sheet is looked at (a sheet of one or two devices is no unit plan).
        device("TYP2", views[0].0, [130.0, 140.0]),
    ];
    (s, job, read)
}

/// A two-storey set of guest rooms (inches): two of a type a typical-room view is drawn for
/// (`KING`, 12' × 24') and two of a wider variant of it no view is drawn for (named `wide`,
/// 16' × 24'), and a corridor; the view (`title`) letters the unit's panel (`PNLBD 'U'`) and
/// draws three devices. The session, the job, the view's devices.
fn variant_rooms_set(title: &str, wide: &str) -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let room_lines = |s: &mut crate::Session, o: [f64; 2], w: f64| {
        let mut segs = vec![((0.0, 0.0), (w, 0.0)), ((w, 0.0), (w, 288.0)), ((w, 288.0), (0.0, 288.0)), ((0.0, 288.0), (0.0, 0.0))];
        for k in 1..6 {
            segs.push(((0.0, 48.0 * f64::from(k)), (w, 48.0 * f64::from(k))));
        }
        segs.push(((0.0, 100.0), (60.0, 100.0)));
        segs.push(((w - 44.0, 210.0), (w, 210.0)));
        for ((ax, ay), (bx, by)) in segs {
            line(s, [o[0] + ax, o[1] + ay], [o[0] + bx, o[1] + by]);
        }
    };
    let x0 = 4234.0;
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
    }
    let v = [x0 + 300.0, 200.0];
    room_lines(&mut s, v, 144.0);
    s.execute("text", &json!({"at": [v[0], v[1] - 19.0], "text": title, "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [v[0], v[1] - 28.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    s.execute("text", &json!({"at": [v[0] + 110.0, v[1] + 150.0], "text": "PNLBD 'U'", "height": 3.0})).unwrap();
    let hi = s.doc().unwrap().handseed;
    let rooms = [
        ("KING", "501", "5", 10_000.0, 144.0),
        ("KING", "601", "6", 10_400.0, 144.0),
        (wide, "503", "5", 10_800.0, 192.0),
        (wide, "603", "6", 11_200.0, 192.0),
    ];
    for (_, _, _, x, w) in rooms {
        room_lines(&mut s, [x, 0.0], w);
    }
    job.sheet_regions = vec![SheetRegion {
        number: "E-907".into(),
        level: "5".into(),
        discipline: "E".into(),
        kind: "enlarged_plan".into(),
        rect: [x0, 0.0, x0 + 2000.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "E-907".into(), lo, hi }];
    let mut list: Vec<Value> = rooms
        .iter()
        .map(|(name, n, level, x, w)| json!({"name": name, "number": n, "level": level, "outline": [[x, 0], [x + w, 0], [x + w, 288], [x, 288]]}))
        .collect();
    list.push(json!({"name": "CORRIDOR", "number": "500", "level": "5", "outline": [[10_000, 300], [11_400, 300], [11_400, 360], [10_000, 360]]}));
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": list, "keys": {"stated": 5}}));
    }
    let device = |tag: &str, kind: &str, circuit: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        kind: kind.into(),
        circuit: circuit.into(),
        at: [v[0] + at[0], v[1] + at[1]],
        sheet: "E-907".into(),
        level: "Level 5".into(),
        ..Default::default()
    };
    let read = vec![
        device("GFCI", "receptacle", "U-1", [20.0, 20.0]),
        device("T", "thermostat", "", [120.0, 270.0]),
        device("S", "switch", "", [130.0, 120.0]),
    ];
    (s, job, read)
}

/// Q6433: a job (of its own made-up prints) whose plan prints a tag no legend lists four
/// times: the devices stage writes its "which device is this?" crop in the job's folder in
/// the temporary folder. The session, the job and the crop's path.
fn unlisted_tag_job(prints: &str) -> (crate::Session, GuidedJob, String) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new(prints, JobGoal::Takeoff);
    let _ = std::fs::remove_dir_all(super::super::jobtemp::dir(&job.id));
    job.sheets = Some(
        json!({"sheets": [{"number": "Q-1", "sheet_type": "plan"}, {"number": "Q-2", "sheet_type": "plan"}, {"number": "E1", "sheet_type": "schedule"}]}),
    );
    job.sheets_loaded = true;
    let schedule: Vec<(&str, f64, f64, f64)> = vec![
        ("LIGHTING FIXTURE SCHEDULE", 1000.0, 800.0, 8.0),
        ("TYPE", 1000.0, 785.0, 5.0),
        ("DESCRIPTION", 1030.0, 785.0, 5.0),
        ("A", 1000.0, 772.0, 5.0),
        ("2X4 LED TROFFER", 1030.0, 772.0, 5.0),
        ("B", 1000.0, 760.0, 5.0),
        ("LED DOWNLIGHT", 1030.0, 760.0, 5.0),
    ];
    let mut q1: Vec<(&str, f64, f64)> = vec![("A", 990.0, 772.0)];
    q1.extend((0..5).map(|i| ("A", 100.0 + 40.0 * f64::from(i), 300.0)));
    q1.extend((0..3).map(|i| ("B", 100.0 + 40.0 * f64::from(i), 200.0)));
    q1.extend((0..4).map(|i| ("ZZ", 100.0 + 40.0 * f64::from(i), 100.0))); // unlisted, repeated
    for (texts, syms, name) in [(schedule, q1, "Q-1"), (Vec::new(), vec![("A", 1000.0, 772.0), ("A", 1010.0, 760.0)], "Q-2")] {
        let lo = s.doc().map_or(0, |d| d.handseed);
        add_sheet(&mut s, &texts, &syms);
        let hi = s.doc().map_or(0, |d| d.handseed);
        job.sheet_spans.push(SheetSpan { sheet: name.into(), lo, hi });
    }
    let r = run_devices(&mut s, &mut job).unwrap_or_else(|e| panic!("{e}"));
    let crop = r["devices"]["unknowns"][0]["crop_path"].as_str().unwrap_or_else(|| panic!("no crop: {r:#}")).to_string();
    assert!(std::path::Path::new(&crop).is_file(), "{crop}");
    assert!(std::path::Path::new(&crop).starts_with(super::super::jobtemp::dir(&job.id)), "{crop}");
    (s, job, crop)
}

/// A made-up set of `levels` floors, each level's plan on a sheet of its own (side by side):
/// a titled plan view with its scale line, an elevation beside it, and `filler` lines of
/// linework per sheet. Returns the session and its building spec.
fn many_level_set(levels: u32, filler: u32) -> (crate::Session, cadaddy_walk3d::BuildingSpec) {
    let mut s = crate::Session::new();
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        let common = || Common { layer: "PDF".into(), ..Common::default() };
        let seg = |d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (cadaddy_geom::Vec3::new(a[0], a[1], 0.0), cadaddy_geom::Vec3::new(b[0], b[1], 0.0));
            d.add(&Space::Model, common(), EntityKind::Line(cadaddy_doc::Line { a, b })).ok();
        };
        for i in 0..levels {
            let x0 = 2000.0 * f64::from(i);
            for (a, b) in [([0.0, 0.0], [1000.0, 0.0]), ([1000.0, 0.0], [1000.0, 800.0]), ([1000.0, 800.0], [0.0, 800.0]), ([0.0, 800.0], [0.0, 0.0])]
            {
                seg(d, [x0 + a[0], a[1]], [x0 + b[0], b[1]]);
            }
            for (v, title) in [([x0 + 100.0, 120.0], format!("LEVEL {} FLOOR PLAN", i + 1)), ([x0 + 700.0, 120.0], "NORTH ELEVATION".to_string())] {
                for k in 0..4 {
                    let y = v[1] + 40.0 + 60.0 * f64::from(k);
                    seg(d, [v[0], y], [v[0] + 200.0, y]);
                    seg(d, [v[0] + 50.0 * f64::from(k), v[1] + 40.0], [v[0] + 50.0 * f64::from(k), v[1] + 220.0]);
                }
                d.add(&Space::Model, common(), EntityKind::Text(text(&title, v[0], v[1] - 19.0, 7.4))).ok();
                d.add(&Space::Model, common(), EntityKind::Text(text("SCALE: 1/4\" = 1'-0\"", v[0], v[1] - 28.0, 4.6))).ok();
            }
            for k in 0..filler {
                let (x, y) = (x0 + 20.0 + f64::from(k % 90) * 10.0, 400.0 + f64::from(k / 90 % 35) * 10.0);
                seg(d, [x, y], [x + 6.0, y + 3.0]);
            }
        }
    }
    let lv: Vec<Value> = (0..levels)
        .map(|i| {
            let x0 = 2000.0 * f64::from(i);
            json!({"name": format!("Level {}", i + 1), "elevation_ft": 12.0 * f64::from(i), "height_ft": 12.0, "ceiling_ft": 9.0,
                "region": [x0 + 100.0, 100.0, x0 + 600.0, 700.0]})
        })
        .collect();
    let sh: Vec<Value> = (0..levels)
        .map(|i| {
            let x0 = 2000.0 * f64::from(i);
            json!({"number": format!("A-{}", 101 + i), "discipline": "A", "level": format!("Level {}", i + 1), "rect": [x0, 0.0, x0 + 1000.0, 800.0]})
        })
        .collect();
    let sp = serde_json::from_value(json!({"units_per_foot": 12.0, "levels": lv, "sheets": sh})).unwrap_or_else(|e| panic!("{e}"));
    (s, sp)
}

/// Q6720: a made-up set on one level (inches; the rooms stage names it `Level 1`, the sheets
/// `1`), the corridor 100..900 x 300..360 and a small named room. The electrical plan E-101 (drawn 4000 right of the level's plan) prints its
/// keynotes: 1 (the corridor's lights on sensors only, no manual control), 2 (no receptacles,
/// its marker in the room) and 3 (no receptacle within 3 ft of something: limited). Its
/// devices, on the level's plan already (the placer's work): the corridor's four luminaires and
/// its occupancy sensor; in the corridor a switch symbol it draws, a switch made from its
/// lettering alone, a switch read off the mechanical plan M-101, one a check inferred from the
/// architect's sheet A-601, and a receptacle; in the room a switch and a receptacle it draws.
fn no_manual_control_set() -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>) {
    let mut s = crate::Session::new();
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        for (v, x, y, h) in [
            ("ELECTRICAL KEYNOTES:", 4700.0, 760.0, 6.0),
            ("1. CORRIDOR LIGHTING CONTROLLED BY OCCUPANCY SENSORS ONLY, NO MANUAL CONTROL.", 4700.0, 748.0, 4.0),
            ("2. NO CONVENIENCE RECEPTACLES.", 4700.0, 740.0, 4.0),
            ("3. NO RECEPTACLE WITHIN 3 FT OF RACKS.", 4700.0, 732.0, 4.0),
            ("2", 4250.0, 560.0, 4.0),
        ] {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [0, 0, 1000, 800]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 1000, 800]},
            {"number": "E-101", "discipline": "E", "level": "Level 1", "rect": [4000, 0, 5000, 800]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "A-101", "discipline": "A", "type": "plan", "level": "1"},
        {"number": "M-101", "discipline": "M", "type": "plan", "level": "1"},
        {"number": "E-101", "discipline": "E", "type": "plan", "level": "1"}
    ]}));
    job.sheets_loaded = true;
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 800.0], ..region("A-101", "1", "A", "plan", 0.0) });
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 800.0], ..region("M-101", "1", "M", "plan", 2000.0) });
    job.sheet_regions.push(SheetRegion { rect: [4000.0, 0.0, 5000.0, 800.0], ..region("E-101", "1", "E", "plan", 4000.0) });
    let rooms = json!({"rooms": [
        {"name": "SNACK ALCOVE", "number": "112", "level": "Level 1", "outline": [[200, 500], [296, 500], [296, 596], [200, 596]]},
        {"name": "CORRIDOR", "number": "100", "level": "Level 1", "outline": [[100, 300], [900, 300], [900, 360], [100, 360]]}
    ]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(rooms);
    }
    let dev = |tag: &str, kind: &str, x: f64, y: f64, n: u32| super::super::readers::ReadDevice {
        tag: tag.into(),
        at: [x, y],
        sheet: "E-101".into(),
        level: "1".into(),
        circuit: "L1-7".into(),
        kind: kind.into(),
        handle: format!("{:X}", 0x7700 + n),
        ..super::super::readers::ReadDevice::default()
    };
    let mut devices: Vec<super::super::readers::ReadDevice> =
        [200.0, 400.0, 600.0, 800.0].iter().zip(1..).map(|(x, n)| dev("A", "luminaire", x + 5.0, 331.0, n)).collect();
    devices.push(dev("OS", "", 400.0, 335.0, 5));
    devices.push(dev("S", "", 850.0, 304.0, 6));
    devices.push(super::super::readers::ReadDevice {
        label_at: Some([4650.0, 340.0]),
        spot: super::super::labelspot::Spot::Label.basis("a", "E-101"),
        ..dev("S", "", 650.0, 340.0, 7)
    });
    devices.push(super::super::readers::ReadDevice { sheet: "M-101".into(), circuit: String::new(), ..dev("S", "", 300.0, 306.0, 8) });
    devices.push(super::super::readers::ReadDevice {
        sheet: "A-601".into(),
        circuit: String::new(),
        handle: String::new(),
        made: "inferred".into(),
        derived: "inferred: drawn on the architectural sheet A-601 (WALL SWITCH)".into(),
        ..dev("S", "switch", 500.0, 354.0, 9)
    });
    devices.push(dev("", "receptacle", 450.0, 302.0, 10));
    devices.push(dev("S", "", 240.0, 506.0, 11));
    devices.push(dev("", "receptacle", 270.0, 590.0, 12));
    (s, job, devices)
}

/// The switch-kind devices in the corridor and in the room of [`no_manual_control_set`], as
/// the spec's tags have them (feet).
fn switch_tags(s: &crate::Session) -> (usize, usize) {
    let (sp, _) = super::super::bspec::current(s, "test").unwrap_or_else(|e| panic!("{e}"));
    let switches: Vec<[f64; 2]> = sp.tags.iter().filter(|t| t.kind.contains("switch")).map(|t| [t.at_ft[0] * 12.0, t.at_ft[1] * 12.0]).collect();
    let corridor = switches.iter().filter(|p| p[0] > 100.0 && p[0] < 900.0 && p[1] > 300.0 && p[1] < 360.0).count();
    let room = switches.iter().filter(|p| p[0] > 200.0 && p[0] < 296.0 && p[1] > 500.0 && p[1] < 596.0).count();
    (corridor, room)
}

/// Q6612: a made-up set of three sheets on one level (inches): the architect's floor plan
/// A-101 and ceiling plan A-601 (drawn 60 right of and 30 up from the floor plan's spot on its
/// page, both printing ten room numbers), and the electrical plan E-101. A-601's legend draws
/// a can light (a circle with a stroke across it) and A-601 draws two in a small named room
/// and four in the corridor; E-101 has the corridor's four luminaires only (`in_room`: and
/// that many in the room). The room is a finding with both counts and both sheets, its two
/// lights are built inferred and unsure with a proposed circuit, and the RFI list holds it.
fn architect_objects_set(in_room: usize) -> (crate::Session, GuidedJob, Vec<super::super::readers::ReadDevice>) {
    let mut s = crate::Session::new();
    let common = || Common { layer: "PDF".into(), ..Common::default() };
    let ceiling = |p: [f64; 2]| [p[0] + 2060.0, p[1] + 30.0];
    {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        for i in 0..10_u32 {
            let p = [100.0 + 160.0 * f64::from(i % 5), 120.0 + 500.0 * f64::from(i / 5)];
            let n = (101 + i).to_string();
            d.add(&Space::Model, common(), EntityKind::Text(text(&n, p[0], p[1], 6.0))).ok();
            let q = ceiling(p);
            d.add(&Space::Model, common(), EntityKind::Text(text(&n, q[0], q[1], 6.0))).ok();
        }
        // The ceiling plan's legend.
        for (v, x, y, h) in [("CEILING LEGEND", 2850.0, 760.0, 8.0), ("RECESSED", 2880.0, 731.0, 3.0), ("DOWN LIGHT", 2880.0, 727.0, 3.0)] {
            d.add(&Space::Model, common(), EntityKind::Text(text(v, x, y, h))).ok();
        }
        let can = |d: &mut cadaddy_doc::Drawing, c: [f64; 2]| {
            d.add(&Space::Model, common(), EntityKind::Circle(Circle { center: Vec3::new(c[0], c[1], 0.0), radius: 2.5 })).ok();
            let l = cadaddy_doc::Line { a: Vec3::new(c[0] - 1.8, c[1] - 1.8, 0.0), b: Vec3::new(c[0] + 1.8, c[1] + 1.8, 0.0) };
            d.add(&Space::Model, common(), EntityKind::Line(l)).ok();
        };
        can(d, [2865.0, 730.0]);
        // Two in the room, four in the corridor.
        for p in [[230.0, 548.0], [266.0, 548.0], [200.0, 330.0], [400.0, 330.0], [600.0, 330.0], [800.0, 330.0]] {
            can(d, ceiling(p));
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [0, 0, 1000, 800]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 1000, 800]},
            {"number": "E-101", "discipline": "E", "level": "Level 1", "rect": [4000, 0, 5000, 800]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    job.sheets = Some(json!({"sheets": [
        {"number": "A-101", "discipline": "A", "type": "plan", "level": "1"},
        {"number": "A-601", "discipline": "A", "type": "rcp", "level": "1"},
        {"number": "E-101", "discipline": "E", "type": "plan", "level": "1"}
    ]}));
    job.sheets_loaded = true;
    job.sheet_regions.push(SheetRegion { rect: [0.0, 0.0, 1000.0, 800.0], ..region("A-101", "1", "A", "plan", 0.0) });
    job.sheet_regions.push(SheetRegion { rect: [2000.0, 0.0, 3000.0, 800.0], ..region("A-601", "1", "A", "rcp", 2000.0) });
    job.sheet_regions.push(SheetRegion { rect: [4000.0, 0.0, 5000.0, 800.0], ..region("E-101", "1", "E", "plan", 4000.0) });
    let rooms = json!({"rooms": [
        {"name": "SNACK ALCOVE", "number": "112", "level": "1", "outline": [[200, 500], [296, 500], [296, 596], [200, 596]]},
        {"name": "CORRIDOR", "number": "100", "level": "1", "outline": [[100, 300], [900, 300], [900, 360], [100, 360]]}
    ]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(rooms);
    }
    // The electrical plan's luminaires, on the level's plan already (the placer's work).
    let lum = |x: f64, y: f64| super::super::readers::ReadDevice {
        tag: "A".into(),
        at: [x, y],
        sheet: "E-101".into(),
        level: "1".into(),
        circuit: "L1-7".into(),
        kind: "luminaire".into(),
        ifc_class: "IfcLightFixture".into(),
        ..super::super::readers::ReadDevice::default()
    };
    let mut devices: Vec<super::super::readers::ReadDevice> = [200.0, 400.0, 600.0, 800.0].iter().map(|x| lum(x + 5.0, 331.0)).collect();
    devices.extend([230.0, 266.0].iter().take(in_room).map(|x| lum(*x, 550.0)));
    (s, job, devices)
}

/// Q6284: sheets of one size in one title block (a border and a title strip every sheet
/// draws), side by side, 2000 units apart: the floor plan of building one, its mechanical plan
/// over the same walls, an electrical plan of another building, and an electrical plan of
/// building one drawn 60 units right and 36 up on its page. No tags anywhere.
fn frame_sheets() -> (crate::Session, cadaddy_walk3d::BuildingSpec) {
    let mut s = crate::Session::new();
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        d.add(
            &Space::Model,
            Common { layer: "PDF".into(), ..Common::default() },
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
        )
        .ok();
    };
    // A building's walls: its outline, partitions at uneven spacing, and short stubs (closets,
    // jambs) placed by a fixed sequence, so the plan fits itself in one place only.
    let walls = |outline: [f64; 4], xs: &[f64], ys: &[f64], seed: u64| {
        let mut segs = vec![
            ([outline[0], outline[1]], [outline[2], outline[1]]),
            ([outline[2], outline[1]], [outline[2], outline[3]]),
            ([outline[2], outline[3]], [outline[0], outline[3]]),
            ([outline[0], outline[3]], [outline[0], outline[1]]),
        ];
        segs.extend(xs.iter().map(|x| ([*x, outline[1]], [*x, outline[3]])));
        segs.extend(ys.iter().map(|y| ([outline[0], *y], [outline[2], *y])));
        let mut r = seed;
        let mut next = |n: f64| {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
        };
        for _ in 0..40 {
            let (x, y, l) = (outline[0] + next(outline[2] - outline[0]), outline[1] + next(outline[3] - outline[1]), 40.0 + next(80.0));
            if next(1.0) < 0.5 { segs.push(([x, y], [x + l, y])) } else { segs.push(([x, y], [x, y + l])) }
        }
        segs
    };
    let one = walls([100.0, 150.0, 1300.0, 900.0], &[270.0, 410.0, 620.0, 740.0, 950.0, 1100.0, 1210.0], &[300.0, 420.0, 610.0, 760.0], 7);
    let two = walls([180.0, 260.0, 1380.0, 1020.0], &[330.0, 455.0, 560.0, 800.0, 1015.0, 1270.0], &[380.0, 530.0, 700.0, 880.0], 99);
    let ducts: Vec<([f64; 2], [f64; 2])> = (0..6).map(|i| ([300.0, 200.0 + 110.0 * f64::from(i)], [1150.0, 230.0 + 110.0 * f64::from(i)])).collect();
    // (sheet's left edge, its plan's walls and how far its page moves them, its own lines)
    // E-103 draws building one's walls exactly, but its view is another building's unit of the
    // same type (a complex repeats a few unit plans): its title says so.
    let sheets: [(f64, &[([f64; 2], [f64; 2])], [f64; 2], &[([f64; 2], [f64; 2])]); 6] = [
        (0.0, &one, [0.0, 0.0], &[]),
        (2000.0, &one, [0.0, 0.0], &ducts),
        (4000.0, &two, [0.0, 0.0], &[]),
        (6000.0, &one, [60.0, 36.0], &[]),
        (8000.0, &[], [0.0, 0.0], &[]),
        (10000.0, &one, [0.0, 0.0], &[]),
    ];
    for (x0, plan, shift, own) in sheets {
        // The title block: a border, the title strip and its boxes.
        for (a, b) in [
            ([20.0, 20.0], [1708.0, 20.0]),
            ([1708.0, 20.0], [1708.0, 1132.0]),
            ([1708.0, 1132.0], [20.0, 1132.0]),
            ([20.0, 1132.0], [20.0, 20.0]),
            ([1500.0, 20.0], [1500.0, 1132.0]),
            ([1500.0, 300.0], [1708.0, 300.0]),
            ([1500.0, 700.0], [1708.0, 700.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        for (a, b) in plan.iter().chain(own.iter()) {
            line([x0 + a[0] + shift[0], a[1] + shift[1]], [x0 + b[0] + shift[0], b[1] + shift[1]]);
        }
    }
    for (x0, title) in [(0.0, "BUILDING 1 - UNIT 1 -"), (2000.0, "BUILDING 1 - UNIT 1 -"), (10000.0, "BUILDING 2 - UNIT 4 -")] {
        d.add(&Space::Model, Common { layer: "PDF".into(), ..Common::default() }, EntityKind::Text(text(title, x0 + 120.0, 60.0, 8.0))).ok();
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0, "region": [60, 100, 1450, 1060]}],
        "sheets": [
            {"number": "A-101", "discipline": "A", "level": "Level 1", "rect": [0, 0, 1728, 1152]},
            {"number": "M-101", "discipline": "M", "level": "Level 1", "rect": [2000, 0, 3728, 1152]},
            {"number": "E-101", "discipline": "E", "level": "Level 1", "rect": [4000, 0, 5728, 1152]},
            {"number": "E-102", "discipline": "E", "level": "Level 1", "rect": [6000, 0, 7728, 1152]},
            {"number": "P-101", "discipline": "P", "level": "Level 1", "rect": [8000, 0, 9728, 1152]},
            {"number": "E-103", "discipline": "E", "level": "Level 1", "rect": [10000, 0, 11728, 1152]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    (s, sp)
}

/// Why the placer's log says `sheet`'s frame placement wasn't used.
fn entry_why(l: &[Value], sheet: &str) -> String {
    l.iter().find(|v| v["sheet"] == sheet && v["method"] == "frame").and_then(|v| v["why_not"].as_str()).unwrap_or_default().to_string()
}

/// Four sheets of one title block, 4000 units apart: a level's plan whose sheet came in at
/// half the job's units per foot (`plan_k` times the walls), a trade's plan of the same walls
/// at `trade_k`, and two sheets of nothing but the title block. No tags anywhere.
fn off_scale_plan_sheets(plan_k: f64, trade_k: f64) -> (crate::Session, cadaddy_walk3d::BuildingSpec) {
    let mut s = crate::Session::new();
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        d.add(
            &Space::Model,
            Common { layer: "PDF".into(), ..Common::default() },
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }),
        )
        .ok();
    };
    // The walls: an outline, partitions at uneven spacing and stubs by a fixed sequence, so
    // the plan fits itself in one place only.
    let mut walls = vec![
        ([100.0, 150.0], [1300.0, 150.0]),
        ([1300.0, 150.0], [1300.0, 900.0]),
        ([1300.0, 900.0], [100.0, 900.0]),
        ([100.0, 900.0], [100.0, 150.0]),
    ];
    walls.extend([270.0, 410.0, 620.0, 740.0, 950.0, 1100.0, 1210.0].iter().map(|x| ([*x, 150.0], [*x, 900.0])));
    walls.extend([300.0, 420.0, 610.0, 760.0].iter().map(|y| ([100.0, *y], [1300.0, *y])));
    let mut r = 7_u64;
    let mut next = |n: f64| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((r >> 33) as f64 / f64::from(1u32 << 31)) * n
    };
    for _ in 0..40 {
        let (x, y, l) = (100.0 + next(1200.0), 150.0 + next(750.0), 40.0 + next(80.0));
        if next(1.0) < 0.5 { walls.push(([x, y], [x + l, y])) } else { walls.push(([x, y], [x, y + l])) }
    }
    for (x0, k) in [(0.0, plan_k), (4000.0, trade_k), (8000.0, 0.0), (12000.0, 0.0)] {
        for (a, b) in [
            ([40.0, 40.0], [3416.0, 40.0]),
            ([3416.0, 40.0], [3416.0, 2264.0]),
            ([3416.0, 2264.0], [40.0, 2264.0]),
            ([40.0, 2264.0], [40.0, 40.0]),
            ([3000.0, 40.0], [3000.0, 2264.0]),
            ([3000.0, 600.0], [3416.0, 600.0]),
            ([3000.0, 1400.0], [3416.0, 1400.0]),
        ] {
            line([x0 + a[0], a[1]], [x0 + b[0], b[1]]);
        }
        if k > 0.0 {
            for (a, b) in &walls {
                line([x0 + k * a[0], k * a[1]], [x0 + k * b[0], k * b[1]]);
            }
        }
    }
    let sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "units_per_foot": 12.0,
        "levels": [{"name": "Roof", "elevation_ft": 30.0, "height_ft": 4.0, "ceiling_ft": 4.0,
            "region": [60.0 * plan_k, 100.0 * plan_k, 1450.0 * plan_k, 1060.0 * plan_k]}],
        "sheets": [
            {"number": "A-401", "discipline": "A", "level": "Roof", "rect": [0, 0, 3456, 2304]},
            {"number": "M-401", "discipline": "M", "level": "Roof", "rect": [4000, 0, 7456, 2304]},
            {"number": "P-401", "discipline": "P", "level": "Roof", "rect": [8000, 0, 11456, 2304]},
            {"number": "E-401", "discipline": "E", "level": "Roof", "rect": [12000, 0, 15456, 2304]}
        ]
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    (s, sp)
}

/// A made-up typical room's mechanical view at `k` units per inch (inches given): an exhaust
/// fan (12" box) whose 4" duct is drawn north as two lines, an elbow (left as a gap, as an
/// arc's short pieces are), then east as a closed duct outline to a wall cap of louvre circles
/// (one drawn as a round outline); a wall's two faces leave the fan southward to nothing.
fn ducted_fan_view(k: f64) -> (Vec<(String, [f64; 2])>, Vec<([f64; 2], [f64; 2], bool)>, Vec<([f64; 2], f64)>, Vec<ViewSeg>) {
    let p = |x: f64, y: f64| [x * k, y * k];
    let labels = vec![("EF".to_string(), p(114.0, 214.0)), ("4\"ø".to_string(), p(111.0, 240.0))];
    let shapes = vec![(p(100.0, 200.0), p(112.0, 212.0), true), (p(113.0, 265.0), p(128.0, 269.5), true)];
    let circles = vec![
        (p(106.0, 206.0), 2.0 * k),
        (p(136.0, 258.0), 2.0 * k),
        (p(136.0, 263.0), 2.0 * k),
        (p(136.0, 268.0), 2.0 * k),
        (p(136.0, 273.0), 2.2 * k),
    ];
    let rect = |a: [f64; 2], b: [f64; 2]| vec![(a, [b[0], a[1]]), ([b[0], a[1]], b), (b, [a[0], b[1]]), ([a[0], b[1]], a)];
    // The fan as a box in a box (housing and grille, sides a duct's width apart) with a
    // round outline at its middle.
    let mut segs: Vec<ViewSeg> = rect(p(100.0, 200.0), p(112.0, 212.0));
    segs.extend(rect(p(100.5, 200.5), p(111.5, 211.5)));
    segs.extend(rect(p(101.0, 201.0), p(110.5, 210.5)));
    // The duct north: both sides, the label's break left out of neither.
    segs.push((p(104.0, 214.5), p(104.0, 262.0)));
    segs.push((p(108.5, 262.0), p(108.5, 214.5)));
    // The elbow's arc as short pieces (under a side's length).
    segs.push((p(108.5, 262.0), p(110.0, 264.5)));
    segs.push((p(110.0, 264.5), p(113.0, 265.0)));
    // East to the wall: a closed duct outline.
    segs.extend(rect(p(113.0, 265.0), p(128.0, 269.5)));
    // The exterior wall's two faces, and a partition's two faces leaving the fan southward.
    segs.push((p(130.0, 150.0), p(130.0, 300.0)));
    segs.push((p(134.0, 150.0), p(134.0, 300.0)));
    segs.push((p(95.0, 205.0), p(95.0, 100.0)));
    segs.push((p(99.5, 100.0), p(99.5, 205.0)));
    (labels, shapes, circles, segs)
}

/// Two rooms of the type on `room_level` (the rooms stage's name for the spec's `Level 2`).
fn typical_rooms_pipe_into_each_room(room_level: &str) {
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
    let room = |n: &str, x: f64| json!({"name": "DOUBLE QUEEN", "number": n, "level": room_level, "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]});
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({"rooms": [room("201", 10_000.0), room("202", 10_200.0)]}));
    }
    let run = |system: &str, level: &str, sheet: &str, points: Vec<[f64; 2]>| cadaddy_walk3d::MepRun {
        system: system.into(),
        level: level.into(),
        points,
        size_in: [2.0, 0.0],
        bottoms_ft: vec![0.0],
        objects: vec!["1A".into()],
        id: "R7".into(),
        encased: false,
        size_source: "tag".into(),
        height_source: "default".into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: None,
        source_sheet: sheet.into(),
        slope_in_per_ft: 0.0,
        made: Default::default(),
        basis: String::new(),
        corrections: Vec::new(),
        storey_points: Default::default(),
    };
    // The sanitary line along the plan's long side; a vent line outside every view.
    let lost = vec![
        run("SAN", "T", "E-6", vec![[4534.0 + 20.0, 220.0], [4534.0 + 20.0, 460.0]]),
        run("V", "T", "E-6", vec![[4234.0 + 1500.0, 900.0], [4234.0 + 1600.0, 900.0]]),
    ];
    // The floor's plan already runs SAN through room 202.
    let mut sp: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10}, {"name": "Level 2", "elevation_ft": 10, "height_ft": 10}],
    }))
    .unwrap();
    sp.mep.runs = vec![run("SAN", "Level 2", "P-2", vec![[10_250.0, 50.0], [10_250.0, 150.0]])];
    let st = stamp_typical_runs(s.doc().unwrap(), &job, &sp, &lost);
    assert_eq!(st.taken, vec![true, false]);
    assert_eq!(st.runs.len(), 1, "room 201 only: {:?}", st.report);
    let r = &st.runs[0];
    assert_eq!((r.level.as_str(), r.system.as_str(), r.id.as_str()), ("Level 2", "SAN", ""));
    assert!(r.points.iter().all(|p| p[0] >= 10_000.0 && p[0] <= 10_144.0 && p[1] >= 0.0 && p[1] <= 288.0), "{:?}", r.points);
    assert!((r.points[1][1] - r.points[0][1]).abs() > 100.0, "it runs along the room: {:?}", r.points);
    // No plan draws it in room 201: derived from the typical room's view, with its basis
    // (drawn, it would pass for the engineer's line in that room).
    assert_eq!(r.made, cadaddy_walk3d::Made::Derived);
    assert!(r.basis.starts_with("derived: the typical room view") && r.basis.contains("room 201"), "{}", r.basis);
    assert!(lost.iter().all(|l| l.made.is_drawn()), "the view's own run stays drawn");
}

/// Four floors of one room type (TWIN SUITE, 144 x 288) under a typical enlarged view on P-9:
/// floor 3's rooms at x 10 000 and 10 200, floor 4's and floor 6's the same rooms 20 000 and
/// 40 000 along (they stack), floor 5's one room turned (no room of its type stacks with it).
fn stacked_floors() -> (crate::Session, GuidedJob) {
    let mut s = crate::Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let line = |s: &mut crate::Session, a: [f64; 2], b: [f64; 2]| {
        s.execute("line", &json!({"points": [a, b]})).unwrap();
    };
    let room_lines = |s: &mut crate::Session, x: f64, y: f64| {
        for (a, b) in [([0.0, 0.0], [144.0, 0.0]), ([144.0, 0.0], [144.0, 288.0]), ([144.0, 288.0], [0.0, 288.0]), ([0.0, 288.0], [0.0, 0.0])] {
            line(s, [x + a[0], y + a[1]], [x + b[0], y + b[1]]);
        }
        for k in 1..6 {
            line(s, [x, y + 48.0 * f64::from(k)], [x + 144.0, y + 48.0 * f64::from(k)]);
        }
        line(s, [x, y + 24.0], [x + 60.0, y + 24.0]);
    };
    let lo = s.doc().unwrap().handseed;
    for (a, b) in [([0.0, 0.0], [2000.0, 0.0]), ([2000.0, 0.0], [2000.0, 1400.0]), ([2000.0, 1400.0], [0.0, 1400.0]), ([0.0, 1400.0], [0.0, 0.0])] {
        line(&mut s, [4234.0 + a[0], a[1]], [4234.0 + b[0], b[1]]);
    }
    room_lines(&mut s, 4534.0, 200.0);
    s.execute("text", &json!({"at": [4534.0, 181.0], "text": "ENLARGED TWIN SUITE", "height": 7.4})).unwrap();
    s.execute("text", &json!({"at": [4534.0, 172.0], "text": "SCALE: 1/4\" = 1'-0\"", "height": 4.6})).unwrap();
    let hi = s.doc().unwrap().handseed;
    job.sheet_regions = vec![SheetRegion {
        number: "P-9".into(),
        level: "T".into(),
        discipline: "P".into(),
        kind: "enlarged_plan".into(),
        rect: [4234.0, 0.0, 6234.0, 1400.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }];
    job.sheet_spans = vec![SheetSpan { sheet: "P-9".into(), lo, hi }];
    let mut rooms = Vec::new();
    for (level, along) in [("3", 0.0), ("4", 20_000.0), ("6", 40_000.0)] {
        for (k, x) in [10_000.0, 10_200.0].into_iter().enumerate() {
            let x = x + along;
            room_lines(&mut s, x, 0.0);
            rooms.push(json!({"name": "TWIN SUITE", "number": format!("{level}7{}", k + 1), "level": level,
                "outline": [[x, 0], [x + 144.0, 0], [x + 144.0, 288], [x, 288]]}));
        }
    }
    rooms.push(json!({"name": "TWIN SUITE", "number": "571", "level": "5", "outline": [[40_000, 0], [40_288, 0], [40_288, 144], [40_000, 144]]}));
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.result = Some(json!({ "rooms": rooms }));
    }
    (s, job)
}

/// Three storeys' plans side by side (storey `i` at x = 4000 i, inches): a 200' x 60' shell
/// of 8" walls, its south face broken by openings, a corridor wall 33'-4" up and ten rooms
/// north of it, numbered by the storey's digit. Level 1 draws three 6 7/8" pieces 2'-6" to
/// 6'-7" outside its south face (a canopy's), Level 3 one 2' piece 3' outside its west face;
/// no grids. The session, its spec stored.
fn stray_piece_storeys() -> crate::Session {
    use cadaddy_doc::{Drawing, Entity, Line};
    let mut d = Drawing::default();
    let line = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| {
        let h = cadaddy_doc::Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
        e.common.layer = "A-WALL".into();
        d.model.push(e);
    };
    let rect = |d: &mut Drawing, (x0, y0): (f64, f64), (x1, y1): (f64, f64)| {
        for (a, b) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
            line(d, a, b);
        }
    };
    for i in 0..3 {
        let ox = 4000.0 * f64::from(i);
        // The south face broken by 3' openings every 33'-4"; the other faces whole.
        let mut x0 = 0.0;
        for gap in [400.0f64, 800.0, 1200.0, 1600.0, 2000.0, 2400.0] {
            let x1 = gap;
            line(&mut d, (ox + x0, 0.0), (ox + x1, 0.0));
            line(&mut d, (ox + x0.max(8.0), 8.0), (ox + x1.min(2392.0), 8.0));
            if x1 < 2400.0 {
                line(&mut d, (ox + x1, 0.0), (ox + x1, 8.0));
                line(&mut d, (ox + x1 + 36.0, 0.0), (ox + x1 + 36.0, 8.0));
            }
            x0 = x1 + 36.0;
        }
        line(&mut d, (ox + 2400.0, 0.0), (ox + 2400.0, 720.0));
        line(&mut d, (ox + 2400.0, 720.0), (ox, 720.0));
        line(&mut d, (ox, 720.0), (ox, 0.0));
        line(&mut d, (ox + 2392.0, 8.0), (ox + 2392.0, 712.0));
        line(&mut d, (ox + 2392.0, 712.0), (ox + 8.0, 712.0));
        line(&mut d, (ox + 8.0, 712.0), (ox + 8.0, 8.0));
        line(&mut d, (ox + 8.0, 400.0), (ox + 2392.0, 400.0));
        line(&mut d, (ox + 8.0, 408.0), (ox + 2392.0, 408.0));
        for k in 1..10 {
            let x = ox + 240.0 * f64::from(k);
            line(&mut d, (x - 4.0, 408.0), (x - 4.0, 712.0));
            line(&mut d, (x + 4.0, 408.0), (x + 4.0, 712.0));
        }
    }
    for x in [600.0, 1000.0, 1500.0] {
        rect(&mut d, (x, -78.875), (x + 6.875, -30.0));
    }
    rect(&mut d, (8000.0 - 36.0 - 6.875, 300.0), (8000.0 - 36.0, 324.0));
    let mut s = crate::Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    for i in 0..3 {
        let ox = 4000.0 * f64::from(i);
        for k in 0..10 {
            let at = [ox + 240.0 * f64::from(k) + 100.0, 560.0];
            s.execute("text", &json!({"at": at, "text": format!("{}{:02}", i + 1, k + 1), "height": 8})).unwrap();
        }
    }
    let levels: Vec<Value> = (0..3)
        .map(|i| {
            let ox = 4000.0 * f64::from(i);
            json!({"name": format!("Level {}", i + 1), "elevation_ft": 10 * i, "height_ft": 10, "region": [ox - 300.0, -300, ox + 2700.0, 1000]})
        })
        .collect();
    let spec = json!({
        "version": 1, "units_per_foot": 12, "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "CMU-8"}],
        "wall_types": [{"name": "CMU-8", "thickness_in": 8}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    s
}

use super::*;

fn region(number: &str, level: &str, discipline: &str, kind: &str, x: f64) -> SheetRegion {
    SheetRegion {
        number: number.into(),
        level: level.into(),
        discipline: discipline.into(),
        kind: kind.into(),
        rect: [x, 0.0, x + 100.0, 80.0],
        area: None,
        title_block: None,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }
}

/// A view of crossing lines (300 square) at (x, y), titled under it over its scale (`None`:
/// untitled).
fn drawn_view(d: &mut cadaddy_doc::Drawing, x: f64, y: f64, title: Option<&str>) {
    use cadaddy_doc::{Common, EntityKind, HAlign, Line, Space, Text, VAlign, geom::Vec3};
    let mut line = |a: [f64; 2], b: [f64; 2]| {
        let l = Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
    };
    for i in 0..6 {
        let at = x + f64::from(i) * 60.0;
        line([at, y], [at, y + 300.0]);
        line([x, y + f64::from(i) * 60.0], [x + 300.0, y + f64::from(i) * 60.0]);
    }
    let Some(title) = title else { return };
    for (value, dy, h) in [(title, 20.0, 8.0), ("SCALE: 1/4\" = 1'-0\"", 32.0, 4.0)] {
        let t = Text {
            insert: Vec3::new(x, y - dy, 0.0),
            align_pt: None,
            height: h,
            value: value.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Text(t));
    }
}

/// Sheet `number` printing level 1's plan under level 2's: one region per view.
fn two_views(number: &str, discipline: &str, x: f64) -> Vec<SheetRegion> {
    let view = |level: &str, y0: f64, y1: f64| SheetRegion {
        view: Some(SheetView { title: format!("LEVEL {level} PLAN"), rect: [x, y0, x + 100.0, y1] }),
        ..region(number, level, discipline, "plan", x)
    };
    vec![view("1", 0.0, 40.0), view("2", 40.0, 80.0)]
}

// ─── Sheet furniture and site sheets build nothing (Q5273) ───

fn line(s: &mut crate::Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut crate::Session, x0: f64, y0: f64, x1: f64, y1: f64) {
    line(s, [x0, y0], [x1, y0]);
    line(s, [x1, y0], [x1, y1]);
    line(s, [x1, y1], [x0, y1]);
    line(s, [x0, y1], [x0, y0]);
}

/// The made-up sheet's rectangle (inches, a 1/8" plan's sheet units).
const SHEET: [f64; 4] = [-200.0, -200.0, 1000.0, 700.0];

/// A plan sheet as a print set plots it, everything on the wall pen: a 40' × 30' floor (6"
/// walls, a 4" partition with a door, OFFICE and LOBBY), a double ruled border, a title-block
/// strip on the right (two full-height rules, rows ruled in pairs that close boxes around the
/// firm's name and the project name) and a round review stamp in the strip.
fn furnished_sheet() -> crate::Session {
    let mut s = crate::Session::new();
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    rect(&mut s, 0.0, 0.0, 480.0, 360.0);
    rect(&mut s, 6.0, 6.0, 474.0, 354.0);
    for x in [238.0, 242.0] {
        line(&mut s, [x, 6.0], [x, 150.0]);
        line(&mut s, [x, 186.0], [x, 354.0]);
    }
    // The border.
    rect(&mut s, -185.0, -185.0, 985.0, 685.0);
    rect(&mut s, -179.0, -179.0, 979.0, 679.0);
    // The title block: its rules, and rows in pairs 8" apart.
    line(&mut s, [880.0, -179.0], [880.0, 679.0]);
    line(&mut s, [886.0, -179.0], [886.0, 679.0]);
    for y in [0.0, 100.0, 200.0, 300.0] {
        line(&mut s, [886.0, y], [979.0, y]);
        line(&mut s, [886.0, y + 8.0], [979.0, y + 8.0]);
    }
    // The stamp.
    s.execute("circle", &json!({"center": [930.0, 450.0], "radius": 30.0})).unwrap();
    s.execute("circle", &json!({"center": [930.0, 450.0], "radius": 24.0})).unwrap();
    s.execute("layer.new", &json!({"name": "A-DOOR", "current": true})).unwrap();
    s.execute("arc", &json!({"center": [240.0, 150.0], "radius": 36.0, "start": 0.0, "end": 90.0})).unwrap();
    s.execute("layer.new", &json!({"name": "A-AREA-IDEN", "current": true})).unwrap();
    for (t, x, y, h) in [
        ("OFFICE", 100.0, 180.0, 8.0),
        ("101", 100.0, 160.0, 6.0),
        ("LOBBY", 340.0, 180.0, 8.0),
        ("102", 340.0, 160.0, 6.0),
        ("ACME DESIGN GROUP", 895.0, 150.0, 6.0),
        ("SAMPLE INN", 895.0, 250.0, 6.0),
        ("OWNER COPY", 905.0, 450.0, 5.0),
    ] {
        s.execute("text", &json!({"at": [x, y], "text": t, "height": h})).unwrap();
    }
    s
}

fn a_plan(area: Option<[f64; 4]>, title_block: Option<[f64; 4]>) -> SheetRegion {
    SheetRegion {
        number: "A111".into(),
        level: "1".into(),
        discipline: "A".into(),
        kind: "plan".into(),
        rect: SHEET,
        area,
        title_block,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    }
}

/// Built walls: how many, and how many have their middle off the floor's footprint.
fn walls_built(s: &crate::Session) -> (usize, usize) {
    let d = s.doc().unwrap();
    let walls: Vec<_> = d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall")).collect();
    let off = walls
        .iter()
        .filter(|e| {
            let c = cadaddy_doc::entity_bounds(d, e, 0).center();
            !(c.x >= -12.0 && c.x <= 492.0 && c.y >= -12.0 && c.y <= 372.0)
        })
        .count();
    (walls.len(), off)
}

fn build_job(s: &mut crate::Session, job: &GuidedJob) -> Value {
    let levels = building_levels(job);
    assert_eq!(levels.len(), 1, "{levels:?}");
    s.execute("bspec.draft", &json!({"store": true, "levels": levels, "stack": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap()
}

/// A question for the jobask tests.
fn ask(job: &mut GuidedJob, stage: StageName, kind: QuestionKind, text: &str, default: Option<&str>) -> String {
    let id = job.next_qid(stage);
    let q = Question {
        id: id.clone(),
        stage,
        question: text.into(),
        why: "test".into(),
        choices: vec!["Correct".into(), "Not a room".into()],
        evidence: None,
        default: default.map(str::to_string),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: kind.clone(),
    };
    if let Some(st) = job.stage_mut(stage) {
        match kind {
            QuestionKind::Verify => st.verify.push(q),
            QuestionKind::Completeness => st.completeness.push(q),
            QuestionKind::Doubt => st.questions.push(q),
        }
    }
    id
}

fn level_question(job: &mut GuidedJob, level: &str, elevation: Option<f64>) -> Question {
    let id = ask(job, StageName::Levels, QuestionKind::Verify, &format!("Level {level}: elevation — name and elevation correct?"), Some("Correct"));
    let st = job.stage_mut(StageName::Levels).expect("levels");
    let q = st.verify.iter_mut().find(|q| q.id == id).expect("q");
    q.evidence = Some(QuestionEvidence {
        crop_png_path: None,
        sheet: None,
        at: None,
        values: Some(json!({"level": level, "elevation_ft": elevation})),
        handles: Vec::new(),
        tiled_crops: None,
        leftovers: Vec::new(),
    });
    q.clone()
}

// ─── Q6021: auto-guard tests ─────────────────────────────────────────────

/// Helper: a room-verify question with area and name in the evidence.
fn room_verify(job: &mut GuidedJob, name: &str, number: &str, area: f64) -> String {
    let id = job.next_qid(StageName::Rooms);
    let q = Question {
        id: id.clone(),
        stage: StageName::Rooms,
        question: format!("Room {number} '{name}': {area:.0} sq ft — name and area right?"),
        why: "Verify sample".into(),
        choices: vec!["Correct".into(), "Not a room".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({"room": name, "number": number, "area_sqft": area})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Correct".into()),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Verify,
    };
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.verify.push(q);
    }
    id
}

/// Helper: an unknown-symbol device question (default "skip").
fn device_unknown(job: &mut GuidedJob, tag: &str, count: u64) -> String {
    let id = job.next_qid(StageName::Devices);
    let q = Question {
        id: id.clone(),
        stage: StageName::Devices,
        question: format!("Unknown symbol tag '{tag}' printed by {count} symbols — which device is it?"),
        why: "unknown symbol".into(),
        choices: Vec::new(),
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: Some("E-1".into()),
            at: None,
            values: Some(json!({"description": tag, "count": count})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("skip".into()),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    if let Some(st) = job.stage_mut(StageName::Devices) {
        st.completeness.push(q);
    }
    id
}

/// The made-up linked set's sheets in one job drawing (each sheet's objects its own handles;
/// not E-2, the other half of E-1's floor, which would lie over it), E-1 with a dimension and
/// a keynote marker added: the job, and E-1's span.
fn inventory_job() -> (Session, GuidedJob, (u64, u64)) {
    use cadaddy_mepfix::linkset;
    let mut s = Session::new();
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
    let index: Vec<Value> = linkset::sheets()
        .iter()
        .map(|x| json!({"number": x.number, "title": x.title, "discipline": x.discipline, "type": x.sheet_type, "sheet_type": x.sheet_type, "level": x.level}))
        .collect();
    job.index = Some(json!({"sheets": index}));
    job.sheets = job.index.clone();
    job.sheets_loaded = true;
    let mut e1 = (0, 0);
    for (number, sheet) in linkset::drawings().into_iter().filter(|(n, _)| *n != "E-2") {
        let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
        for (name, b) in sheet.blocks.iter() {
            d.blocks.insert(name.clone(), b.clone());
        }
        let lo = d.handseed;
        for e in sheet.model.iter() {
            d.add(&Space::Model, e.common.clone(), e.kind.clone()).unwrap_or_else(|e| panic!("{e}"));
        }
        if number == "E-1" {
            // A dimension's value, and keynote 3 in its hexagon.
            d.add(&Space::Model, Common::default(), EntityKind::Text(text("12'-6\"", 2.0, 20.0, 0.1))).unwrap_or_else(|e| panic!("{e}"));
            let hex: Vec<cadaddy_geom::PolyVertex> = (0..6)
                .map(|k| {
                    let a = f64::from(k) * std::f64::consts::PI / 3.0;
                    cadaddy_geom::PolyVertex {
                        p: cadaddy_geom::Vec2::new(25.0 + 0.2 * a.cos(), 10.0 + 0.2 * a.sin()),
                        bulge: 0.0,
                        start_width: 0.0,
                        end_width: 0.0,
                    }
                })
                .collect();
            let pl = cadaddy_doc::LwPolyline { vertices: hex, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false };
            d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl)).unwrap_or_else(|e| panic!("{e}"));
            d.add(&Space::Model, Common::default(), EntityKind::Text(text("3", 24.95, 9.95, 0.1))).unwrap_or_else(|e| panic!("{e}"));
        }
        let hi = d.handseed;
        if number == "E-1" {
            e1 = (lo, hi);
        }
        job.sheet_spans.push(SheetSpan { sheet: number.into(), lo, hi });
        let listed = linkset::sheets().into_iter().find(|x| x.number == number).unwrap_or_default();
        job.sheet_regions.push(SheetRegion {
            number: number.into(),
            level: if listed.level.is_empty() { "1".into() } else { listed.level.clone() },
            discipline: "E".into(),
            kind: listed.sheet_type.clone(),
            rect: [0.0, 0.0, 36.0, 24.0],
            area: Some([0.5, 0.5, 31.5, 23.5]),
            title_block: Some([31.5, 0.0, 36.0, 24.0]),
            not_built: String::new(),
            levels: Vec::new(),
            view: None,
        });
    }
    (s, job, e1)
}

/// A built device element made from the mark `source` (as the job's build makes them).
fn built_device(s: &mut Session, source: &str) {
    let h = cadaddy_doc::Handle::parse_hex(source).unwrap_or_else(|| panic!("{source}"));
    let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
    let mesh = cadaddy_doc::Mesh {
        vertices: vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
        faces: vec![cadaddy_doc::MeshFace { v: vec![0, 1, 2], hidden: 0 }],
        ..Default::default()
    };
    let xdata = crate::cmd::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 1", h);
    d.add(&Space::Model, Common { layer: "3D-Devices".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(mesh))
        .unwrap_or_else(|e| panic!("{e}"));
}

/// A built luminaire or control as the build leaves it (a device mesh with its props).
fn lit_device(s: &mut crate::Session, kind: &str, mark: &str, room: &str, leg: &str, at_ft: [f64; 2], sub: &[(&str, &str)]) -> cadaddy_doc::Handle {
    use cadaddy_doc::props::{Prop, Props, Source, SourceKind};
    let mut m = super::super::wallgen::empty_mesh();
    let p = cadaddy_geom::Vec2::new(at_ft[0] * 12.0, at_ft[1] * 12.0);
    super::super::wallgen::add_box(&mut m, p, p + cadaddy_geom::Vec2::new(4.0, 0.0), 2.0, 100.0, 104.0);
    let tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 1", cadaddy_doc::Handle(0));
    let mut st = Props::default();
    let print = Source::print("E-9", None);
    st.set("kind", Prop::new(kind, print.clone()));
    st.set("type_mark", Prop::new(mark, print.clone()));
    st.set("room", Prop::new(room, Source::computed()));
    st.set("level", Prop::new("Level 1", Source::computed()));
    st.set("location", Prop::new(format!("{:.2}, {:.2}, 8.00", at_ft[0], at_ft[1]), Source::computed()));
    if !leg.is_empty() {
        st.set("switch_leg", Prop::new(leg, print.clone()));
    }
    for (k, v) in sub {
        st.set(k, Prop::new(*v, Source::from_doc(SourceKind::Submittal, "Package p.4")));
    }
    let xdata = cadaddy_doc::props::write(&tags, &st);
    s.doc_mut()
        .unwrap()
        .add(
            &cadaddy_doc::Space::Model,
            cadaddy_doc::Common { layer: "3D-Devices".into(), xdata: xdata.into(), ..cadaddy_doc::Common::default() },
            cadaddy_doc::EntityKind::Mesh(m),
        )
        .unwrap()
}
