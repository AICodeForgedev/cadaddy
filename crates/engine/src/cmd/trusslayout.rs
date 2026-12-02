//! Truss layout shop drawings (Q6690): the roof's trusses are the ones the truss layout draws.
//!
//! A truss manufacturer's submittal draws the roof's framing plan (each truss a line, or a thin
//! rectangle, from bearing to bearing, coloured and labelled by its design: `CT1`, `GB1`, `FL03`),
//! with the building's grid bubbles round it, and gives each design on its own page (or in a truss
//! list): its label, quantity, plies and type. This reads them:
//! - the designs: a label with its quantity, plies, type (and overall height when given), as a
//!   header and the values under it (`Truss | Truss Type | Qty | Ply`, one row a design, or a list
//!   of rows) or as `Truss: CT1 Qty: 25 Ply: 1`;
//! - each plan page's member lines: a line takes the label printed on it (the designs' labels, else
//!   a label-like mark); a line of the same colour, direction and length as a labelled one (a
//!   layout labels one of a run) takes that one's label; lines no label reaches are not trusses
//!   (walls, dimensions, the grid);
//! - the page's grid bubbles (a circle round a grid label at the end of a grid line).
//!
//! The build ([`lay`]) lays each page onto the roof by its grid bubbles against the plan's grid
//! lines (scale, a quarter turn and offset fitted), else by the trusses' extent against the roof's
//! outline, and checks it: per label, the trusses placed against the design's quantity, and each
//! truss end on a bearing (an outside edge, a bearing wall, a girder). The words are rule data
//! (`wordrules.json` `truss_layout.*`); nothing here names a job.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::{self, TextItem};
use cadaddy_walk3d::{DrawnTruss, LayoutBubble, TrussDesign, TrussLayout, TrussLayoutPage};
use serde_json::{Value, json};

/// Files and pages read, at most (a design package is a page a design).
const MAX_FILES: usize = 64;
const MAX_PAGES: u32 = 240;
/// The first pages that must name a truss document.
const FIRST_PAGES: u32 = 3;
/// Segments, texts, designs and trusses per page looked at, at most (hostile drawings).
const MAX_SEGMENTS: usize = 60_000;
const MAX_TEXTS: usize = 50_000;
const MAX_DESIGNS: usize = 2_000;
const MAX_TRUSSES: usize = 20_000;
/// A member line is this many label heights long at least.
const MIN_MEMBER_H: f64 = 4.0;
/// A label is on its line within this many label heights of it.
const LABEL_REACH_H: f64 = 2.0;
/// Two lines are alike (one run's) when their lengths differ by no more than this share.
const LIKE_LENGTH: f64 = 0.04;
/// A truss end bears on what is within this far of it, feet (an outside edge: its overhang).
const BEAR_FT: f64 = 1.0;
const EDGE_FT: f64 = 2.0;

/// Upper-case, inch and foot marks made plain.
fn up(t: &str) -> String {
    t.trim().to_ascii_uppercase().replace(['”', '″'], "\"").replace(['’', '′'], "'")
}

/// A label-like mark: a letter first, then letters and digits with at least one digit, 2-6 long
/// (`CT1`, `GB1`, `FL05`, `T1A`).
fn label_like(t: &str) -> bool {
    let n = t.chars().count();
    (2..=6).contains(&n)
        && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && t.chars().all(|c| c.is_ascii_alphanumeric())
        && t.chars().any(|c| c.is_ascii_digit())
}

/// The kind a design's type words make it (`truss_layout.kinds`), empty when none matches.
fn kind_of(type_text: &str) -> String {
    let u = up(type_text);
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    cadaddy_mepfix::wordrules::first_rule("truss_layout.kinds", |w| words.contains(&w) || (w.contains(' ') && u.contains(w)))
        .map(|r| r.value.to_string())
        .unwrap_or_default()
}

/// A design's field (`label`, `type`, `qty`, `ply`, `height`, `bearing`, `reaction`) a header word names, longest words
/// first (`TRUSS TYPE` before `TRUSS`).
fn fields() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for r in cadaddy_mepfix::wordrules::rules("truss_layout.design_fields") {
        for w in r.any.iter() {
            out.push((r.value.to_string(), (*w).to_string()));
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.1.len()));
    out
}

/// A text's centre (its insertion point is at its baseline's start).
fn centre(t: &TextItem) -> Vec2 {
    let w = 0.6 * t.height * t.value.trim().chars().count() as f64;
    let (s, c) = t.rotation.sin_cos();
    t.at + Vec2::new(c * w / 2.0 - s * t.height / 2.0, s * w / 2.0 + c * t.height / 2.0)
}

/// The value a field takes from a text after its key (`25`, `CT1`, `COMMON`): a number for the
/// counts, a mark for the label, the words for the type, feet-inches for the height.
fn value_of(field: &str, rest: &str) -> Option<String> {
    let rest = rest.trim_start_matches([':', '=', '-', '#', ' ', '.']).trim();
    if rest.is_empty() {
        return None;
    }
    let first = rest.split_whitespace().next().unwrap_or_default().trim_end_matches([',', ';', '.']);
    match field {
        "qty" | "ply" => first.parse::<u32>().ok().filter(|v| (1..=10_000).contains(v)).map(|v| v.to_string()),
        "label" => {
            let m: String = first.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            // A truss's label has a digit (`CT1`, `GB1`): a title's word (`TRUSS LAYOUT`) is none.
            (!m.is_empty() && m.len() <= 12 && m.chars().any(|c| c.is_ascii_digit())).then_some(m)
        }
        "height" => super::perceive::feet_inches(rest).map(|v| v.to_string()),
        "bearing" => bearing_inches(rest).map(|v| v.to_string()),
        // A heel as truss designs print it (`0-5-0`, `5"`, `5 1/2"`), else in feet-inches.
        "heel" => bearing_inches(rest).or_else(|| super::perceive::feet_inches(rest).filter(|v| *v > 0.0 && *v <= 120.0)).map(|v| v.to_string()),
        "pitch" => pitch_in12(rest).map(|v| v.to_string()),
        "top_chord" | "bottom_chord" | "webs" => lumber_of(rest),
        "reaction" => {
            let n: String = first.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
            n.parse::<f64>().ok().filter(|v| v.is_finite() && (1.0..=1_000_000.0).contains(v)).map(|v| v.to_string())
        }
        _ => Some(rest.chars().take(60).collect()),
    }
}

/// A top chord's pitch as rise per 12 (`4/12`, `4:12`, `4 / 12`, `6 12`, `0.25/12`): none past
/// 24 in 12 (no roof truss is that steep), none 0.
fn pitch_in12(rest: &str) -> Option<f64> {
    let t = rest.trim().replace([':', '/'], " ");
    let mut it = t.split_whitespace().map(|w| w.trim_end_matches([',', ';']).parse::<f64>().ok());
    let (rise, run) = (it.next()??, it.next()??);
    let v = rise / run * 12.0;
    (rise.is_finite() && run.is_finite() && run > 0.0 && v.is_finite() && v > 0.0 && v <= 24.0).then_some(v)
}

/// The lumber a chord or web line gives (`2x4 SP #2;`): its nominal size as the lumber table
/// knows it (`2X4`).
fn lumber_of(rest: &str) -> Option<String> {
    let first = rest.split_whitespace().next().unwrap_or_default().trim_end_matches([',', ';', '.']).to_ascii_uppercase();
    super::elementadd::lumber_size(&first.to_ascii_lowercase()).map(|_| first)
}

