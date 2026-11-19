//! Q6744: a plumbing plan's piping on layers named by the layer standard (discipline, status,
//! service: `P-N-CW`) takes its system from the service the name gives, never the raw layer
//! string; annotation layers carry no pipe; a dashed (or long-dash) line and a line broken round
//! its service letters are one run, so fittings and hangers follow the runs, not the dashes; a
//! label lettered in a break of a line names its service before its layer does.
//! Synthetic plans only, in inches (12 units a foot), with the layer names varied.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

/// Lettering `h` high whose middle line runs along y = `y` from x = `x`.
fn label(s: &mut Session, x: f64, y: f64, h: f64, t: &str) {
    s.execute("text", &json!({"at": [x, y - h / 2.0], "text": t, "height": h})).unwrap();
}

/// A dashed line along x at `y` from `x0` to `x1`: dashes `dash` long, `gap` apart, each its own
/// line (as a print's import leaves them).
fn dashed(s: &mut Session, y: f64, x0: f64, x1: f64, dash: f64, gap: f64) -> usize {
    let (mut x, mut n) = (x0, 0);
    while x < x1 {
        let e = (x + dash).min(x1);
        line(s, [x, y], [e, y]);
        x = e + gap;
        n += 1;
    }
    n
}

/// A line along x at `y` from `x0` to `x1`, broken every `every` inches round `letters`
/// lettered `h` high in the break (a service line drawn `—CW—CW—`).
fn lettered(s: &mut Session, y: f64, x0: f64, x1: f64, every: f64, h: f64, letters: &str) -> usize {
    let w = 0.7 * h * letters.chars().count() as f64;
    let gap = w + h;
    let (mut x, mut n) = (x0, 0);
    while x < x1 {
        let e = (x + every).min(x1);
        line(s, [x, y], [e, y]);
        n += 1;
        if e + gap < x1 {
            label(s, e + h / 2.0, y, h, letters);
        }
        x = e + gap;
    }
    n
}

fn spec(s: &mut Session) {
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "units_per_foot": 12,
            "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 14, "ceiling_ft": 9,
                         "region": [-200, -200, 2000, 2000], "base": [0, 0]}]
        }}),
    )
    .unwrap();
}

fn names(r: &Value) -> Vec<String> {
    let mut v: Vec<String> =
        r["systems"].as_array().unwrap().iter().filter(|x| x["kind"] == json!("pipe")).map(|x| x["name"].as_str().unwrap().to_string()).collect();
    v.sort();
    v
}

/// Runs of `system`: (count, feet).
fn runs_of(r: &Value, system: &str) -> (usize, f64) {
    let runs: Vec<&Value> = r["runs"].as_array().unwrap().iter().filter(|x| x["system"] == json!(system)).collect();
    let ft = runs
        .iter()
        .map(|x| {
            let p: Vec<[f64; 2]> = serde_json::from_value(x["points"].clone()).unwrap();
            p.windows(2).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).sum::<f64>()
        })
        .sum::<f64>()
        / 12.0;
    (runs.len(), ft)
}

#[test]
fn a_pipe_takes_its_service_from_the_layer_standard_not_the_layer_string() {
    let mut s = Session::new();
    // Status-coded and plain layers, mixed case, two layers of one service.
    for (k, l) in ["p-n-cw", "P-N-HW", "p-n-hwr", "P-HWR", "p-n-san", "P-N-VENT", "P-E-STRM"].iter().enumerate() {
        layer(&mut s, l);
        let y = 120.0 * k as f64;
        line(&mut s, [0.0, y], [240.0, y]);
        line(&mut s, [240.0, y], [240.0, y + 60.0]);
    }
    // Annotation layers: their lines are leaders, boxes and text strokes, never pipe.
    for (k, l) in ["p-text", "P-A-TEXT", "P-ANNO-NOTE", "p-n-dims"].iter().enumerate() {
        layer(&mut s, l);
        let y = 1200.0 + 60.0 * k as f64;
        line(&mut s, [0.0, y], [120.0, y]);
    }
    spec(&mut s);
    let r = s.execute("mep.read", &json!({})).unwrap();
    assert_eq!(names(&r), ["CW", "HW", "HWR", "SAN", "ST", "V"], "{}", r["systems"]);
    // Both hot water return layers' lines are that one system's.
    assert_eq!(runs_of(&r, "HWR").0, 2);
    // The system's own default height: a sanitary line below the floor, a vent above.
    let san = r["systems"].as_array().unwrap().iter().find(|x| x["name"] == json!("SAN")).unwrap();
    assert!(san["bottom_ft"].as_f64().unwrap() < 1.0, "{san}");
    // Nothing read off the annotation layers.
    let total: usize = r["runs"].as_array().unwrap().len();
    assert_eq!(total, 7, "{}", r["runs"]);
}

