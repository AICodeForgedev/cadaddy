//! Q6731: a roof plan's drainage and access items are built. A 100' x 60' flat roof with a
//! parapet draws two 12" scupper openings (dashed jambs across the parapet), each with an
//! overflow 30" beside it, a roof hatch box with its curb, a cricket labelled in words and one
//! hatched as the sheet's legend hatches tapered insulation (each slope its own way, one side of
//! it loose lines); the notes are words or keynotes from the sheet's keynote list, on leaders or
//! printed by the opening. Before the fix none of the scuppers, conductor heads, downspouts, the
//! hatch or its ladder were built, nor the hatched cricket.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook::made_tag;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::EntityKind;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn pline(s: &mut Session, pts: &[[f64; 2]], closed: bool) {
    s.execute("pline", &json!({"vertices": pts, "closed": closed})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    pline(s, &[a, [b[0], a[1]], b, [a[0], b[1]]], true);
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": 6})).unwrap();
}

/// A leader from beside a note to `tip`: a level shoulder, a slanted run, an arrowhead.
fn leader(s: &mut Session, from: [f64; 2], shoulder: f64, tip: [f64; 2]) {
    pline(s, &[from, [from[0] + shoulder, from[1]], tip], false);
    pline(s, &[tip, [tip[0] - 3.0, tip[1] + 8.0], [tip[0] + 3.0, tip[1] + 8.0]], true);
}

/// Parallel lines `spacing` apart at `deg` across a convex outline, clipped to it.
fn hatch_lines(s: &mut Session, poly: &[[f64; 2]], deg: f64, spacing: f64) {
    let (c, sn) = (deg.to_radians().cos(), deg.to_radians().sin());
    let n = [-sn, c];
    let off = |p: &[f64; 2]| p[0] * n[0] + p[1] * n[1];
    let lo = poly.iter().map(off).fold(f64::INFINITY, f64::min);
    let hi = poly.iter().map(off).fold(f64::NEG_INFINITY, f64::max);
    let mut o = lo + spacing / 2.0;
    while o < hi {
        let mut hits: Vec<[f64; 2]> = Vec::new();
        for (i, a) in poly.iter().enumerate() {
            let b = &poly[(i + 1) % poly.len()];
            let (oa, ob) = (off(a) - o, off(b) - o);
            if (oa < 0.0) != (ob < 0.0) {
                let t = oa / (oa - ob);
                hits.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        if hits.len() == 2 {
            line(s, hits[0], hits[1]);
        }
        o += spacing;
    }
}

/// The roof plan, its sheet's keynote list and legend, and a one-storey building under it.
fn drawing() -> Session {
    let mut s = Session::new();
    // The storey under the roof: a 100' x 60' box of 8" walls.
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [1200.0, 720.0]);
    rect(&mut s, [8.0, 8.0], [1192.0, 712.0]);
    // The roof plan (drawn with the wall pen, as a print's lines come): the roof's edge and the
    // parapet's inside face 8" in.
    let x = 3000.0;
    rect(&mut s, [x, 0.0], [x + 1200.0, 720.0]);
    rect(&mut s, [x + 8.0, 8.0], [x + 1192.0, 712.0]);
    // Openings through the north parapet: dashed jambs, 12" apart; each overflow 30" from its
    // primary.
    for jamb in [300.0, 312.0, 330.0, 342.0, 900.0, 912.0, 930.0, 942.0] {
        line(&mut s, [x + jamb, 712.0], [x + jamb, 715.0]);
        line(&mut s, [x + jamb, 717.0], [x + jamb, 720.0]);
    }
    // Slopes to the scuppers.
    for (at, tip) in [([x + 500.0, 400.0], [x + 500.0, 500.0]), ([x + 800.0, 300.0], [x + 800.0, 400.0])] {
        line(&mut s, at, tip);
        line(&mut s, tip, [tip[0] - 4.0, tip[1] - 10.0]);
        line(&mut s, tip, [tip[0] + 4.0, tip[1] - 10.0]);
        text(&mut s, [at[0] + 10.0, at[1] + 40.0], "1/4\" / FT");
    }
    // Notes and keynotes, on leaders to the openings or printed by one.
    layer(&mut s, "A-ANNO");
    text(&mut s, [x + 250.0, 770.0], "1100.02");
    leader(&mut s, [x + 286.0, 773.0], 12.0, [x + 306.0, 716.0]);
    text(&mut s, [x + 380.0, 790.0], "OVERFLOW SCUPPER");
    leader(&mut s, [x + 377.0, 793.0], -10.0, [x + 336.0, 716.0]);
    text(&mut s, [x + 888.0, 728.0], "SCUPPER");
    text(&mut s, [x + 990.0, 790.0], "1100.03");
    leader(&mut s, [x + 987.0, 793.0], -10.0, [x + 936.0, 716.0]);
    // The roof hatch: its box and its curb's outer line, a keynote on a leader into it.
    layer(&mut s, "A-ROOF");
    rect(&mut s, [x + 600.0, 300.0], [x + 648.0, 348.0]);
    rect(&mut s, [x + 597.0, 297.0], [x + 651.0, 351.0]);
    text(&mut s, [x + 680.0, 380.0], "1100.05");
    leader(&mut s, [x + 677.0, 383.0], -12.0, [x + 640.0, 340.0]);
    // A cricket the plan names in words.
    let a = [[x + 20.0, 712.0], [x + 290.0, 712.0], [x + 155.0, 600.0]];
    pline(&mut s, &a, true);
    hatch_lines(&mut s, &a, 30.0, 10.0);
    text(&mut s, [x + 110.0, 680.0], "TAPERED INSULATION CRICKET");
    // A cricket only hatched: two slopes hatched each its own way about their ridge, one an
    // outline, the other loose lines.
    let b = [[x + 350.0, 712.0], [x + 606.0, 560.0], [x + 606.0, 712.0]];
    line(&mut s, b[0], b[1]);
    line(&mut s, b[1], b[2]);
    hatch_lines(&mut s, &b, 30.0, 10.0);
    let c = [[x + 606.0, 560.0], [x + 870.0, 712.0], [x + 606.0, 712.0]];
    pline(&mut s, &c, true);
    hatch_lines(&mut s, &c, 150.0, 10.0);
    // Beside the plan on its sheet: the keynote list and the legend's tapered insulation row.
    layer(&mut s, "A-ANNO");
    s.execute("text", &json!({"at": [4500.0, 900.0], "text": "KEYNOTES", "height": 9})).unwrap();
    for (y, code, words) in [
        (880.0, "1100.01", "SHEET METAL COPING"),
        (870.0, "1100.02", "SCUPPER, CONDUCTOR HEAD AND"),
        (863.0, "", "DOWNSPOUT WITH FACING"),
        (853.0, "1100.03", "OVERFLOW SCUPPER"),
        (843.0, "1100.05", "ROOF HATCH WITH CURB"),
    ] {
        if !code.is_empty() {
            text(&mut s, [4500.0, y], code);
        }
        text(&mut s, [4560.0, y], words);
    }
    let sample = [[4500.0, 600.0], [4540.0, 600.0], [4540.0, 630.0], [4500.0, 630.0]];
    pline(&mut s, &sample, true);
    hatch_lines(&mut s, &sample, 150.0, 10.0);
    text(&mut s, [4550.0, 612.0], "TAPERED INSULATION");
    text(&mut s, [4550.0, 604.0], "1/4\" PER FOOT");
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "version": 1,
            "units_per_foot": 12,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-100, -100, 1300, 820], "base": [0, 0]},
                {"name": "Roof", "elevation_ft": 12, "height_ft": 4, "ceiling_ft": 3, "region": [2850, -150, 4350, 900]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall"}],
            "sheets": [
                {"number": "QA-101", "level": "Level 1", "rect": [-200, -300, 1500, 1100], "source": "model"},
                {"number": "QA-301", "level": "Roof", "rect": [2800, -300, 4800, 1100], "source": "model"}
            ]
        }}),
    )
    .unwrap();
    s
}