/// A bearing width as truss designs print it, inches: `0-5-8` (feet, inches and sixteenths),
/// `5.50"`, `5 1/2"`, `3-1/2"`; none past 4' (no bearing is that wide).
fn bearing_inches(rest: &str) -> Option<f64> {
    let first = rest.split_whitespace().next().unwrap_or_default().trim_end_matches([',', ';']);
    let parts: Vec<&str> = first.split('-').collect();
    let num = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    let v = match parts.as_slice() {
        [f, i, x] if [f, i, x].iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) => num(f)? * 12.0 + num(i)? + num(x)? / 16.0,
        _ => {
            // `5 1/2"`, `3-1/2"`, `5.5"` (the inch mark, else a bare number).
            let t = rest.trim().replace('-', " ");
            let t = t.split('"').next().unwrap_or_default().trim();
            let mut v = 0.0;
            let mut any = false;
            for w in t.split_whitespace().take(2) {
                if let Some((a, b)) = w.split_once('/') {
                    let (a, b) = (num(a)?, num(b)?);
                    if b <= 0.0 {
                        return None;
                    }
                    v += a / b;
                } else {
                    let Some(x) = num(w) else { break };
                    if any {
                        break;
                    }
                    v += x;
                }
                any = true;
            }
            if !any {
                return None;
            }
            v
        }
    };
    (v > 0.0 && v <= 48.0).then_some(v)
}

/// One page's designs: header cells with the values under (or beside) them, one design a row;
/// and texts that give a field and its value together (`Truss: CT1`, `QTY: 25`), one design a page.
fn designs_of(page: u32, texts: &[TextItem]) -> Vec<TrussDesign> {
    let fields = fields();
    // The field a text starts with, and what follows it.
    let keyed = |t: &TextItem| -> Option<(String, String)> {
        let u = up(&t.value);
        fields.iter().find_map(|(f, w)| {
            let rest = u.strip_prefix(w.as_str())?;
            (rest.is_empty() || rest.starts_with([':', ' ', '=', '#', '.'])).then(|| (f.clone(), rest.to_string()))
        })
    };
    let mut headers: Vec<(String, &TextItem)> = Vec::new();
    let mut inline = TrussDesign { page, ..Default::default() };
    for t in texts.iter().take(MAX_TEXTS) {
        let Some((f, rest)) = keyed(t) else { continue };
        // A text may give several fields (`QTY: 25 PLY: 1`): each key's value up to the next key.
        let mut found: Vec<(String, String)> = Vec::new();
        let mut cur = (f, rest);
        for _ in 0..8 {
            let r = cur.1.clone();
            let next = fields
                .iter()
                .filter_map(|(f2, w2)| {
                    let i = r.find(&format!(" {w2}"))?;
                    let after = r.get(i + 1 + w2.len()..)?;
                    (after.is_empty() || after.starts_with([':', ' ', '=', '#'])).then_some((i, f2.clone(), w2.len()))
                })
                .min_by_key(|x| x.0);
            match next {
                Some((i, f2, wl)) => {
                    found.push((cur.0.clone(), r.get(..i).unwrap_or_default().to_string()));
                    cur = (f2, r.get(i + 1 + wl..).unwrap_or_default().to_string());
                }
                None => {
                    found.push(cur.clone());
                    break;
                }
            }
        }
        let mut any = false;
        for (f, rest) in found {
            if let Some(v) = value_of(&f, &rest) {
                any = true;
                set(&mut inline, &f, &v);
            }
        }
        if !any {
            headers.push((cur_field(&up(&t.value), &fields), t));
        }
    }
    let mut out: Vec<TrussDesign> = Vec::new();
    // Header cells: the label's column, rows under it each a design, the other fields from the
    // cells of its row under their headers.
    if let Some((_, lh)) = headers.iter().find(|(f, _)| f == "label") {
        let h = lh.height.max(1e-9);
        let col = |hd: &TextItem, t: &TextItem| (centre(t).x - centre(hd).x).abs() <= 2.5 * h.max(0.3 * hd.height * hd.value.len() as f64);
        let mut rows: Vec<&TextItem> = texts.iter().filter(|t| t.at.y < lh.at.y - 0.3 * h && col(lh, t) && keyed(t).is_none()).collect();
        rows.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
        let mut last_y = lh.at.y;
        for r in rows.into_iter().take(MAX_DESIGNS) {
            // The table ends at a gap of more than three rows.
            if last_y - r.at.y > 3.5 * h {
                break;
            }
            last_y = r.at.y;
            let Some(label) = value_of("label", &up(&r.value)) else { continue };
            let mut d = TrussDesign { label, page, ..Default::default() };
            for (f, hd) in headers.iter().filter(|(f, _)| f != "label") {
                let cell = texts
                    .iter()
                    .filter(|t| (t.at.y - r.at.y).abs() <= 0.5 * h && col(hd, t))
                    .min_by(|a, b| (centre(a).x - centre(hd).x).abs().total_cmp(&(centre(b).x - centre(hd).x).abs()));
                if let Some(v) = cell.and_then(|c| value_of(f, &up(&c.value))) {
                    set(&mut d, f, &v);
                }
            }
            out.push(d);
        }
    }
    if !inline.label.is_empty() && (inline.qty.is_some() || inline.ply.is_some()) && !out.iter().any(|d| d.label == inline.label) {
        out.push(inline);
    }
    // A design is a label with a count: a header the page only prints (a title) is none.
    out.retain(|d| d.qty.is_some() || d.ply.is_some());
    out
}

/// The field a header cell's text names.
fn cur_field(u: &str, fields: &[(String, String)]) -> String {
    fields.iter().find(|(_, w)| u.starts_with(w.as_str())).map(|(f, _)| f.clone()).unwrap_or_default()
}

fn set(d: &mut TrussDesign, field: &str, v: &str) {
    match field {
        "label" if d.label.is_empty() => d.label = v.to_string(),
        "qty" if d.qty.is_none() => d.qty = v.parse().ok(),
        "ply" if d.ply.is_none() => d.ply = v.parse().ok(),
        "type" if d.type_text.is_empty() => {
            d.type_text = v.to_string();
            d.kind = kind_of(v);
        }
        "height" if d.height_in.is_none() => d.height_in = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0 && *x < 240.0),
        "bearing" if d.bearing_in.is_none() => d.bearing_in = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0),
        "reaction" if d.reaction_lb.is_none() => d.reaction_lb = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0),
        "heel" if d.heel_in.is_none() => d.heel_in = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0),
        "pitch" if d.pitch_in12.is_none() => d.pitch_in12 = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0),
        "top_chord" if d.top_chord.is_empty() => d.top_chord = v.to_string(),
        "bottom_chord" if d.bottom_chord.is_empty() => d.bottom_chord = v.to_string(),
        "webs" if d.webs.is_empty() => d.webs = v.to_string(),
        _ => {}
    }
}

/// A straight piece of linework on a page: its ends and its colour.
#[derive(Clone, Debug)]
struct Seg {
    a: Vec2,
    b: Vec2,
    colour: String,
}