#[test]
fn a_dashed_vent_is_one_run_not_a_run_per_dash() {
    let mut s = Session::new();
    layer(&mut s, "p-n-vent");
    // 40 ft of vent in 9" dashes 4" apart; a second line in 30" long dashes 6" apart (longer
    // than a dash of the print reader's), and a 3-piece line with a turn.
    let dashes = dashed(&mut s, 0.0, 0.0, 480.0, 9.0, 4.0);
    let long = dashed(&mut s, 120.0, 0.0, 480.0, 30.0, 6.0);
    assert!(dashes > 30 && long > 10);
    spec(&mut s);
    let r = s.execute("mep.read", &json!({})).unwrap();
    let (n, ft) = runs_of(&r, "V");
    eprintln!("Q6744 dashed vents: {n} runs, {ft} ft");
    assert_eq!(n, 2, "one run per dashed line: {}", r["runs"]);
    assert!((ft - 80.0).abs() < 1.0, "as long as drawn, gaps and all: {ft} ft");
}

#[test]
fn a_line_broken_round_its_letters_is_one_run_of_the_service_its_letters_name() {
    let mut s = Session::new();
    // Cold water broken round its own letters every 6 ft.
    layer(&mut s, "P-N-CW");
    let cw = lettered(&mut s, 0.0, 0.0, 480.0, 72.0, 6.0, "CW");
    // Filtered water on the cold water layer, lettered FV in its breaks: the letters name it.
    let fv = lettered(&mut s, 120.0, 0.0, 480.0, 72.0, 6.0, "FV");
    // Hot water return on its own layer, a dash-dot line (long dashes and dots) lettered HWR.
    layer(&mut s, "P-N-HWR");
    let mut x = 0.0;
    let mut pieces = 0;
    while x < 470.0 {
        line(&mut s, [x, 240.0], [x + 36.0, 240.0]);
        line(&mut s, [x + 40.0, 240.0], [x + 41.0, 240.0]);
        x += 45.0;
        pieces += 2;
    }
    label(&mut s, x + 3.0, 240.0, 6.0, "HWR");
    line(&mut s, [x + 3.0 + 0.7 * 6.0 * 3.0 + 3.0, 240.0], [x + 120.0, 240.0]);
    assert!(cw > 5 && fv > 5 && pieces > 10);
    spec(&mut s);
    let r = s.execute("mep.read", &json!({})).unwrap();
    assert_eq!(names(&r), ["CW", "FV", "HWR"], "{}", r["systems"]);
    let (n, ft) = runs_of(&r, "CW");
    assert_eq!(n, 1, "{}", r["runs"]);
    assert!((ft - 40.0).abs() < 1.5, "{ft}");
    assert_eq!(runs_of(&r, "FV").0, 1, "{}", r["runs"]);
    assert_eq!(runs_of(&r, "HWR").0, 1, "{}", r["runs"]);
}

#[test]
fn fittings_and_hangers_follow_the_runs_not_the_dashes() {
    let mut s = Session::new();
    layer(&mut s, "p-n-vent");
    // An L of vent drawn dashed: 30 ft along x, 20 ft up y.
    dashed(&mut s, 0.0, 0.0, 360.0, 9.0, 4.0);
    let mut y = 0.0;
    while y < 240.0 {
        let e = (y + 9.0f64).min(240.0);
        line(&mut s, [360.0, y], [360.0, e]);
        y = e + 4.0;
    }
    spec(&mut s);
    s.execute("mep.read", &json!({"apply": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let q = s.execute("mep.qty", &json!({})).unwrap();
    let ft = q["totals"]["pipe_length_ft"].as_f64().unwrap();
    let fittings = q["totals"]["fittings"].as_u64().unwrap();
    let hangers = q["totals"]["hangers"].as_u64().unwrap();
    eprintln!("Q6744 dashed L: {ft} ft, {fittings} fittings, {hangers} hangers");
    assert!((ft - 50.0).abs() < 2.0, "{ft} ft: {q}");
    // One elbow at the corner; hangers by length at the support spacing (a 2" vent: every
    // 10 ft or closer), not one or more per dash.
    assert!(fittings <= 2, "{fittings} fittings: {}", q["fittings"]);
    assert!(hangers <= 12, "{hangers} hangers: {}", q["hangers"]);
}

#[test]
fn a_printed_line_broken_round_its_tag_is_one_run() {
    // A print's import: generic pen layers, the sanitary line broken round its size tag.
    let mut s = Session::new();
    layer(&mut s, "PDF-BLACK-0.35");
    line(&mut s, [0.0, 0.0], [200.0, 0.0]);
    line(&mut s, [236.0, 0.0], [480.0, 0.0]);
    layer(&mut s, "PDF-TEXT-BLACK");
    label(&mut s, 203.0, 0.0, 6.0, "4\" SAN");
    spec(&mut s);
    let r = s.execute("mep.read", &json!({})).unwrap();
    let (n, ft) = runs_of(&r, "SAN");
    assert_eq!(n, 1, "{}", r["runs"]);
    assert!((ft - 40.0).abs() < 1.0, "{ft}");
}