fn parts(s: &Session, part: &str) -> Vec<(Option<String>, (f64, f64, f64, f64, f64, f64))> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let ext = m
                .vertices
                .iter()
                .fold((f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |a, v| {
                    (a.0.min(v.x), a.1.min(v.y), a.2.min(v.z), a.3.max(v.x), a.4.max(v.y), a.5.max(v.z))
                });
            Some((made_tag(e, "type").map(str::to_string), ext))
        })
        .collect()
}

#[test]
fn the_roof_plans_scuppers_hatch_and_crickets_are_built() {
    let mut s = drawing();
    // The roof plan read on its own: what it places.
    let r = s.execute("roof.read", &json!({"region": [2850, -150, 4350, 900]})).unwrap();
    let scuppers = r["scuppers"].as_array().cloned().unwrap_or_default();
    assert_eq!(scuppers.len(), 4, "{r}");
    assert_eq!(scuppers.iter().filter(|x| x["overflow"] == json!(true)).count(), 2, "{r}");
    // Each opening's width from its jambs, its middle between them, on the roof's edge.
    let mut mids: Vec<f64> = scuppers.iter().map(|x| x["at"][0].as_f64().unwrap_or_default() - 3000.0).collect();
    mids.sort_by(f64::total_cmp);
    assert_eq!(mids, vec![306.0, 336.0, 906.0, 936.0], "{r}");
    assert!(scuppers.iter().all(|x| x["width_in"] == json!(12.0) && x["width_status"] == json!("read") && x["at"][1] == json!(720.0)), "{r}");
    assert!(scuppers.iter().all(|x| x["out"] == json!([0.0, 1.0])), "outward through the north parapet: {r}");
    // The keynote's text names the conductor head and downspout with its scupper.
    assert!(scuppers.iter().any(|x| x["conductor"] == json!(true) && x["note"].as_str().is_some_and(|n| n.contains("1100.02"))), "{r}");
    let hatches = r["hatches"].as_array().cloned().unwrap_or_default();
    assert_eq!(hatches.len(), 1, "{r}");
    assert_eq!(hatches[0]["size_status"], json!("read"));
    let crickets = r["crickets"].as_array().cloned().unwrap_or_default();
    assert_eq!(crickets.len(), 2, "the labelled cricket and the hatched one (its two slopes one cricket): {r}");
    // The hatched cricket's area is the hatched area's (the two halves: 256 x 152 / 2 + 264 x 152 / 2).
    let area = |q: &Value| {
        let p: Vec<[f64; 2]> = q["outline"].as_array().unwrap().iter().map(|v| [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()]).collect();
        (0..p.len()).map(|i| p[i][0] * p[(i + 1) % p.len()][1] - p[(i + 1) % p.len()][0] * p[i][1]).sum::<f64>().abs() / 2.0
    };
    let want = (256.0 * 152.0 + 264.0 * 152.0) / 2.0;
    assert!(crickets.iter().any(|c| (area(c) - want).abs() <= 0.05 * want), "{r}");

    // Built.
    let b = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(
        [&b["scuppers"], &b["overflowScuppers"], &b["conductorHeads"], &b["downspouts"], &b["roofHatches"], &b["roofLadders"], &b["crickets"]]
            .map(|v| v.as_u64().unwrap_or(99)),
        [2, 2, 2, 2, 1, 1, 2],
        "{}",
        b["notes"]
    );
    let sc = parts(&s, "scupper");
    assert_eq!(sc.len(), 4);
    assert!(sc.iter().all(|(t, _)| t.as_deref().is_some_and(|t| t.ends_with("12 x 6 in"))), "{sc:?}");
    // An overflow's inlet 2" over its primary's (the roof is flat): code, the rule's data.
    let bottoms: Vec<f64> = sc.iter().map(|(_, e)| e.2).collect();
    let low = bottoms.iter().copied().fold(f64::INFINITY, f64::min);
    assert_eq!(bottoms.iter().filter(|z| (**z - low).abs() < 1e-6).count(), 2, "{bottoms:?}");
    assert_eq!(bottoms.iter().filter(|z| (**z - (low + 2.0)).abs() < 1e-6).count(), 2, "{bottoms:?}");
    // The downspouts from grade up to their conductor heads, outside the parapet.
    let heads = parts(&s, "conductor_head");
    for (_, e) in parts(&s, "downspout") {
        assert!(e.2.abs() < 1e-6, "from grade: {e:?}");
        assert!(heads.iter().any(|(_, h)| (h.2 - e.5).abs() < 1e-6), "up to a conductor head: {e:?}");
    }
    // The hatch over its curb's outer line, 12" high; the ladder from the floor below up to it.
    let hatch = &parts(&s, "roof_hatch")[0].1;
    assert!(((hatch.3 - hatch.0) - 54.0).abs() < 1e-6 && ((hatch.5 - hatch.2) - 12.0).abs() < 1e-6, "{hatch:?}");
    let ladder = &parts(&s, "ladder")[0].1;
    assert!(ladder.2.abs() < 1e-6 && (ladder.5 - hatch.2).abs() < 1e-6, "{ladder:?} {hatch:?}");
    // Where the documents are silent the element says so: the ladder is inferred, with its rule.
    let d = s.doc().unwrap();
    let ladder_e = d.model.iter().find(|e| made_as(e).as_deref() == Some("ladder")).unwrap();
    assert_eq!(made_tag(ladder_e, "status"), Some("inferred"));
    assert!(made_tag(ladder_e, "basis").is_some_and(|b| b.starts_with("A-ROOF-ACCESS")));
    // The roofing takeoff has the drainage and access lines.
    let bom = s.execute("bim.bom", &json!({})).unwrap();
    let net = |item: &str| {
        bom["lines"].as_array().unwrap().iter().filter(|l| l["item"] == json!(item)).map(|l| l["net"].as_f64().unwrap_or_default()).sum::<f64>()
    };
    for (item, n) in [("Scupper", 2.0), ("Overflow scupper", 2.0), ("Conductor head", 2.0), ("Roof hatch", 1.0), ("Roof access ladder", 1.0)] {
        assert_eq!(net(item), n, "{item}: {bom}");
    }
    assert!(net("Downspout") > 2.0 * 10.0, "two downspouts from the roof to grade: {bom}");
    assert!(net("Tapered insulation (crickets)") > 0.95 * want / 144.0, "{bom}");
}