impl Seg {
    fn len(&self) -> f64 {
        self.a.dist(self.b)
    }
    fn dist(&self, p: Vec2) -> f64 {
        let d = self.b - self.a;
        let l2 = d.dot(d);
        let t = if l2 > 1e-18 { ((p - self.a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
        p.dist(self.a + d * t)
    }
    fn dir(&self) -> Vec2 {
        let l = self.len();
        if l > 1e-12 { (self.b - self.a) * (1.0 / l) } else { Vec2::new(1.0, 0.0) }
    }
}

/// An object's colour as drawn (its own, else its layer's).
fn colour(d: &Drawing, e: &cadaddy_doc::Entity) -> String {
    match e.common.color {
        cadaddy_doc::color::Color::ByLayer | cadaddy_doc::color::Color::ByBlock => {
            d.layer(&e.common.layer).map_or_else(|| format!("layer {}", e.common.layer), |l| format!("{:?}", l.color))
        }
        c => format!("{c:?}"),
    }
}

/// The page's straight linework: lines, open polylines' segments, and thin closed rectangles as
/// their centre lines.
fn segments(d: &Drawing) -> Vec<Seg> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= MAX_SEGMENTS {
            break;
        }
        let c = || colour(d, e);
        match &e.kind {
            EntityKind::Line(l) => out.push(Seg { a: l.a.xy(), b: l.b.xy(), colour: c() }),
            EntityKind::LwPolyline(pl) => {
                let pts: Vec<Vec2> = pl.vertices.iter().take(4096).map(|v| v.p).collect();
                let mut ring = pts.clone();
                if ring.len() == 5 && ring.first().zip(ring.last()).is_some_and(|(a, b)| a.dist(*b) < 1e-9) {
                    ring.pop();
                }
                if (pl.closed || ring.len() < pts.len()) && ring.len() == 4 {
                    if let [p0, p1, p2, p3] = ring.as_slice() {
                        let (e1, e2) = (p0.dist(*p1), p1.dist(*p2));
                        // A thin rectangle (a truss drawn as its width): its long centre line.
                        if e1 > 1e-9 && e2 > 1e-9 && e1.min(e2) <= 0.2 * e1.max(e2) {
                            let (a, b) = if e1 >= e2 { ((*p0 + *p3) * 0.5, (*p1 + *p2) * 0.5) } else { ((*p0 + *p1) * 0.5, (*p3 + *p2) * 0.5) };
                            out.push(Seg { a, b, colour: c() });
                        }
                    }
                    continue;
                }
                if pl.closed {
                    continue;
                }
                let col = c();
                for w in pts.windows(2) {
                    if let [a, b] = w {
                        out.push(Seg { a: *a, b: *b, colour: col.clone() });
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|s| s.a.is_finite() && s.b.is_finite() && s.len() > 1e-9);
    out
}

/// The page's grid bubbles: a circle (or a round path) round a grid-like label (`A`, `12`, `C.1`),
/// and whether the grid line it heads runs up the page. Bubbles 0.6-5 label heights across.
fn bubbles(d: &Drawing, texts: &[TextItem], segs: &[Seg]) -> Vec<LayoutBubble> {
    let grid_label = |t: &str| {
        let t = t.trim();
        !t.is_empty()
            && t.len() <= 4
            && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
            && t.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
    };
    let mut rings: Vec<(Vec2, f64)> = Vec::new();
    for e in d.model.iter().take(MAX_SEGMENTS) {
        match &e.kind {
            EntityKind::Circle(c) => rings.push((c.center.xy(), c.radius)),
            EntityKind::LwPolyline(pl) if pl.vertices.len() >= 12 => {
                let pts: Vec<Vec2> = pl.vertices.iter().take(4096).map(|v| v.p).collect();
                if let Some(r) = super::grids::round_path(&pts) {
                    rings.push(r);
                }
            }
            _ => {}
        }
    }
    let short: Vec<&TextItem> = texts.iter().filter(|t| grid_label(&t.value)).take(MAX_TEXTS).collect();
    let mut out: Vec<(LayoutBubble, f64)> = Vec::new();
    for (o, r) in rings.into_iter().take(MAX_SEGMENTS) {
        let Some(t) = short.iter().copied().filter(|t| centre(t).dist(o) <= 0.8 * r).min_by(|a, b| centre(a).dist(o).total_cmp(&centre(b).dist(o)))
        else {
            continue;
        };
        if !(r >= 0.6 * t.height && r <= 5.0 * t.height) {
            continue;
        }
        let label = t.value.trim().to_ascii_uppercase();
        if out.iter().any(|(b, _)| b.label == label && Vec2::new(b.at[0], b.at[1]).dist(o) <= r) {
            continue;
        }
        // Its line: one with an end at its rim, ten radii long at least.
        let line = segs
            .iter()
            .filter(|s| s.len() >= 10.0 * r && (s.a.dist(o) <= 1.6 * r || s.b.dist(o) <= 1.6 * r))
            .max_by(|a, b| a.len().total_cmp(&b.len()));
        let vertical = match line {
            Some(s) => s.dir().y.abs() >= s.dir().x.abs(),
            None => false,
        };
        out.push((LayoutBubble { label, at: [o.x, o.y], vertical }, if line.is_some() { 1.0 } else { 0.0 }));
    }
    // A bubble with no line of its own: its family's row tells (a row across the page heads lines
    // running up it).
    let fam = |l: &str| l.chars().next().is_some_and(|c| c.is_ascii_digit());
    let lined: Vec<(bool, bool)> = out.iter().filter(|(_, w)| *w > 0.0).map(|(b, _)| (fam(&b.label), b.vertical)).collect();
    for (b, w) in out.iter_mut() {
        if *w > 0.0 {
            continue;
        }
        if let Some((_, v)) = lined.iter().find(|(f, _)| *f == fam(&b.label)) {
            b.vertical = *v;
        }
    }
    out.into_iter().map(|(b, _)| b).collect()
}

/// One page's trusses: each member line with the label on it, or the label of a like line of
/// its run; the labels `labels` allows (the designs' labels; none: label-like marks).
fn trusses_of(segs: &[Seg], texts: &[TextItem], labels: &[String], bubbles: &[LayoutBubble]) -> (Vec<DrawnTruss>, f64) {
    // The labels printed on the page, each with its centre and height.
    let mut marks: Vec<(String, Vec2, f64)> = Vec::new();
    for t in texts.iter().take(MAX_TEXTS) {
        let u = up(&t.value);
        for w in u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(8) {
            let ok = if labels.is_empty() { label_like(w) } else { labels.iter().any(|l| l.eq_ignore_ascii_case(w)) };
            if ok {
                marks.push((w.to_string(), centre(t), t.height));
                break;
            }
        }
    }
    if marks.is_empty() {
        return (Vec::new(), 0.0);
    }
    let mut hs: Vec<f64> = marks.iter().map(|m| m.2).filter(|h| h.is_finite() && *h > 0.0).collect();
    hs.sort_by(f64::total_cmp);
    let h = hs.get(hs.len() / 2).copied().unwrap_or(1.0);
    // Member lines: long enough, not a grid's line (an end at a bubble), each drawn once.
    let at_bubble = |p: Vec2| bubbles.iter().any(|b| Vec2::new(b.at[0], b.at[1]).dist(p) <= 3.0 * h);
    let mut lines: Vec<Seg> = Vec::new();
    let mut seen: std::collections::HashSet<[i64; 4]> = std::collections::HashSet::new();
    let cell = |v: f64| (v / (0.3 * h)).round().clamp(-1e15, 1e15) as i64;
    for s in segs.iter().filter(|s| s.len() >= MIN_MEMBER_H * h && !at_bubble(s.a) && !at_bubble(s.b)) {
        let (p, q) = if (s.a.x, s.a.y) <= (s.b.x, s.b.y) { (s.a, s.b) } else { (s.b, s.a) };
        if seen.insert([cell(p.x), cell(p.y), cell(q.x), cell(q.y)]) {
            lines.push(s.clone());
        }
        if lines.len() >= MAX_SEGMENTS {
            break;
        }
    }
    // Each label to the nearest line within reach.
    let mut label_of: Vec<Option<String>> = vec![None; lines.len()];
    for (m, c, _) in &marks {
        let best = lines.iter().enumerate().map(|(i, s)| (i, s.dist(*c))).filter(|(_, d)| *d <= LABEL_REACH_H * h).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = best
            && let Some(slot) = label_of.get_mut(i)
            && slot.is_none()
        {
            *slot = Some(m.clone());
        }
    }
    // A line no label is on takes a like line's (same colour, direction and length): the nearest.
    let labelled: Vec<(usize, &Seg, &String)> =
        lines.iter().enumerate().filter_map(|(i, s)| label_of.get(i).and_then(|l| l.as_ref()).map(|l| (i, s, l))).collect();
    let mut out = Vec::new();
    for (i, s) in lines.iter().enumerate() {
        let own = label_of.get(i).cloned().flatten();
        let (label, mine) = match own {
            Some(l) => (l, true),
            None => {
                let like = labelled
                    .iter()
                    .filter(|(_, o, _)| {
                        o.colour == s.colour
                            && o.dir().cross(s.dir()).abs() <= 0.035
                            && (o.len() - s.len()).abs() <= (LIKE_LENGTH * o.len().max(s.len())).max(0.5 * h)
                    })
                    .min_by(|a, b| {
                        let m = (s.a + s.b) * 0.5;
                        ((a.1.a + a.1.b) * 0.5).dist(m).total_cmp(&((b.1.a + b.1.b) * 0.5).dist(m))
                    });
                match like {
                    Some((_, _, l)) => ((*l).clone(), false),
                    None => continue,
                }
            }
        };
        out.push(DrawnTruss { label, a: [s.a.x, s.a.y], b: [s.b.x, s.b.y], labelled: mine });
        if out.len() >= MAX_TRUSSES {
            break;
        }
    }
    // One truss drawn as two close lines (a girder's plies, a rectangle's sides): one.
    let mut kept: Vec<DrawnTruss> = Vec::new();
    for t in out {
        let (a, b) = (Vec2::new(t.a[0], t.a[1]), Vec2::new(t.b[0], t.b[1]));
        let twin = kept.iter().any(|k| {
            let (ka, kb) = (Vec2::new(k.a[0], k.a[1]), Vec2::new(k.b[0], k.b[1]));
            let s = Seg { a: ka, b: kb, colour: String::new() };
            k.label == t.label && s.dir().cross((b - a) * (1.0 / a.dist(b).max(1e-12))).abs() <= 0.035 && s.dist(a) <= 0.5 * h && s.dist(b) <= 0.5 * h
        });
        if !twin {
            kept.push(t);
        }
    }
    (kept, h)
}

/// Read a truss layout's imported pages (page number, the page in page units). None when no page
/// draws a labelled truss.
pub(crate) fn read_pages(doc: &str, pages: &[(u32, Drawing)]) -> Option<TrussLayout> {
    let mut layout = TrussLayout { doc: doc.to_string(), ..Default::default() };
    let page_texts: Vec<Vec<TextItem>> = pages.iter().map(|(_, d)| sheet_facts::texts(d)).collect();
    for ((page, _), texts) in pages.iter().zip(&page_texts) {
        for d in designs_of(*page, texts) {
            if layout.designs.len() >= MAX_DESIGNS {
                break;
            }
            match layout.designs.iter_mut().find(|x| x.label.eq_ignore_ascii_case(&d.label)) {
                // A design given twice (its page and the truss list): what either gives.
                Some(x) => {
                    x.qty = x.qty.or(d.qty);
                    x.ply = x.ply.or(d.ply);
                    x.height_in = x.height_in.or(d.height_in);
                    x.heel_in = x.heel_in.or(d.heel_in);
                    x.pitch_in12 = x.pitch_in12.or(d.pitch_in12);
                    for (mine, theirs) in [(&mut x.top_chord, d.top_chord), (&mut x.bottom_chord, d.bottom_chord), (&mut x.webs, d.webs)] {
                        if mine.is_empty() {
                            *mine = theirs;
                        }
                    }
                    if x.type_text.is_empty() {
                        x.type_text = d.type_text;
                        x.kind = d.kind;
                    }
                }
                None => layout.designs.push(d),
            }
        }
    }
    let labels: Vec<String> = layout.designs.iter().map(|d| d.label.to_ascii_uppercase()).collect();
    for ((page, d), texts) in pages.iter().zip(&page_texts) {
        let segs = segments(d);
        let bubbles = bubbles(d, texts, &segs);
        let (trusses, h) = trusses_of(&segs, texts, &labels, &bubbles);
        // A plan page draws three trusses at least (a design page's own drawing labels one).
        if trusses.len() >= 3 {
            layout.pages.push(TrussLayoutPage { page: *page, trusses, bubbles, text_h: h });
        }
    }
    (!layout.pages.is_empty()).then_some(layout)
}

/// Read one submittal PDF as a truss layout: None when it is none (its first pages name no truss
/// document, or no page draws labelled trusses).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_file(path: &str) -> std::result::Result<Option<TrussLayout>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let n = cadaddy_io::pdf_read::page_count(&bytes).map_err(|e| e.to_string())?.min(MAX_PAGES);
    let doc_words = cadaddy_mepfix::wordrules::words("truss_layout.document_words");
    let mut pages: Vec<(u32, Drawing)> = Vec::new();
    let mut truss = false;
    for page in 1..=n {
        let opts = cadaddy_io::pdf_read::PdfOptions {
            page,
            scale: Some(1.0),
            layout: false,
            markups: false,
            images: false,
            recover_text: false,
            ..Default::default()
        };
        let d = cadaddy_io::pdf_read::read(&bytes, &opts).map(|imp| imp.drawing).map_err(|e| format!("page {page}: {e}"))?;
        if !truss {
            let all: String = sheet_facts::texts(&d).iter().map(|t| up(&t.value)).collect::<Vec<_>>().join(" ");
            truss = doc_words.iter().any(|w| all.contains(w));
            if !truss && page >= FIRST_PAGES {
                return Ok(None);
            }
        }
        pages.push((page, d));
    }
    if !truss {
        return Ok(None);
    }
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    Ok(read_pages(&name, &pages))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_file(_path: &str) -> std::result::Result<Option<TrussLayout>, String> {
    Err("reading submittal files is not available on the web".to_string())
}

/// The truss layouts among some submittal files (PDFs or folders), and the files not read with why.
pub(crate) fn read_files(paths: &[String]) -> (Vec<TrussLayout>, Vec<(String, String)>) {
    let mut out = Vec::new();
    let mut unread = Vec::new();
    for f in super::submittals::pdf_files(paths).into_iter().take(MAX_FILES) {
        if !f.to_ascii_lowercase().ends_with(".pdf") {
            continue;
        }
        match read_file(&f) {
            Ok(Some(l)) => out.push(l),
            Ok(None) => {}
            Err(e) => unread.push((f, e)),
        }
    }
    (out, unread)
}

// ---------------- laying it onto the roof ----------------

/// How a page is laid onto the plan: `q = s·R(p) + t`, `R` a quarter turn `turns` times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    pub s: f64,
    pub turns: u8,
    pub t: Vec2,
    /// Grid lines it was fitted on (0: by the outline), and how far the worst is off, plan units.
    pub grids: usize,
    pub worst: f64,
}

impl Fit {
    pub(crate) fn apply(&self, p: Vec2) -> Vec2 {
        turn(p, self.turns) * self.s + self.t
    }
}

fn turn(p: Vec2, turns: u8) -> Vec2 {
    match turns % 4 {
        1 => Vec2::new(-p.y, p.x),
        2 => Vec2::new(-p.x, -p.y),
        3 => Vec2::new(p.y, -p.x),
        _ => p,
    }
}

/// A page laid onto the plan by its grid bubbles against the plan's grid lines (label, ends):
/// each bubble of a grid the plan has fixes an x (a line up the plan) or a y; the scale, quarter
/// turn and offset most agree with (least squares, the worst left out while it is more than
/// `tol` off and three remain). None with fewer than two in one direction and one in the other.
pub(crate) fn grid_fit(page: &TrussLayoutPage, grids: &[(String, Vec2, Vec2)], tol: f64) -> Option<Fit> {
    let mut best: Option<Fit> = None;
    for turns in 0..4u8 {
        // (page coordinate after the turn, plan coordinate, along x)
        let mut rows: Vec<(f64, f64, bool)> = Vec::new();
        for b in page.bubbles.iter().take(500) {
            let Some((_, ga, gb)) = grids.iter().find(|(l, _, _)| l.eq_ignore_ascii_case(&b.label)) else { continue };
            let plan_vertical = (gb.x - ga.x).abs() < (gb.y - ga.y).abs();
            // A turn by a quarter swaps what runs up the page.
            let page_vertical = if turns % 2 == 1 { !b.vertical } else { b.vertical };
            if plan_vertical != page_vertical {
                continue;
            }
            let p = turn(Vec2::new(b.at[0], b.at[1]), turns);
            if plan_vertical {
                rows.push((p.x, (ga.x + gb.x) / 2.0, true));
            } else {
                rows.push((p.y, (ga.y + gb.y) / 2.0, false));
            }
        }
        // Each grid once (bubbles at both ends agree).
        rows.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && a.2 == b.2);
        while let Some(f) = solve(&rows, turns) {
            let off = |r: &(f64, f64, bool)| {
                let t = if r.2 { f.t.x } else { f.t.y };
                (f.s * r.0 + t - r.1).abs()
            };
            let (wi, worst) = rows.iter().enumerate().map(|(i, r)| (i, off(r))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0));
            if worst > tol && rows.len() > 3 {
                rows.remove(wi);
                continue;
            }
            let f = Fit { worst, grids: rows.len(), ..f };
            if worst <= tol && best.is_none_or(|b| (f.grids, -f.worst) > (b.grids, -b.worst)) {
                best = Some(f);
            }
            break;
        }
    }
    best
}

/// The least-squares scale and offsets for rows (page, plan, along x): two in one direction at
/// least (the scale) and one in the other.
fn solve(rows: &[(f64, f64, bool)], turns: u8) -> Option<Fit> {
    let xs: Vec<&(f64, f64, bool)> = rows.iter().filter(|r| r.2).collect();
    let ys: Vec<&(f64, f64, bool)> = rows.iter().filter(|r| !r.2).collect();
    if xs.is_empty() || ys.is_empty() || (xs.len() < 2 && ys.len() < 2) {
        return None;
    }
    // Centred sums: s from both directions together.
    let mean = |v: &[&(f64, f64, bool)], k: usize| v.iter().map(|r| if k == 0 { r.0 } else { r.1 }).sum::<f64>() / v.len() as f64;
    let (px, qx, py, qy) = (mean(&xs, 0), mean(&xs, 1), mean(&ys, 0), mean(&ys, 1));
    let (mut num, mut den) = (0.0, 0.0);
    for r in &xs {
        num += (r.0 - px) * (r.1 - qx);
        den += (r.0 - px) * (r.0 - px);
    }
    for r in &ys {
        num += (r.0 - py) * (r.1 - qy);
        den += (r.0 - py) * (r.0 - py);
    }
    if den <= 1e-18 {
        return None;
    }
    let s = num / den;
    if !(s.is_finite() && s > 0.0) {
        return None;
    }
    Some(Fit { s, turns, t: Vec2::new(qx - s * px, qy - s * py), grids: rows.len(), worst: 0.0 })
}

/// A page laid onto the roof by its trusses' extent against the roof outline's (no grid to lay it
/// by): one scale both ways when the two agree within a tenth, centred. None when they don't.
pub(crate) fn outline_fit(page: &TrussLayoutPage, outline: &[Vec2]) -> Option<Fit> {
    let pts: Vec<Vec2> = page.trusses.iter().flat_map(|t| [Vec2::new(t.a[0], t.a[1]), Vec2::new(t.b[0], t.b[1])]).collect();
    let tb = cadaddy_geom::Bounds2::from_points(pts.iter().copied());
    let rb = cadaddy_geom::Bounds2::from_points(outline.iter().copied());
    if tb.is_empty() || rb.is_empty() || tb.width() <= 1e-9 || tb.height() <= 1e-9 {
        return None;
    }
    let mut best: Option<(f64, Fit)> = None;
    for turns in [0u8, 1] {
        let (w, h) = if turns == 0 { (tb.width(), tb.height()) } else { (tb.height(), tb.width()) };
        let (sx, sy) = (rb.width() / w, rb.height() / h);
        let s = (sx + sy) / 2.0;
        let off = (sx - sy).abs() / s;
        if !(s.is_finite() && s > 0.0) || off > 0.1 {
            continue;
        }
        let c = turn(tb.center(), turns) * s;
        let f = Fit { s, turns, t: rb.center() - c, grids: 0, worst: 0.0 };
        if best.as_ref().is_none_or(|(o, _)| off < *o) {
            best = Some((off, f));
        }
    }
    best.map(|(_, f)| f)
}

/// A truss of the layout laid onto the roof: its label, design, ends (plan units) and basis.
#[derive(Clone, Debug)]
pub(crate) struct LaidTruss {
    pub label: String,
    pub kind: String,
    pub ply: u32,
    pub height_in: Option<f64>,
    /// The bearing width and largest reaction its design gives (inches, pounds).
    pub bearing_in: Option<f64>,
    pub reaction_lb: Option<f64>,
    /// Its heel (inches), pitch (rise per 12) and its top chord's, bottom chord's and webs'
    /// lumber (`2X4`), as its design gives them (Q6917): its profile.
    pub heel_in: Option<f64>,
    pub pitch_in12: Option<f64>,
    pub lumber: [String; 3],
    pub a: Vec2,
    pub b: Vec2,
    pub basis: String,
}

/// The layout laid onto one roof: its trusses, how each page was laid, and the check.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    pub trusses: Vec<LaidTruss>,
    pub pages: Vec<Value>,
}

/// A layout laid onto a roof: each page by its grid bubbles against `grids` (the roof plan's own,
/// else the storey's under it moved onto the roof plan), else by its extent against `outline`;
/// a truss two pages both draw (a match line's overlap) once. Plan units, `upf` a foot.
pub(crate) fn lay(layout: &TrussLayout, grids: &[(String, Vec2, Vec2)], outline: &[Vec2], upf: f64) -> Laid {
    let mut out = Laid::default();
    let design = |l: &str| layout.designs.iter().find(|d| d.label.eq_ignore_ascii_case(l));
    // Each truss placed by its label and the cell of its middle (half a foot).
    let tol = 0.5 * upf;
    let cell = |p: Vec2| ((p.x / tol).round().clamp(-1e15, 1e15) as i64, (p.y / tol).round().clamp(-1e15, 1e15) as i64);
    let mut at: std::collections::HashMap<(String, i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for page in layout.pages.iter().take(64) {
        let (fit, how) = match grid_fit(page, grids, 6.0 / 12.0 * upf) {
            Some(f) => (Some(f), format!("by {} grid line(s), worst {:.1}\" off", f.grids, f.worst / upf * 12.0)),
            None => match outline_fit(page, outline) {
                Some(f) => (Some(f), "by its trusses' extent against the roof's outline (no grid line the plan shares)".to_string()),
                None => (None, "not laid: no grid line the plan shares and its extent is not the roof's".to_string()),
            },
        };
        let mut placed = 0usize;
        if let Some(f) = fit {
            for t in page.trusses.iter().take(MAX_TRUSSES) {
                let (a, b) = (f.apply(Vec2::new(t.a[0], t.a[1])), f.apply(Vec2::new(t.b[0], t.b[1])));
                if !(a.is_finite() && b.is_finite()) {
                    continue;
                }
                let (cx, cy) = cell((a + b) * 0.5);
                let same = |o: &LaidTruss| (o.a.dist(a) <= tol && o.b.dist(b) <= tol) || (o.a.dist(b) <= tol && o.b.dist(a) <= tol);
                let twice = (-1..=1).any(|dx| {
                    (-1..=1).any(|dy| {
                        at.get(&(t.label.clone(), cx + dx, cy + dy)).is_some_and(|v| v.iter().any(|i| out.trusses.get(*i).is_some_and(same)))
                    })
                });
                if twice {
                    continue;
                }
                at.entry((t.label.clone(), cx, cy)).or_default().push(out.trusses.len());
                let d = design(&t.label);
                let basis = format!(
                    "truss layout {} page {}: {} as drawn{}",
                    layout.doc.chars().take(80).collect::<String>(),
                    page.page,
                    t.label,
                    d.map_or(String::new(), |d| format!(
                        " (design page {}: {}qty {}, {} ply)",
                        d.page,
                        if d.type_text.is_empty() { String::new() } else { format!("{}, ", d.type_text) },
                        d.qty.map_or_else(|| "?".to_string(), |q| q.to_string()),
                        d.ply.unwrap_or(1)
                    ))
                );
                out.trusses.push(LaidTruss {
                    label: t.label.clone(),
                    kind: d.map(|d| d.kind.clone()).filter(|k| !k.is_empty()).unwrap_or_default(),
                    ply: d.and_then(|d| d.ply).unwrap_or(1).clamp(1, 8),
                    height_in: d.and_then(|d| d.height_in),
                    bearing_in: d.and_then(|d| d.bearing_in),
                    reaction_lb: d.and_then(|d| d.reaction_lb),
                    heel_in: d.and_then(|d| d.heel_in),
                    pitch_in12: d.and_then(|d| d.pitch_in12),
                    lumber: d.map(|d| [d.top_chord.clone(), d.bottom_chord.clone(), d.webs.clone()]).unwrap_or_default(),
                    a,
                    b,
                    basis,
                });
                placed += 1;
            }
        }
        out.pages.push(json!({ "page": page.page, "trusses": page.trusses.len(), "placed": placed, "laid": how }));
    }
    out
}

/// The check of a laid layout: per label, the trusses placed against the design's quantity; and
/// each truss end on a bearing: within a foot of a bearing line (`bearings`: wall lines, plan
/// units) or a girder truss, or within two of the roof's outside edge (`outline`).
pub(crate) fn check(layout: &TrussLayout, laid: &Laid, outline: &[Vec2], bearings: &[(Vec2, Vec2)], upf: f64) -> Value {
    let mut by: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for t in &laid.trusses {
        *by.entry(t.label.to_ascii_uppercase()).or_default() += 1;
    }
    let mut labels = Vec::new();
    let mut off_qty = Vec::new();
    for (l, n) in &by {
        let qty = layout.designs.iter().find(|d| d.label.eq_ignore_ascii_case(l)).and_then(|d| d.qty);
        if qty.is_some_and(|q| q as usize != *n) {
            off_qty.push(format!("{l}: {n} drawn, design qty {}", qty.unwrap_or(0)));
        }
        labels.push(json!({ "label": l, "placed": n, "qty": qty }));
    }
    for d in layout.designs.iter().filter(|d| !by.contains_key(&d.label.to_ascii_uppercase())) {
        labels.push(json!({ "label": d.label, "placed": 0, "qty": d.qty }));
        if d.qty.is_some_and(|q| q > 0) {
            off_qty.push(format!("{}: none drawn, design qty {}", d.label, d.qty.unwrap_or(0)));
        }
    }
    let seg = |p: Vec2, a: Vec2, b: Vec2| Seg { a, b, colour: String::new() }.dist(p);
    let edges: Vec<(Vec2, Vec2)> = outline.iter().zip(outline.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect();
    let girders: Vec<(Vec2, Vec2)> = laid.trusses.iter().filter(|t| t.kind == "girder" || t.ply >= 2).map(|t| (t.a, t.b)).collect();
    let mut off_bearing = Vec::new();
    for t in &laid.trusses {
        for p in [t.a, t.b] {
            let on = edges.iter().any(|(a, b)| seg(p, *a, *b) <= EDGE_FT * upf)
                || bearings.iter().any(|(a, b)| seg(p, *a, *b) <= BEAR_FT * upf)
                || girders.iter().any(|(a, b)| (*a, *b) != (t.a, t.b) && seg(p, *a, *b) <= BEAR_FT * upf);
            if !on {
                off_bearing.push(format!("{} at ({:.0}, {:.0})", t.label, p.x, p.y));
            }
        }
    }
    json!({
        "doc": layout.doc,
        "designs": layout.designs.len(),
        "pages": laid.pages,
        "placed": laid.trusses.len(),
        "labels": labels,
        "qty_off": off_qty,
        "ends_off_bearing": off_bearing.len(),
        "off_bearing": off_bearing.into_iter().take(24).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Circle, Entity, Line, Text};
    use cadaddy_geom::Vec3;

    fn push(d: &mut Drawing, k: EntityKind, colour: Option<u8>) {
        let h = cadaddy_doc::Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let mut e = Entity::new(h, k);
        if let Some(c) = colour {
            e.common.color = cadaddy_doc::color::Color::Index(c);
        }
        d.model.push(e);
    }
    fn text(d: &mut Drawing, at: [f64; 2], h: f64, v: &str) {
        text_at(d, at, h, v, 0.0);
    }
    /// A label printed along a line running up the page, centred on it at `c`.
    fn up_label(d: &mut Drawing, c: [f64; 2], h: f64, v: &str) {
        let w = 0.6 * h * v.len() as f64;
        text_at(d, [c[0] + h / 2.0, c[1] - w / 2.0], h, v, std::f64::consts::FRAC_PI_2);
    }
    fn text_at(d: &mut Drawing, at: [f64; 2], h: f64, v: &str, rotation: f64) {
        push(
            d,
            EntityKind::Text(Text {
                insert: Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: h,
                value: v.into(),
                rotation,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: Default::default(),
                valign: Default::default(),
            }),
            None,
        );
    }
    fn line(d: &mut Drawing, a: [f64; 2], b: [f64; 2], colour: u8) {
        push(d, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }), Some(colour));
    }
    fn bubble(d: &mut Drawing, c: [f64; 2], label: &str, to: [f64; 2]) {
        push(d, EntityKind::Circle(Circle { center: Vec3::new(c[0], c[1], 0.0), radius: 0.15 }), None);
        text(d, [c[0] - 0.03 * label.len() as f64, c[1] - 0.05], 0.1, label);
        // Its grid line, from its rim across the plan.
        let u = Vec2::new(to[0] - c[0], to[1] - c[1]);
        let u = u * (1.0 / u.len().max(1e-9));
        line(d, [c[0] + 0.15 * u.x, c[1] + 0.15 * u.y], to, 7);
    }

    /// The made-up layout of the finding: a 100' x 60' box at 1/8" = 1' (page inches, the box's
    /// corner at (2, 2)), corridor walls at 26' and 34'. Common trusses (green) every 2' from the
    /// south wall to the corridor and from the corridor to the north wall, every fourth a gable
    /// (blue); flat trusses (red) across each end. One label in four printed: the rest take their
    /// run's. Grid bubbles 1-6 along the bottom (every 20'), A-C up the left (0, 26, 60).
    fn layout_page() -> Drawing {
        let mut d = Drawing::new_imperial();
        let s = 1.0 / 8.0;
        let (x0, y0) = (2.0, 2.0);
        let p = |x: f64, y: f64| [x0 + x * s, y0 + y * s];
        for i in 0..6 {
            let x = 20.0 * f64::from(i);
            bubble(&mut d, [p(x, 0.0)[0], y0 - 1.0], &(i + 1).to_string(), p(x, 62.0));
        }
        for (l, y) in [("A", 0.0), ("B", 26.0), ("C", 60.0)] {
            bubble(&mut d, [x0 - 1.0, p(0.0, y)[1]], l, p(102.0, y));
        }
        // Walls (black) round the box and the corridor's: not trusses.
        for (a, b) in [((0.0, 0.0), (100.0, 0.0)), ((0.0, 60.0), (100.0, 60.0)), ((0.0, 26.0), (100.0, 26.0)), ((0.0, 34.0), (100.0, 34.0))] {
            line(&mut d, p(a.0, a.1), p(b.0, b.1), 7);
        }
        let mut k = 0;
        let mut x = 4.0;
        while x <= 96.0 + 1e-9 {
            let gable = k % 4 == 0;
            let (colour, south, north) = if gable { (5, "GB1", "GB1") } else { (3, "CT1", "CT2") };
            line(&mut d, p(x, 0.0), p(x, 26.0), colour);
            line(&mut d, p(x, 34.0), p(x, 60.0), colour);
            if k % 4 == 1 || gable && k % 8 == 0 {
                up_label(&mut d, p(x, 13.0), 0.08, south);
                up_label(&mut d, p(x, 47.0), 0.08, north);
            }
            k += 1;
            x += 2.0;
        }
        // Flat trusses across each end: 5 at each, 6" apart, the full depth.
        for i in 0..5 {
            for (x, l) in [(0.5 + 0.5 * f64::from(i), format!("FL0{}", i + 1)), (99.5 - 0.5 * f64::from(i), format!("FL0{}", i + 1))] {
                line(&mut d, p(x, 0.0), p(x, 60.0), 1);
                up_label(&mut d, p(x, 20.0 + 5.0 * f64::from(i)), 0.08, &l);
            }
        }
        d
    }

    /// A design page as a table: header row, one row of values.
    fn design_page(label: &str, ty: &str, qty: u32, ply: u32) -> Drawing {
        let mut d = Drawing::new_imperial();
        for (x, w) in [(1.0, "Job"), (2.0, "Truss"), (3.0, "Truss Type"), (5.0, "Qty"), (6.0, "Ply")] {
            text(&mut d, [x, 10.0], 0.1, w);
        }
        for (x, v) in [(1.0, "SAMPLE".to_string()), (2.0, label.to_string()), (3.0, ty.to_string()), (5.0, qty.to_string()), (6.0, ply.to_string())] {
            text(&mut d, [x, 9.8], 0.1, &v);
        }
        line(&mut d, [1.0, 2.0], [8.0, 2.0], 7);
        line(&mut d, [1.0, 2.0], [4.5, 4.0], 7);
        line(&mut d, [4.5, 4.0], [8.0, 2.0], 7);
        text(&mut d, [4.0, 1.0], 0.1, label);
        d
    }

    fn pages() -> Vec<(u32, Drawing)> {
        let mut out = vec![(1, layout_page())];
        // Commons: 47 lines a side, 12 of them gables.
        out.push((2, design_page("CT1", "COMMON", 35, 1)));
        out.push((3, design_page("CT2", "COMMON", 35, 1)));
        out.push((4, design_page("GB1", "GABLE", 24, 1)));
        for i in 1..=5 {
            // An inline design page: `Truss: FL01 Qty: 2 Ply: 1 Type: FLAT`.
            let mut d = Drawing::new_imperial();
            text(&mut d, [1.0, 10.0], 0.1, &format!("Truss: FL0{i}"));
            text(&mut d, [1.0, 9.8], 0.1, "QTY: 2 PLY: 1");
            text(&mut d, [1.0, 9.6], 0.1, "Truss Type: FLAT");
            out.push((4 + i, d));
        }
        out
    }

    /// The plan's grid lines (12 units a foot): 1-6 every 20', A at 0, B at 26', C at 60', the box's
    /// corner at (1000, 500).
    fn plan_grids() -> Vec<(String, Vec2, Vec2)> {
        let mut g = Vec::new();
        for i in 0..6 {
            let x = 1000.0 + 240.0 * f64::from(i);
            g.push(((i + 1).to_string(), Vec2::new(x, 400.0), Vec2::new(x, 1300.0)));
        }
        for (l, y) in [("A", 0.0), ("B", 26.0), ("C", 60.0)] {
            g.push((l.to_string(), Vec2::new(900.0, 500.0 + 12.0 * y), Vec2::new(2300.0, 500.0 + 12.0 * y)));
        }
        g
    }

    #[test]
    fn a_layout_reads_its_designs_and_every_drawn_truss_with_its_label() {
        let l = read_pages("sample truss layout.pdf", &pages()).expect("a truss layout");
        let d = |lb: &str| l.designs.iter().find(|d| d.label == lb).cloned().unwrap_or_default();
        assert_eq!((d("CT1").qty, d("CT1").ply, d("CT1").kind.as_str()), (Some(35), Some(1), "common"), "{:?}", l.designs);
        assert_eq!((d("GB1").qty, d("GB1").kind.as_str()), (Some(24), "gable"), "{:?}", l.designs);
        assert_eq!((d("FL03").qty, d("FL03").ply, d("FL03").kind.as_str()), (Some(2), Some(1), "flat"), "{:?}", l.designs);
        assert_eq!(l.pages.len(), 1, "only the plan page draws trusses: {:?}", l.pages.iter().map(|p| p.page).collect::<Vec<_>>());
        let p = &l.pages[0];
        let count = |lb: &str| p.trusses.iter().filter(|t| t.label == lb).count();
        // 47 lines each side: 12 gables, 35 commons; 5 flats at each end.
        assert_eq!((count("CT1"), count("CT2"), count("GB1")), (35, 35, 24), "{:?}", p.trusses.iter().map(|t| &t.label).collect::<Vec<_>>());
        assert_eq!((1..=5).map(|i| count(&format!("FL0{i}"))).collect::<Vec<_>>(), vec![2; 5]);
        // The walls and grid lines are no trusses.
        assert_eq!(p.trusses.len(), 35 + 35 + 24 + 10);
        assert_eq!(p.bubbles.len(), 9, "{:?}", p.bubbles);
        assert!(p.bubbles.iter().find(|b| b.label == "1").is_some_and(|b| b.vertical));
        assert!(p.bubbles.iter().find(|b| b.label == "B").is_some_and(|b| !b.vertical));
    }

    #[test]
    fn a_layout_lays_onto_the_plan_by_its_grid_bubbles_and_checks_its_quantities_and_bearings() {
        let l = read_pages("sample truss layout.pdf", &pages()).expect("a truss layout");
        let laid = lay(&l, &plan_grids(), &[], 12.0);
        assert_eq!(laid.trusses.len(), 104);
        // The commons run 26' from the outside wall to the corridor's, at the grid's place.
        let m1: Vec<&LaidTruss> = laid.trusses.iter().filter(|t| t.label == "CT1").collect();
        assert!(m1.iter().all(|t| (t.a.dist(t.b) - 312.0).abs() < 0.5), "{:?}", m1.first());
        assert!(m1.iter().all(|t| (t.a.y.min(t.b.y) - 500.0).abs() < 0.5 && (t.a.y.max(t.b.y) - 812.0).abs() < 0.5), "{:?}", m1.first());
        assert!(m1.iter().any(|t| (t.a.x - 1048.0).abs() < 0.5 || (t.a.x - 1072.0).abs() < 0.5), "{:?}", m1.first());
        let outline = [Vec2::new(1000.0, 500.0), Vec2::new(2200.0, 500.0), Vec2::new(2200.0, 1220.0), Vec2::new(1000.0, 1220.0)];
        let corridor = [(Vec2::new(1000.0, 812.0), Vec2::new(2200.0, 812.0)), (Vec2::new(1000.0, 908.0), Vec2::new(2200.0, 908.0))];
        let c = check(&l, &laid, &outline, &corridor, 12.0);
        assert_eq!(c["qty_off"], json!([]), "{c}");
        assert_eq!(c["ends_off_bearing"], 0, "{c}");
        // Without the corridor's walls the commons' inner ends bear on nothing.
        let c = check(&l, &laid, &outline, &[], 12.0);
        assert_eq!(c["ends_off_bearing"], 35 + 35 + 24, "{c}");
        // A page turned a quarter (drawn with north to the left) lays the same.
        let mut turned = l.clone();
        for p in &mut turned.pages {
            for t in &mut p.trusses {
                t.a = [-t.a[1], t.a[0]];
                t.b = [-t.b[1], t.b[0]];
            }
            for b in &mut p.bubbles {
                b.at = [-b.at[1], b.at[0]];
                b.vertical = !b.vertical;
            }
        }
        let again = lay(&turned, &plan_grids(), &[], 12.0);
        assert_eq!(again.trusses.len(), 104);
        assert!(again.trusses.iter().zip(&laid.trusses).all(|(a, b)| a.a.dist(b.a) < 0.5 && a.b.dist(b.b) < 0.5));
        // No grid the plan shares: laid by the outline.
        let none = lay(&l, &[], &outline, 12.0);
        assert_eq!(none.trusses.len(), 104);
        assert!(none.pages[0]["laid"].as_str().is_some_and(|s| s.contains("outline")));
    }

    /// A truss drawn as its width: a thin closed rectangle, labelled across its middle.
    fn rect_truss(d: &mut Drawing, a: [f64; 2], b: [f64; 2], w: f64, label: &str) {
        let v = |x: f64, y: f64| cadaddy_geom::PolyVertex::new(Vec2::new(x, y));
        push(
            d,
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: vec![v(a[0], a[1] - w / 2.0), v(b[0], b[1] - w / 2.0), v(b[0], b[1] + w / 2.0), v(a[0], a[1] + w / 2.0)],
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
            Some(2),
        );
        let (c, h) = ([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], 0.08);
        text(d, [c[0] - 0.3 * h * label.len() as f64, c[1] - h / 2.0], h, label);
    }

    #[test]
    fn a_layout_of_rectangles_with_its_truss_list_on_the_plan_page_reads_alike() {
        // Trusses running across the page, each drawn as a rectangle and labelled: six commons T1,
        // a two-ply girder G1 at each end; the truss list beside the plan (MARK | QTY | PLY | TYPE).
        let mut d = Drawing::new_imperial();
        for i in 0..6 {
            let y = 2.0 + 0.25 * f64::from(i);
            rect_truss(&mut d, [2.0, y], [5.0, y], 0.03, "T1");
        }
        for y in [1.5, 3.6] {
            rect_truss(&mut d, [2.0, y], [5.0, y], 0.06, "G1");
        }
        for (x, w) in [(8.0, "MARK"), (9.0, "QTY"), (10.0, "PLY"), (11.0, "TYPE")] {
            text(&mut d, [x, 6.0], 0.1, w);
        }
        for (i, row) in [["T1", "6", "1", "COMMON"], ["G1", "2", "2", "GIRDER"]].iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                text(&mut d, [8.0 + j as f64, 5.8 - 0.2 * i as f64], 0.1, v);
            }
        }
        let l = read_pages("sample", &[(1, d)]).expect("a truss layout");
        let des = |lb: &str| l.designs.iter().find(|d| d.label == lb).cloned().unwrap_or_default();
        assert_eq!((des("T1").qty, des("T1").ply, des("T1").kind.as_str()), (Some(6), Some(1), "common"), "{:?}", l.designs);
        assert_eq!((des("G1").qty, des("G1").ply, des("G1").kind.as_str()), (Some(2), Some(2), "girder"), "{:?}", l.designs);
        let p = &l.pages[0];
        let count = |lb: &str| p.trusses.iter().filter(|t| t.label == lb).count();
        assert_eq!((count("T1"), count("G1"), p.trusses.len()), (6, 2, 8), "{:?}", p.trusses);
        // No grid: laid by the outline (100 units an inch); the list's quantities met.
        let outline = [Vec2::new(0.0, 0.0), Vec2::new(300.0, 0.0), Vec2::new(300.0, 210.0), Vec2::new(0.0, 210.0)];
        let laid = lay(&l, &[], &outline, 12.0);
        assert_eq!(laid.trusses.len(), 8);
        assert!(laid.trusses.iter().filter(|t| t.label == "G1").all(|t| t.ply == 2 && t.kind == "girder"));
        assert!(laid.trusses.iter().all(|t| (t.a.dist(t.b) - 300.0).abs() < 1.0), "{:?}", laid.trusses.first());
        let c = check(&l, &laid, &outline, &[], 12.0);
        assert_eq!(c["qty_off"], json!([]), "{c}");
    }

    #[test]
    fn a_designs_bearing_width_and_reaction_read() {
        // As a design page prints them: feet-inches-sixteenths, inches with a fraction, a bare number.
        assert_eq!(bearing_inches("0-4-8"), Some(4.5));
        assert_eq!(bearing_inches("5 1/2\""), Some(5.5));
        assert_eq!(bearing_inches("3-1/2\""), Some(3.5));
        assert_eq!(bearing_inches("5.50\""), Some(5.5));
        assert_eq!(bearing_inches("SEE NOTE"), None);
        assert_eq!(bearing_inches("12-0-0"), None);
        let t = |v: &str, y: f64| TextItem { value: v.into(), at: Vec2::new(1.0, y), height: 0.1, rotation: 0.0 };
        let d = designs_of(3, &[t("Truss: G1 Qty: 2 Ply: 2 Req'd Bearing: 0-4-8 Max Reaction: 6250 lb", 5.0)]);
        let g = d.iter().find(|d| d.label == "G1").unwrap_or_else(|| panic!("{d:?}"));
        assert_eq!((g.ply, g.bearing_in, g.reaction_lb), (Some(2), Some(4.5), Some(6250.0)), "{d:?}");
    }

    /// Q6917: a design's profile as its page prints it, inline or as lines of its own: the heel
    /// (feet-inches-sixteenths or inches), the top chord's pitch (`10/12`, `3:12`), and the chords'
    /// and webs' lumber; text that is none of them gives nothing.
    #[test]
    fn a_design_gives_its_heel_pitch_and_lumber() {
        let t = |v: &str, y: f64| TextItem { value: v.into(), at: Vec2::new(1.0, y), height: 0.1, rotation: 0.0 };
        let d = designs_of(
            7,
            &[
                t("Truss: MK7 Qty: 9 Ply: 1 Type: KICKER Heel: 0-5-8 Pitch: 10/12", 5.0),
                t("Top chord: 2x4 SP #2;", 4.0),
                t("Bot chord: 2x6 SP #2;", 3.8),
                t("Webs: 2x3 SPF #3;", 3.6),
            ],
        );
        let k = d.iter().find(|d| d.label == "MK7").unwrap_or_else(|| panic!("{d:?}"));
        assert_eq!((k.kind.as_str(), k.heel_in, k.pitch_in12), ("mono", Some(5.5), Some(10.0)), "{d:?}");
        assert_eq!((k.top_chord.as_str(), k.bottom_chord.as_str(), k.webs.as_str()), ("2X4", "2X6", "2X3"), "{d:?}");
        assert_eq!(pitch_in12("3:12"), Some(3.0));
        assert_eq!(pitch_in12("0.25 / 12"), Some(0.25));
        assert_eq!(pitch_in12("REDUCTION BASED ON"), None);
        assert_eq!(pitch_in12("40/12"), None);
        assert_eq!(pitch_in12("4/0"), None);
        assert_eq!(lumber_of("SEE DETAIL"), None);
        let d = designs_of(8, &[t("Truss: T9 Qty: 4 Ply: 1 Heel Height: 1'-2\"", 5.0)]);
        assert_eq!(d.first().and_then(|d| d.heel_in), Some(14.0), "{d:?}");
    }

    #[test]
    fn hostile_pages_never_panic() {
        let mut d = Drawing::new_imperial();
        line(&mut d, [f64::NAN, 0.0], [1.0, f64::INFINITY], 3);
        text(&mut d, [0.0, 0.0], 0.0, "CT1");
        text(&mut d, [0.0, 0.0], f64::NAN, "QTY: 99999999999 PLY: x TRUSS:");
        assert!(read_pages("x", &[(1, d)]).is_none());
        let page = TrussLayoutPage {
            page: 1,
            trusses: Vec::new(),
            bubbles: vec![LayoutBubble { label: "1".into(), at: [f64::NAN, 0.0], vertical: true }],
            text_h: 0.0,
        };
        assert!(grid_fit(&page, &plan_grids(), 6.0).is_none());
        assert!(outline_fit(&page, &[]).is_none());
        assert_eq!(kind_of(""), "");
    }
}
