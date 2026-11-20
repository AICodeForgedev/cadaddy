//! Wall types from a partition type legend drawn as sections: each family's section
//! (`TYPE B PARTITION` under it) with its layers called out beside it on leaders, a schedule of
//! its marks under the title (`B6A | 5 1/2" | 1 HOUR | UL U327 | 50-54`), and the head condition
//! key a mark's last letter names (`A - PARTITION TO EXTEND TO UNDERSIDE OF DECK`).
//!
//! Each mark is a wall type with its layers per side: a callout `EACH SIDE` is on both faces, one
//! without is on the face its leader points at (left of the studs is side 1), and a face label
//! (`CORRIDOR SIDE`) names the face it is beside. So a wall the plans tag knows how much board is
//! on each face (two layers of 5/8", or 5/8" on a 1/2" resilient channel): the depth a device's
//! mud ring has to make up.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{Assembly, AssemblyLayer, HeightRule, LayerSide, WallFrom, WallType};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::{CommandSpec, bad};
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("walls.legend", "Read Partition Type Legend", run_legend)
            .params("{region?: [x0, y0, x1, y1] (the legend sheet; default the whole drawing), sheet?: its number (for the source), framing_notes?: [[x0, y0, x1, y1], …] (the structural sheets whose framing notes name the stud material when a detail does not), apply?: bool (the wall types into the building spec, replacing those of the same names)} → {types: [{name, description, layers: [{side, material, thickness_in}], height, fire_rating, acoustic_rating, faces_in: [side 1, side 2] (board and channels each face, inches), mud_rings_in: [side 1, side 2] (the stocked plaster ring a box on the studs needs to reach that face), notes}], report: [line per family], applied}")
            .noundo(),
    ]
}

fn run_legend(s: &mut Session, p: &Value) -> Result<Value> {
    // A region is four finite numbers, its corners in order (x0 < x1, y0 < y1): anything else is
    // refused, not read as the whole drawing.
    let region = match p.get("region") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let r: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).filter(|x| x.is_finite()).collect()).unwrap_or_default();
            let arr = v.as_array().map_or(0, Vec::len);
            match r.as_slice() {
                [x0, y0, x1, y1] if arr == 4 && x0 < x1 && y0 < y1 => Some([*x0, *y0, *x1, *y1]),
                _ => return Err(bad("walls.legend", format!("`region` is [x0, y0, x1, y1] with x0 < x1 and y0 < y1, not {v}"))),
            }
        }
    };
    let sheet = match p.get("sheet") {
        None | Some(Value::Null) => "legend".to_string(),
        Some(Value::String(t)) => t.clone(),
        Some(v) => return Err(bad("walls.legend", format!("`sheet` is a sheet number (text), not {v}"))),
    };
    if p.get("apply").is_some_and(|a| !a.is_null() && !a.is_boolean()) {
        return Err(bad("walls.legend", "`apply` is true or false"));
    }
    let mut notes: Vec<([f64; 4], String)> = Vec::new();
    match p.get("framing_notes") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list.iter().take(64) {
                let r: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).filter(|x| x.is_finite()).collect()).unwrap_or_default();
                match r.as_slice() {
                    [x0, y0, x1, y1] if v.as_array().map_or(0, Vec::len) == 4 && x0 < x1 && y0 < y1 => {
                        notes.push(([*x0, *y0, *x1, *y1], "structural notes".into()));
                    }
                    _ => {
                        return Err(bad(
                            "walls.legend",
                            format!("each `framing_notes` region is [x0, y0, x1, y1] with x0 < x1 and y0 < y1, not {v}"),
                        ));
                    }
                }
            }
        }
        Some(v) => return Err(bad("walls.legend", format!("`framing_notes` is a list of regions [x0, y0, x1, y1], not {v}"))),
    }
    let framing = framing_note(s.doc()?, &notes);
    let lg = read_legend(s.doc()?, region, &sheet, framing.as_ref());
    let types: Vec<Value> = lg
        .types
        .iter()
        .map(|t| {
            let a = t.assembly.clone().unwrap_or_default();
            let face = |side| face_depth(t, side).map(|f| f.0);
            json!({
                "name": t.name,
                "description": a.description,
                "layers": a.layers.iter().map(|l| json!({"side": l.side, "material": l.material, "thickness_in": l.thickness_in})).collect::<Vec<_>>(),
                "height": a.height,
                "fire_rating": a.fire_rating,
                "acoustic_rating": a.acoustic_rating,
                "faces_in": [face(LayerSide::Side1), face(LayerSide::Side2)],
                "mud_rings_in": [face(LayerSide::Side1).and_then(ring_for), face(LayerSide::Side2).and_then(ring_for)],
                "notes": a.notes,
            })
        })
        .collect();
    let mut applied = false;
    if p.get("apply").and_then(Value::as_bool).unwrap_or(false) && !lg.types.is_empty() {
        let (mut sp, _) = super::bspec::current(s, "walls.legend")?;
        sp.wall_types.retain(|w| !lg.types.iter().any(|t| t.name.eq_ignore_ascii_case(&w.name)));
        sp.wall_types.extend(lg.types.iter().cloned());
        s.doc_mut().map_err(|e| bad("walls.legend", e.to_string()))?.building_spec = Some(sp.to_json()).into();
        applied = true;
    }
    Ok(json!({"types": types, "report": lg.report, "applied": applied}))
}

/// A stud row's depth when neither the schedule nor its callout gives one, inches.
const DEFAULT_STUD_IN: f64 = 3.5;

/// Most texts and leader segments looked at (hostile drawings).
const MAX_TEXTS: usize = 50_000;
const MAX_SEGS: usize = 200_000;

/// A mark: its family's letter, the framing depth digit(s), the head condition letter (`B6A`).
fn mark_parts(t: &str) -> Option<(char, char)> {
    let t = t.trim();
    let b = t.as_bytes();
    let n = b.len();
    let (first, last) = (b.first().copied()?, b.last().copied()?);
    let ok = (3..=4).contains(&n)
        && first.is_ascii_uppercase()
        && last.is_ascii_uppercase()
        && b.get(1..n.saturating_sub(1)).is_some_and(|m| m.iter().all(u8::is_ascii_digit));
    ok.then_some((first as char, last as char))
}

/// A family's title: `TYPE B PARTITION` → `B`.
fn family_title(t: &str) -> Option<char> {
    let u = t.trim().to_ascii_uppercase();
    let rest = u.strip_prefix("TYPE ")?.strip_suffix(" PARTITION")?.trim();
    let mut c = rest.chars();
    let letter = c.next().filter(char::is_ascii_uppercase)?;
    c.next().is_none().then_some(letter)
}

/// A head condition key line: `B - PARTITION TO EXTEND TO UNDERSIDE OF …` → (`B`, the words).
fn head_key(t: &str) -> Option<(char, String)> {
    let u = t.trim().to_ascii_uppercase();
    let mut c = u.chars();
    let letter = c.next().filter(char::is_ascii_uppercase)?;
    let rest = c.as_str().trim_start();
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('\u{2013}'))?.trim();
    rest.starts_with("PARTITION").then(|| (letter, rest.to_string()))
}

/// The height a head condition's words give, and how far above the ceiling (inches) for one that
/// goes past it. None: a partial height wall (its elevations give it).
fn head_rule(words: &str) -> Option<(HeightRule, f64)> {
    let u = words.to_ascii_uppercase();
    if u.contains("PARTIAL") {
        None
    } else if u.contains("ABOVE") && u.contains("CEILING") {
        let past = inches_in(&u).first().copied().unwrap_or(6.0);
        Some((HeightRule::AboveCeiling, past))
    } else if u.contains("CEILING") {
        Some((HeightRule::Ceiling, 6.0))
    } else if u.contains("FULL") {
        Some((HeightRule::Full, 6.0))
    } else if u.contains("DECK") || u.contains("STRUCTURE") {
        Some((HeightRule::Deck, 6.0))
    } else {
        None
    }
}

/// Whether a head condition's words stop the wall at a fire rated ceiling assembly (`TO UNDERSIDE
/// OF FIRE RATED CEILING ASSEMBLY`): the ceiling carries the wall's rating on.
fn head_to_rated_ceiling(words: &str) -> bool {
    let u = words.to_ascii_uppercase();
    matches!(head_rule(&u), Some((HeightRule::Ceiling | HeightRule::AboveCeiling, _)))
        && u.split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|w| matches!(w, [r, c] if r.starts_with("RATED") && (c.starts_with("CEILING") || c.starts_with("CLG"))))
}

/// Every inch dimension in a line (`5/8"`, `3 1/2"`, `3-1/2"`, `16"`), in order.
pub(crate) fn inches_in(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    for (k, c) in s.char_indices() {
        if c != '"' && c != '\u{2033}' {
            continue;
        }
        // Back over the number: digits, '/', '.', and one space or dash before a fraction.
        let mut j = k;
        let mut seps = 0;
        while let Some(p) = j.checked_sub(1).and_then(|i| b.get(i)).copied() {
            if p.is_ascii_digit() || p == b'/' || p == b'.' {
                j -= 1;
            } else if (p == b' ' || p == b'-')
                && seps == 0
                && j.checked_sub(2).and_then(|i| b.get(i)).is_some_and(u8::is_ascii_digit)
                && s.get(j..k).is_some_and(|r| r.contains('/'))
            {
                seps += 1;
                j -= 1;
            } else {
                break;
            }
        }
        let Some(num) = s.get(j..k).map(str::trim) else { continue };
        let frac = |f: &str| -> Option<f64> {
            let (a, b) = f.split_once('/')?;
            let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
            (b > 0.0).then(|| a / b)
        };
        let v = frac(num).or_else(|| {
            let (w, f) = num.split_once([' ', '-'])?;
            Some(w.parse::<f64>().ok()? + frac(f)?)
        });
        if let Some(v) = v.or_else(|| num.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0 && *v < 100.0) {
            out.push(v);
        }
    }
    out
}

/// A line of text on the legend.
#[derive(Clone, Debug)]
struct Line {
    s: String,
    at: Vec2,
    h: f64,
}

/// A callout: its lines joined, where it starts and its height.
#[derive(Clone, Debug)]
struct Callout {
    s: String,
    at: Vec2,
    h: f64,
}

/// What one callout says about the wall.
#[derive(Clone, Debug, PartialEq)]
enum Says {
    /// Layers on a face (outer first) and whether on both faces; marks it is for (`A5`, `A6`:
    /// those marks only, in place of the board on its face).
    Face { layers: Vec<AssemblyLayer>, both: bool, only: Vec<String> },
    /// The studs, masonry or cavity insulation.
    Core(AssemblyLayer),
    /// A face label: `CORRIDOR SIDE`.
    FaceName(String),
    /// What the wall is (`GUESTROOM DEMISING WALL`).
    Name(String),
}

fn layer(material: String, thickness_in: f64, category: &str) -> AssemblyLayer {
    AssemblyLayer { material, thickness_in, side: LayerSide::Core, category: category.into(), in_cavity: false, spacing_in: None }
}

/// The marks a callout is for: `… FOR PARTITION A5 & A6` → `A5`, `A6`.
fn only_for(u: &str) -> Vec<String> {
    let Some(rest) = u.find("FOR PARTITION").and_then(|at| u.get(at + "FOR PARTITION".len()..)) else { return Vec::new() };
    rest.trim_start_matches('S')
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| {
            (2..=4).contains(&w.len()) && w.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && w.chars().skip(1).any(|c| c.is_ascii_digit())
        })
        .map(str::to_string)
        .collect()
}

/// Read one callout.
fn says(text: &str) -> Option<Says> {
    let u = text.to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let first_in = inches_in(&u).first().copied();
    let both = u.contains("EACH SIDE") || u.contains("BOTH SIDES");
    if u.contains("GYP") || u.contains("GWB") || u.contains("GYPSUM") {
        let th = first_in?;
        let count = if u.contains("(2)") || u.contains("2 LAYERS") || u.contains("TWO LAYERS") {
            2
        } else if u.contains("(3)") || u.contains("3 LAYERS") || u.contains("THREE LAYERS") {
            3
        } else {
            1
        };
        let kind = if u.contains("WATER RESISTANT") || u.contains("MOISTURE") {
            if u.contains("TYPE") && u.contains('X') { "water resistant Type X gypsum board" } else { "water resistant gypsum board" }
        } else if u.contains("TYPE-X") || u.contains("TYPE X") || u.contains("TYPE 'X'") || u.contains("TYPE \"X\"") {
            "Type X gypsum board"
        } else if u.contains("SHAFT") {
            "shaft liner"
        } else {
            "gypsum board"
        };
        let mut layers: Vec<AssemblyLayer> = (0..count).map(|_| layer(format!("{} {kind}", frac(th)), th, "board")).collect();
        // Board on channels (`… ON 7/8" FURRING CHANNELS`, `… ON 1/2" RESILIENT CHANNELS`): the
        // channel is between the board and the studs.
        if u.contains("CHANNEL") || u.contains("FURRING") {
            let ch = inches_in(&u).get(1).copied().unwrap_or(if u.contains("RESILIENT") { 0.5 } else { 0.875 });
            let what = if u.contains("RESILIENT") { "resilient channel" } else { "furring channel" };
            layers.push(layer(format!("{} {what}", frac(ch)), ch, "furring"));
        }
        return Some(Says::Face { layers, both, only: only_for(&u) });
    }
    if u.contains("CHANNEL") || u.contains("FURRING") {
        let resilient = u.contains("RESILIENT");
        let th = first_in.filter(|v| *v <= 2.0).unwrap_or(if resilient { 0.5 } else { 0.875 });
        let what = if resilient { "resilient channel" } else { "furring channel" };
        return Some(Says::Face { layers: vec![layer(format!("{} {what}", frac(th)), th, "furring")], both, only: Vec::new() });
    }
    if u.contains("STUCCO") {
        return Some(Says::Face { layers: vec![layer("stucco".into(), first_in.unwrap_or(0.875), "finish")], both, only: Vec::new() });
    }
    if u.contains("SHEATHING") || u.contains("STRUCTURAL PANEL") {
        return Some(Says::Face {
            layers: vec![layer("wood structural panel sheathing".into(), first_in.unwrap_or(0.5), "sheathing")],
            both,
            only: Vec::new(),
        });
    }
    if u.contains("RIGID") && u.contains("INSUL") {
        // Continuous insulation outside the studs; its thickness is seldom printed (an R-value is).
        let mut l = layer("rigid insulation".into(), first_in.unwrap_or(1.0), "insulation");
        l.material =
            if first_in.is_some() { format!("{} rigid insulation", frac(l.thickness_in)) } else { "rigid insulation (thickness not given)".into() };
        return Some(Says::Face { layers: vec![l], both, only: Vec::new() });
    }
    if u.contains("STUD") {
        let lumber = nominal_lumber(&u);
        // The material the callout names (`WOOD STUDS`, `2X6`, `METAL STUDS`, `20 GA`); none:
        // plain `studs`, which the structural framing notes (else the trade default) decide.
        let material = match material_named(&u) {
            Some(true) => "wood studs",
            Some(false) => "metal studs",
            None => UNNAMED_STUDS,
        };
        let mut l = layer(material.into(), lumber.unwrap_or(0.0), "framing");
        l.spacing_in = u.find('@').and_then(|a| inches_in(&u[a..]).first().copied());
        return Some(Says::Core(l));
    }
    if u.contains("MASONRY") || u.contains("CMU") {
        return Some(Says::Core(layer("concrete masonry units".into(), first_in.unwrap_or(0.0), "masonry")));
    }
    if u.contains("BATT") || u.contains("INSULATION") || u.contains("GLASS FIBER") {
        let mut l = layer("sound batt insulation".into(), 0.0, "insulation");
        l.in_cavity = true;
        return Some(Says::Core(l));
    }
    let words: Vec<&str> = u.split(' ').collect();
    let first = words.first().copied().unwrap_or("");
    if (2..=3).contains(&words.len()) && words.last() == Some(&"SIDE") && !matches!(first, "EACH" | "BOTH" | "ONE" | "OTHER") {
        return Some(Says::FaceName(u));
    }
    if (u.ends_with(" WALL") || u.ends_with(" PARTITION")) && !u.starts_with("TYPE ") && words.len() <= 5 {
        return Some(Says::Name(u));
    }
    None
}

/// A stud callout's material when it names none (`STUDS PER STRUCTURAL`).
const UNNAMED_STUDS: &str = "studs";

/// The trade rules' words for framing material (`framing.wood_words`, `framing.steel_words`),
/// the words a framing note about walls carries, and the material assumed when nothing names it.
struct FramingWords {
    wood: Vec<String>,
    steel: Vec<String>,
    note: Vec<String>,
    default_wood: bool,
    default_source: String,
}

static FRAMING_WORDS: LazyLock<FramingWords> = LazyLock::new(|| {
    let r = super::tradeatoms::Rules::default();
    FramingWords {
        wood: r.words("framing.wood_words"),
        steel: r.words("framing.steel_words"),
        note: r.words("framing.stud_note_words"),
        default_wood: r.text("framing.default_stud_material").eq_ignore_ascii_case("wood"),
        default_source: r.source_text("framing.default_stud_material"),
    }
});

/// Whether words name wood framing (true) or steel (false); None: neither, or both.
fn material_named(u: &str) -> Option<bool> {
    let w = &*FRAMING_WORDS;
    let up = format!(" {} ", u.to_ascii_uppercase());
    let wood = w.wood.iter().any(|x| up.contains(x.as_str())) || nominal_lumber(&up).is_some();
    let steel = w.steel.iter().any(|x| up.contains(x.as_str()));
    match (wood, steel) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// The studs of a wall whose documents name no stud material (Q6712): the structural framing
/// notes' material, else the trade rules' default, and why.
pub(crate) fn default_studs(framing: Option<&FramingNote>) -> (String, String) {
    match framing {
        Some(f) => (if f.wood { "wood studs" } else { "metal studs" }.into(), format!("the structural framing notes ({})", f.source)),
        None => (format!("{} studs", if FRAMING_WORDS.default_wood { "wood" } else { "metal" }), FRAMING_WORDS.default_source.clone()),
    }
}

/// What the structural framing notes say the walls' studs are.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FramingNote {
    pub wood: bool,
    /// The lumber's depth when the note sizes it (`2X6` → 5 1/2").
    pub lumber_in: Option<f64>,
    /// The sheet and the note's words.
    pub source: String,
}

/// The stud material the framing notes in `regions` (each with its sheet number) name: a line
/// about walls or studs (with the line above it, a note's heading) naming wood or steel. The
/// material more notes name; None when none does or as many name each.
pub(crate) fn framing_note(d: &Drawing, regions: &[([f64; 4], String)]) -> Option<FramingNote> {
    if regions.is_empty() {
        return None;
    }
    let w = &*FRAMING_WORDS;
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    let mut votes: Vec<(bool, Option<f64>, String)> = Vec::new();
    for ([x0, y0, x1, y1], sheet) in regions {
        let lines: Vec<&TextItem> =
            texts.iter().filter(|t| t.at.is_finite() && t.at.x >= *x0 && t.at.x <= *x1 && t.at.y >= *y0 && t.at.y <= *y1).take(MAX_TEXTS).collect();
        for t in &lines {
            let h = t.height.max(1e-9);
            let above = lines
                .iter()
                .filter(|n| n.at.y > t.at.y && n.at.y - t.at.y <= 2.0 * h && (n.at.x - t.at.x).abs() <= 2.0 * h)
                .min_by(|a, b| a.at.y.total_cmp(&b.at.y));
            let u = t.value.to_ascii_uppercase();
            let ctx = format!("{} {u}", above.map(|a| a.value.to_ascii_uppercase()).unwrap_or_default());
            if !w.note.iter().any(|k| ctx.contains(k.as_str())) {
                continue;
            }
            if let Some(wood) = material_named(&u) {
                let quote: String = t.value.trim().chars().take(80).collect();
                votes.push((wood, nominal_lumber(&u), format!("{sheet} framing notes: \"{quote}\"")));
            }
        }
        if votes.len() > 1000 {
            break;
        }
    }
    let wood = votes.iter().filter(|v| v.0).count();
    let steel = votes.len() - wood;
    if wood == steel {
        return None;
    }
    let pick = wood > steel;
    votes.into_iter().find(|v| v.0 == pick).map(|(wood, lumber_in, source)| FramingNote { wood, lumber_in, source })
}

/// Whether `next`, the line under a callout, starts a callout of its own (callouts stacked one
/// under another, each on its own leader): the callout so far reads as a layer and `next` alone
/// reads as another (not the channel the board is on: `ON 7/8" FURRING CHANNELS`).
fn starts_callout(so_far: &str, next: &str) -> bool {
    let (a, b) = (says(so_far), says(next));
    let layer = |s: &Option<Says>| matches!(s, Some(Says::Face { .. } | Says::Core(_)));
    if !layer(&a) || !layer(&b) {
        return false;
    }
    let board = matches!(&a, Some(Says::Face { layers, .. }) if layers.iter().any(|l| l.category == "board"));
    let channel_only = matches!(&b, Some(Says::Face { layers, .. }) if layers.iter().all(|l| l.category == "furring"));
    !(board && channel_only)
}

/// A detail's frame: the rectangle of drawn lines nearest round its title (left and right sides
/// past the title's line, the bottom and top spanning them, the sides reaching both), `[x0, y0,
/// x1, y1]`.
fn frame_around(at: Vec2, h: f64, segs: &[(Vec2, Vec2)]) -> Option<[f64; 4]> {
    let tol = 0.25 * h.max(1e-9);
    let vertical = |(a, b): &&(Vec2, Vec2)| (a.x - b.x).abs() <= tol && (a.y - b.y).abs() > tol;
    let horizontal = |(a, b): &&(Vec2, Vec2)| (a.y - b.y).abs() <= tol && (a.x - b.x).abs() > tol;
    let spans = |lo: f64, hi: f64, v: f64| v >= lo.min(hi) - tol && v <= lo.max(hi) + tol;
    let side = |left: bool| {
        segs.iter()
            .filter(vertical)
            .filter(|(a, b)| spans(a.y, b.y, at.y) && if left { a.x < at.x } else { a.x > at.x })
            .map(|(a, _)| a.x)
            .min_by(|p, q| (p - at.x).abs().total_cmp(&(q - at.x).abs()))
    };
    let (x0, x1) = (side(true)?, side(false)?);
    let edge = |below: bool| {
        segs.iter()
            .filter(horizontal)
            .filter(|(a, b)| spans(a.x, b.x, x0) && spans(a.x, b.x, x1) && if below { a.y < at.y } else { a.y > at.y })
            .map(|(a, _)| a.y)
            .min_by(|p, q| (p - at.y).abs().total_cmp(&(q - at.y).abs()))
    };
    let (y0, y1) = (edge(true)?, edge(false)?);
    let reaches = |x: f64| segs.iter().filter(vertical).any(|(a, b)| (a.x - x).abs() <= tol && spans(a.y, b.y, y0) && spans(a.y, b.y, y1));
    (reaches(x0) && reaches(x1)).then_some([x0, y0, x1, y1])
}

/// Sawn lumber's depth from its nominal size (`2X4` → 3 1/2", `2X6` → 5 1/2").
fn nominal_lumber(u: &str) -> Option<f64> {
    u.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| {
        let (a, b) = w.split_once('X')?;
        let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
        let depth = match b {
            4 => 3.5,
            6 => 5.5,
            8 => 7.25,
            10 => 9.25,
            12 => 11.25,
            _ => return None,
        };
        (1..=4).contains(&a).then_some(depth)
    })
}

/// A length in inches as a board callout writes it: `5/8"`, `1 1/4"`, `7/8"`.
pub(crate) fn frac(v: f64) -> String {
    let whole = v.trunc();
    let eighths = ((v - whole) * 16.0).round() as i64;
    let (mut n, mut d) = (eighths, 16i64);
    while n > 0 && n % 2 == 0 && d > 1 {
        n /= 2;
        d /= 2;
    }
    match (whole as i64, n) {
        (w, 0) => format!("{w}\""),
        (0, n) => format!("{n}/{d}\""),
        (w, n) => format!("{w} {n}/{d}\""),
    }
}

/// One mark's schedule row.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    mark: String,
    /// Framing depths (two for a double stud wall: `3 1/2" & 5 1/2"`).
    depths: Vec<f64>,
    fire: Option<String>,
    tested: Option<String>,
    stc: Option<String>,
    notes: Vec<String>,
}

fn row_of(mark: &str, cells: &[&str]) -> Row {
    let mut r = Row { mark: mark.to_string(), ..Row::default() };
    for c in cells.iter().map(|c| c.trim()).filter(|c| !c.is_empty() && *c != "-") {
        let u = c.to_ascii_uppercase();
        if r.depths.is_empty() && !inches_in(&u).is_empty() {
            r.depths = inches_in(&u);
        } else if u.contains("HOUR") || u.ends_with(" HR") {
            r.fire = u.split(|c: char| !c.is_ascii_digit()).find(|n| !n.is_empty()).map(|n| format!("{n} HR"));
        } else if u.split(' ').any(|w| w.len() >= 4 && w.starts_with('U') && w.chars().skip(1).all(|c| c.is_ascii_digit())) {
            r.tested = Some(u);
        } else if u.chars().all(|c| c.is_ascii_digit() || c == '-')
            && u.split('-').filter_map(|n| n.parse::<u32>().ok()).any(|n| (20..=90).contains(&n))
        {
            r.stc = Some(format!("STC {u}"));
        } else {
            r.notes.push(u);
        }
    }
    r
}

/// What a legend read gives: the wall types (a mark each) and what was read, per family.
#[derive(Clone, Debug, Default)]
pub(crate) struct Legend {
    pub types: Vec<WallType>,
    pub report: Vec<String>,
}

/// The straight segments of the drawing in `region` (leaders).
fn segments(d: &Drawing, inside: &dyn Fn(Vec2) -> bool) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 && (inside(a) || inside(b)) {
                    out.push((a, b));
                }
            }
            EntityKind::LwPolyline(p) if !p.closed => {
                for w in p.vertices.windows(2) {
                    let (a, b) = (w[0].p, w[1].p);
                    if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 && (inside(a) || inside(b)) {
                        out.push((a, b));
                    }
                }
            }
            _ => {}
        }
        if out.len() >= MAX_SEGS {
            break;
        }
    }
    out
}

/// The straight edges of the drawing in `region` that a detail frame is drawn with: lines and
/// every polyline's edges (a closed one's closing edge too).
fn frame_segments(d: &Drawing, inside: &dyn Fn(Vec2) -> bool) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    let push = |a: Vec2, b: Vec2, out: &mut Vec<(Vec2, Vec2)>| {
        if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 && (inside(a) || inside(b)) {
            out.push((a, b));
        }
    };
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Line(l) => push(l.a.xy(), l.b.xy(), &mut out),
            EntityKind::LwPolyline(p) => {
                for w in p.vertices.windows(2) {
                    push(w[0].p, w[1].p, &mut out);
                }
                if p.closed
                    && let (Some(a), Some(b)) = (p.vertices.last(), p.vertices.first())
                {
                    push(a.p, b.p, &mut out);
                }
            }
            _ => {}
        }
        if out.len() >= MAX_SEGS {
            break;
        }
    }
    out
}

/// Where a callout's leader points: from a segment end at the callout's left (its first line's
/// middle), along the segments joined end to end, to the last end.
fn leader_tip(c: &Callout, segs: &[(Vec2, Vec2)]) -> Option<Vec2> {
    let start = Vec2::new(c.at.x, c.at.y + c.h * 0.5);
    let near = |p: Vec2, q: Vec2, r: f64| p.dist(q) <= r;
    let (mut i, mut end) = segs
        .iter()
        .enumerate()
        .filter_map(|(i, (a, b))| {
            // The leader starts just left of the text and runs away from it (leftwards or down).
            let (from, to) = if near(*a, start, 1.5 * c.h) {
                (*a, *b)
            } else if near(*b, start, 1.5 * c.h) {
                (*b, *a)
            } else {
                return None;
            };
            (to.x < from.x - 1e-9).then_some((i, to, from.dist(start)))
        })
        .min_by(|x, y| x.2.total_cmp(&y.2))
        .map(|(i, to, _)| (i, to))?;
    for _ in 0..4 {
        let next = segs.iter().enumerate().find_map(|(j, (a, b))| {
            if j == i {
                None
            } else if near(*a, end, 0.2 * c.h) {
                Some((j, *b))
            } else if near(*b, end, 0.2 * c.h) {
                Some((j, *a))
            } else {
                None
            }
        });
        let Some((j, to)) = next else { break };
        i = j;
        end = to;
    }
    Some(end)
}

/// Read the partition type legend(s) of the drawing (within `region`, `[x0, y0, x1, y1]`, when
/// given): each family's marks as wall types with their layers per side, ratings and head rule.
/// A stud callout that names no material takes the one `framing` (the structural framing notes)
/// names, else the trade default, and says so.
pub(crate) fn read_legend(d: &Drawing, region: Option<[f64; 4]>, sheet: &str, framing: Option<&FramingNote>) -> Legend {
    let inside = |p: Vec2| region.is_none_or(|[x0, y0, x1, y1]| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1));
    let texts: Vec<TextItem> = cadaddy_mepfix::sheet_facts::texts(d);
    let lines: Vec<Line> = texts
        .iter()
        .filter(|t| t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0 && inside(t.at))
        .take(MAX_TEXTS)
        .map(|t| Line { s: t.value.trim().to_string(), at: t.at, h: t.height })
        .collect();
    let mut out = Legend::default();
    let families: Vec<(char, &Line)> = lines.iter().filter_map(|l| Some((family_title(&l.s)?, l))).collect();
    if families.is_empty() {
        return out;
    }
    // The head condition key, with each key's words run on onto the lines under it.
    let mut heads: BTreeMap<char, (HeightRule, f64, bool)> = BTreeMap::new();
    for l in &lines {
        let Some((letter, mut words)) = head_key(&l.s) else { continue };
        let mut y = l.at.y;
        while let Some(next) = lines
            .iter()
            .filter(|n| {
                n.at.y < y && y - n.at.y <= 1.8 * l.h && n.at.x >= l.at.x - 0.5 * l.h && n.at.x <= l.at.x + 4.0 * l.h && head_key(&n.s).is_none()
            })
            .max_by(|a, b| a.at.y.total_cmp(&b.at.y))
        {
            words.push(' ');
            words.push_str(&next.s.to_ascii_uppercase());
            y = next.at.y;
        }
        if let Some((rule, above)) = head_rule(&words) {
            heads.entry(letter).or_insert((rule, above, head_to_rated_ceiling(&words)));
        }
    }
    // Each family's schedule rows: marks of its letter under its title, and the cells on each
    // mark's line to its right.
    let mut used = vec![false; lines.len()];
    let mut rows: BTreeMap<usize, Vec<Row>> = BTreeMap::new();
    for (k, l) in lines.iter().enumerate() {
        let Some((letter, _)) = mark_parts(&l.s) else { continue };
        let Some(fi) = families
            .iter()
            .enumerate()
            .filter(|(_, (fl, f))| {
                *fl == letter && f.at.y > l.at.y && f.at.y - l.at.y <= 14.0 * f.h && l.at.x >= f.at.x - 6.0 * f.h && l.at.x <= f.at.x + 25.0 * f.h
            })
            .min_by(|a, b| (a.1.1.at.y - l.at.y).total_cmp(&(b.1.1.at.y - l.at.y)))
            .map(|(i, _)| i)
        else {
            continue;
        };
        let Some(fh) = families.get(fi).map(|f| f.1.h) else { continue };
        // A row ends where the next mark on its line starts (schedules side by side).
        let row_y = |c: &Line| (c.at.y - l.at.y).abs() <= 0.5 * l.h.max(1e-9);
        let next_mark =
            lines.iter().filter(|c| row_y(c) && c.at.x > l.at.x && mark_parts(&c.s).is_some()).map(|c| c.at.x).fold(f64::INFINITY, f64::min);
        let mut cells: Vec<(usize, &Line)> = lines
            .iter()
            .enumerate()
            .filter(|(j, c)| {
                *j != k && row_y(c) && c.at.x > l.at.x && c.at.x < next_mark && c.at.x - l.at.x <= 60.0 * fh && mark_parts(&c.s).is_none()
            })
            .collect();
        cells.sort_by(|a, b| a.1.at.x.total_cmp(&b.1.at.x));
        for j in std::iter::once(k).chain(cells.iter().map(|(j, _)| *j)) {
            if let Some(u) = used.get_mut(j) {
                *u = true;
            }
        }
        let r = row_of(&l.s, &cells.iter().map(|(_, c)| c.s.as_str()).collect::<Vec<_>>());
        let list = rows.entry(fi).or_default();
        if !list.iter().any(|x| x.mark == r.mark) {
            list.push(r);
        }
    }
    let segs = segments(d, &inside);
    // Each detail's frame, when it is drawn in one (a frame round two titles is the sheet's or a
    // group's, no one detail's).
    let edges = frame_segments(d, &inside);
    let contains = |r: &[f64; 4], p: Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    let frames: Vec<Option<[f64; 4]>> = families
        .iter()
        .map(|(_, t)| frame_around(t.at, t.h, &edges).filter(|r| families.iter().filter(|(_, o)| contains(r, o.at)).count() == 1))
        .collect();
    // The family a line is a callout of: the one whose frame it is in; else, of the titles below
    // it within reach that have no frame, the nearest, and of titles side by side (one row), the
    // one whose reach starts last before the line: details side by side split their row.
    let owner = |l: &Line| -> Option<usize> {
        let framed = frames
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.filter(|r| contains(r, l.at)).map(|r| (i, (r[2] - r[0]) * (r[3] - r[1]))))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = framed {
            return families.get(i).filter(|(_, t)| l.at.y > t.at.y).map(|_| i);
        }
        let cands: Vec<(usize, f64, f64)> = families
            .iter()
            .enumerate()
            .filter(|(i, (_, f))| {
                frames.get(*i).is_some_and(Option::is_none)
                    && f.at.y < l.at.y
                    && l.at.y - f.at.y <= 70.0 * f.h
                    && l.at.x >= f.at.x - 12.0 * f.h
                    && l.at.x <= f.at.x + 50.0 * f.h
            })
            .map(|(i, (_, f))| (i, l.at.y - f.at.y, f.at.x - 12.0 * f.h))
            .collect();
        let near = cands.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
        let row = cands.iter().filter(|c| families.get(c.0).is_some_and(|(_, f)| c.1 <= near + 3.0 * f.h));
        row.max_by(|a, b| a.2.total_cmp(&b.2)).map(|c| c.0)
    };
    for (fi, (letter, _)) in families.iter().enumerate() {
        let Some(marks) = rows.get(&fi) else {
            out.report.push(format!("TYPE {letter} PARTITION: no marks in its schedule"));
            continue;
        };
        // Its callouts: the lines above its title that are its (above).
        let mut own: Vec<&Line> = lines
            .iter()
            .enumerate()
            .filter(|(k, l)| !used.get(*k).copied().unwrap_or(true) && family_title(&l.s).is_none() && owner(l) == Some(fi))
            .map(|(_, l)| l)
            .collect();
        own.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // Lines run on into a callout: the same left edge, the next line down.
        let mut callouts: Vec<Callout> = Vec::new();
        let mut taken = vec![false; own.len()];
        for (i, first) in own.iter().enumerate() {
            if taken.get(i).copied().unwrap_or(true) {
                continue;
            }
            let mut c = Callout { s: first.s.clone(), at: first.at, h: first.h };
            let mut y = first.at.y;
            for (j, next) in own.iter().enumerate().skip(i + 1) {
                let Some(t) = taken.get_mut(j) else { break };
                if !*t && (next.at.x - c.at.x).abs() <= 0.8 * c.h && y - next.at.y > 0.0 && y - next.at.y <= 1.9 * c.h {
                    if starts_callout(&c.s, &next.s) {
                        break;
                    }
                    *t = true;
                    c.s.push(' ');
                    c.s.push_str(&next.s);
                    y = next.at.y;
                }
            }
            callouts.push(c);
        }
        let read: Vec<(Callout, Says, Option<Vec2>)> = callouts
            .into_iter()
            .filter_map(|c| {
                let s = says(&c.s)?;
                let tip = leader_tip(&c, &segs);
                Some((c, s, tip))
            })
            .collect();
        // The wall's middle: where the core's leaders point, else between the tips of a callout
        // on both faces, else between all the tips.
        let tips = |f: &dyn Fn(&Says) -> bool| -> Vec<f64> { read.iter().filter(|(_, s, _)| f(s)).filter_map(|(_, _, t)| t.map(|t| t.x)).collect() };
        let mean = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
        let middle = mean(&tips(&|s| matches!(s, Says::Core(_))))
            .or_else(|| mean(&tips(&|s| matches!(s, Says::Face { both: true, .. }))))
            .or_else(|| mean(&tips(&|_| true)));
        let mut name = String::new();
        let mut face_name: Option<(LayerSide, String)> = None;
        let mut core: Vec<AssemblyLayer> = Vec::new();
        // Each face's layers (outer first), with the marks a layer is only for.
        let mut faces: Vec<(LayerSide, AssemblyLayer, Vec<String>)> = Vec::new();
        let mut unsided: Vec<(String, Vec<AssemblyLayer>, Vec<String>)> = Vec::new();
        for (c, s, tip) in &read {
            let side_of = |x: f64| match middle {
                Some(m) if x < m => Some(LayerSide::Side1),
                Some(_) => Some(LayerSide::Side2),
                None => None,
            };
            match s {
                Says::Name(n) => name = n.clone(),
                Says::FaceName(n) => {
                    if let Some(side) = side_of(c.at.x) {
                        face_name = Some((side, n.clone()));
                    }
                }
                Says::Core(l) => {
                    if !core.iter().any(|x| x.category == l.category) {
                        core.push(l.clone());
                    }
                }
                Says::Face { layers, both: true, only } => {
                    for side in [LayerSide::Side1, LayerSide::Side2] {
                        faces.extend(layers.iter().map(|l| (side, l.clone(), only.clone())));
                    }
                }
                Says::Face { layers, both: false, only } => match tip.and_then(|t| side_of(t.x)) {
                    Some(side) => faces.extend(layers.iter().map(|l| (side, l.clone(), only.clone()))),
                    None => unsided.push((c.s.clone(), layers.clone(), only.clone())),
                },
            }
        }
        // A one-face callout with no leader that names an exterior finish (stucco) is on the
        // wall's outside: the sheathed face, else side 1 (an exterior wall's outside). Rigid
        // insulation and sheathing with no leader on such a wall go there too, as the continuous
        // insulation and the sheathing under the finish. Trade practice; the note says so.
        let exterior_finish = |ls: &[AssemblyLayer]| !ls.is_empty() && ls.iter().all(|l| l.category == "finish");
        let under_finish =
            |ls: &[AssemblyLayer]| !ls.is_empty() && ls.iter().all(|l| (l.category == "insulation" && !l.in_cavity) || l.category == "sheathing");
        let has_finish = faces.iter().any(|(_, l, _)| l.category == "finish") || unsided.iter().any(|(_, ls, _)| exterior_finish(ls));
        let outside = faces.iter().find(|(_, l, _)| l.category == "sheathing").map_or(LayerSide::Side1, |(side, _, _)| *side);
        let mut placed_outside: Vec<String> = Vec::new();
        unsided.retain(|(text, ls, only)| {
            if exterior_finish(ls) || (has_finish && under_finish(ls)) {
                faces.extend(ls.iter().map(|l| (outside, l.clone(), only.clone())));
                placed_outside.push(text.clone());
                false
            } else {
                true
            }
        });
        let unsided: Vec<String> = unsided.into_iter().map(|(t, _, _)| t).collect();
        // Studs whose callout names no material: the framing notes', else the trade default.
        let unnamed = core.iter().any(|c| c.category == "framing" && c.material == UNNAMED_STUDS);
        let from_notes = unnamed && framing.is_some();
        let stud_material = |c: &AssemblyLayer| -> AssemblyLayer {
            let mut c = c.clone();
            if c.category == "framing" && c.material == UNNAMED_STUDS {
                c.material = match framing {
                    Some(f) => if f.wood { "wood studs" } else { "metal studs" }.into(),
                    None => format!("{} studs (material not given)", if FRAMING_WORDS.default_wood { "wood" } else { "metal" }),
                };
            }
            c
        };
        let material_note = unnamed.then(|| match framing {
            Some(f) => format!("stud material from the structural framing notes ({}): the detail names none", f.source),
            None => format!(
                "stud material not given by the detail or the structural framing notes: {} studs assumed ({})",
                if FRAMING_WORDS.default_wood { "wood" } else { "metal" },
                FRAMING_WORDS.default_source
            ),
        });
        let mut made = Vec::new();
        for r in marks {
            let prefix: String = r.mark.chars().take(r.mark.len().saturating_sub(1)).collect();
            let mut layers: Vec<AssemblyLayer> = Vec::new();
            for side in [LayerSide::Side1, LayerSide::Side2] {
                let here: Vec<&(LayerSide, AssemblyLayer, Vec<String>)> = faces.iter().filter(|(s, _, _)| *s == side).collect();
                // A board only for this mark takes the place of the face's outer board.
                let special: Vec<AssemblyLayer> = here.iter().filter(|(_, _, o)| o.contains(&prefix)).map(|(_, l, _)| l.clone()).collect();
                let mut list: Vec<AssemblyLayer> = here.iter().filter(|(_, _, o)| o.is_empty()).map(|(_, l, _)| l.clone()).collect();
                for sp in special {
                    match list.iter_mut().find(|l| l.category == sp.category) {
                        Some(l) => *l = sp,
                        None => list.insert(0, sp),
                    }
                }
                // Outer face first: finishes, sheathing and insulation outside, then board, then
                // channels against the studs (as the callouts are listed top down, a face's
                // order is by what it is).
                let rank = |l: &AssemblyLayer| match l.category.as_str() {
                    "finish" => 0,
                    "insulation" => 1,
                    "sheathing" => 3,
                    "board" => 2,
                    _ => 4,
                };
                list.sort_by_key(|l| rank(l));
                if side == LayerSide::Side2 {
                    list.reverse();
                }
                let mut sided: Vec<AssemblyLayer> = list
                    .into_iter()
                    .map(|mut l| {
                        l.side = side;
                        l
                    })
                    .collect();
                if side == LayerSide::Side1 {
                    layers.append(&mut sided);
                    // The core between the faces, at the schedule's depth(s) (else the callout's
                    // lumber size).
                    for c in &core {
                        let c = &stud_material(c);
                        // (Cavity insulation fills the deepest stud row: a layer is never 0"
                        // thick. A stud row the schedule and callout give no depth: 3 1/2".)
                        let stud = r.depths.iter().copied().filter(|d| *d > 0.0).fold(0.0, f64::max);
                        let depths: Vec<f64> = if c.category == "insulation" {
                            vec![if stud > 0.0 { stud } else { DEFAULT_STUD_IN }]
                        } else if !r.depths.is_empty() {
                            r.depths.clone()
                        } else if c.thickness_in <= 0.0 && c.category == "framing" && from_notes {
                            vec![framing.and_then(|f| f.lumber_in).unwrap_or(0.0)]
                        } else {
                            vec![c.thickness_in]
                        };
                        for dp in depths {
                            let mut l = c.clone();
                            let given = dp.is_finite() && dp > 0.0;
                            l.thickness_in = if given { dp } else { DEFAULT_STUD_IN };
                            if c.category != "insulation" {
                                l.material = format!("{} {}{}", frac(l.thickness_in), c.material, if given { "" } else { " (depth not given)" });
                            }
                            layers.push(l);
                        }
                    }
                } else {
                    layers.append(&mut sided);
                }
            }
            let mut notes: Vec<String> = Vec::new();
            if let Some(t) = &r.tested {
                notes.push(format!("tested assembly {t}"));
            }
            notes.extend(r.notes.iter().cloned());
            if let Some((side, n)) = &face_name {
                notes.push(format!("{}: {n}", if *side == LayerSide::Side1 { "side 1" } else { "side 2" }));
            }
            for u in &unsided {
                notes.push(format!("one face, which not read: {u}"));
            }
            for u in &placed_outside {
                notes.push(format!(
                    "on the {} face, the wall's outside (no leader read; trade practice puts an exterior finish outside): {u}",
                    if outside == LayerSide::Side1 { "side 1" } else { "side 2" }
                ));
            }
            notes.extend(material_note.iter().cloned());
            let head = r.mark.chars().last().and_then(|c| heads.get(&c).copied());
            let layers_external = layers.iter().any(|l| l.category == "finish");
            let thickness: f64 = layers.iter().filter(|l| !l.in_cavity).map(|l| l.thickness_in).sum();
            made.push(WallType {
                name: r.mark.clone(),
                height_ft: None,
                thickness_in: if thickness > 0.0 { thickness } else { 6.0 },
                from: WallFrom::Pairs,
                assembly: Some(Assembly {
                    tag: r.mark.clone(),
                    description: if name.is_empty() { format!("TYPE {letter} PARTITION") } else { format!("TYPE {letter} PARTITION - {name}") },
                    layers,
                    height: head.map(|h| h.0),
                    above_ceiling_in: head.map_or(6.0, |h| h.1),
                    to_rated_ceiling: head.is_some_and(|h| h.2),
                    fire_rating: r.fire.clone(),
                    acoustic_rating: r.stc.clone(),
                    external: layers_external,
                    notes,
                    head: None,
                    source: format!("{sheet} partition type legend, mark {}", r.mark),
                }),
            });
        }
        out.report.push(format!(
            "TYPE {letter} PARTITION: {} marks ({}), {} callouts read{}{}",
            made.len(),
            made.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", "),
            read.len(),
            if middle.is_none() { "; no leaders found: one-face layers not placed" } else { "" },
            if unsided.is_empty() { String::new() } else { format!("; {} one-face callouts without a leader", unsided.len()) }
        ));
        for t in made {
            if !out.types.iter().any(|x| x.name == t.name) {
                out.types.push(t);
            }
        }
    }
    out
}

/// How far from a wall (feet) its tag may stand: beside it, or at the end of a short leader.
const TAG_REACH_FT: f64 = 4.0;
/// A gap along a wall's line (feet) that a tagged wall carries on across: a door's width.
const RUN_GAP_FT: f64 = 4.0;
/// Most walls one tag types (a wall line round a corridor's doors).
const MAX_RUN: usize = 400;

/// Distance from `p` to the segment `a`–`b`.
fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

/// Whether wall `w` carries on the line of wall `v`: parallel, on its centreline (within half
/// its thickness, 2" at least), as thick (within 1"), and starting within a door's width of it.
fn in_line(v: &(Vec2, Vec2, f64), w: &(Vec2, Vec2, f64), upf: f64) -> bool {
    let (va, vb, vt) = *v;
    let (wa, wb, wt) = *w;
    let (lv, lw) = (va.dist(vb), wa.dist(wb));
    if lv <= 1e-9 || lw <= 1e-9 || (vt - wt).abs() > upf / 12.0 {
        return false;
    }
    let (u, uw) = ((vb - va) * (1.0 / lv), (wb - wa) * (1.0 / lw));
    if u.cross(uw).abs() > 0.035 {
        return false;
    }
    let off = |p: Vec2| u.perp().dot(p - va).abs();
    if off(wa).max(off(wb)) > (vt / 2.0).max(2.0 * upf / 12.0) {
        return false;
    }
    let (s0, s1) = (u.dot(wa - va), u.dot(wb - va));
    let gap = if s1.max(s0) < 0.0 {
        -s1.max(s0)
    } else if s0.min(s1) > lv {
        s0.min(s1) - lv
    } else {
        0.0
    };
    gap <= RUN_GAP_FT * upf
}

/// A wall type tag read off a plan (Q6812): its mark, where its symbol stands and where its
/// leader lands when it has one (both on the level's plan), and where it was read (the level's
/// plan sheet, an enlarged plan registered onto it, a typical unit's plan).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WallTag {
    pub mark: String,
    pub at: Vec2,
    pub tip: Option<Vec2>,
    pub source: String,
}

/// How far (feet) past a wall's face a tag's leader may land and still point at it.
const TIP_REACH_FT: f64 = 1.0;

/// The wall marks a level's plan tags give: each tag that is a legend mark types the planned wall
/// its leader lands on (within [`TIP_REACH_FT`] of its face), else the wall nearest the tag
/// (within [`TAG_REACH_FT`]), and the walls carrying on its line (across door openings); a wall
/// two tags reach takes the nearer tag's. `walls`: the level's planned walls (centreline ends,
/// thickness). The marks (each with its tag's source), and the tags no wall was near.
pub(crate) fn plan_marks(tags: &[WallTag], walls: &[(Vec2, Vec2, f64)], level: &str, upf: f64) -> (Vec<cadaddy_walk3d::WallMark>, usize) {
    // Each wall's tag (index) and how far it was.
    let mut typed: Vec<Option<(usize, f64)>> = vec![None; walls.len()];
    let mut lost = 0usize;
    let nearest = |p: Vec2, reach: &dyn Fn(f64) -> f64| {
        walls
            .iter()
            .enumerate()
            .map(|(i, (a, b, t))| (i, seg_dist(p, *a, *b), *t))
            .filter(|(_, d, t)| d.is_finite() && *d <= reach(*t))
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(i, d, _)| (i, d))
    };
    for (ti, tag) in tags.iter().enumerate() {
        let by_tip = tag.tip.and_then(|p| nearest(p, &|t: f64| t / 2.0 + TIP_REACH_FT * upf));
        let Some((i, dist)) = by_tip.or_else(|| nearest(tag.at, &|_| TAG_REACH_FT * upf)) else {
            lost += 1;
            continue;
        };
        let mut run = vec![i];
        let mut k = 0;
        while let Some(&j) = run.get(k) {
            k += 1;
            let Some(v) = walls.get(j) else { continue };
            for (n, w) in walls.iter().enumerate() {
                if run.len() >= MAX_RUN {
                    break;
                }
                if !run.contains(&n) && in_line(v, w, upf) {
                    run.push(n);
                }
            }
        }
        for j in run {
            if let Some(slot) = typed.get_mut(j)
                && slot.as_ref().is_none_or(|(_, d)| dist < *d)
            {
                *slot = Some((ti, dist));
            }
        }
    }
    let marks = walls
        .iter()
        .zip(typed)
        .filter_map(|((a, b, _), t)| {
            let tag = tags.get(t?.0)?;
            Some(cadaddy_walk3d::WallMark {
                level: level.to_string(),
                a: [a.x, a.y],
                b: [b.x, b.y],
                wall_type: tag.mark.clone(),
                height_ft: None,
                guess: None,
                source: tag.source.clone(),
                status: Some(cadaddy_walk3d::MarkStatus::Drawing),
                height_source: String::new(),
            })
        })
        .collect();
    (marks, lost)
}

/// A drawn wall within this much (inches) of a tagged wall's thickness is of its thickness.
const SAME_THICKNESS_IN: f64 = 0.5;

/// Most walls the outline test weighs on one level (each against every other).
const MAX_OUTLINE_WALLS: usize = 5_000;

/// Which of a level's planned walls lie on the building's outline (Q6812): straight out from
/// either face (square to the wall, at a quarter, half and three quarters along) no other wall
/// of the level is met at two of the three. An inside wall has walls past both faces.
pub(crate) fn outline_walls(walls: &[(Vec2, Vec2, f64)]) -> Vec<bool> {
    let n = walls.len().min(MAX_OUTLINE_WALLS);
    // Whether the ray from `p` along `dir` crosses wall `j`'s centreline.
    let hits = |p: Vec2, dir: Vec2, j: usize| {
        let Some((a, b, _)) = walls.get(j) else { return false };
        let e = *b - *a;
        let den = dir.cross(e);
        if den.abs() <= 1e-12 {
            return false;
        }
        let t = (*a - p).cross(e) / den;
        let u = (*a - p).cross(dir) / den;
        t > 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&u)
    };
    walls
        .iter()
        .enumerate()
        .map(|(i, (a, b, t))| {
            let len = a.dist(*b);
            if i >= n || !len.is_finite() || len <= 1e-9 {
                return false;
            }
            let u = (*b - *a) * (1.0 / len);
            [u.perp(), u.perp() * -1.0].into_iter().any(|dir| {
                let clear = [0.25, 0.5, 0.75]
                    .into_iter()
                    .filter(|f| {
                        let p = *a + (*b - *a) * *f + dir * (t / 2.0);
                        !(0..n).any(|j| j != i && hits(p, dir, j))
                    })
                    .count();
                clear >= 2
            })
        })
        .collect()
}

/// Whether a legend's wall type is an exterior wall's: the legend says so (an exterior finish
/// read, or its title).
fn exterior_type(t: &WallType) -> bool {
    t.assembly.as_ref().is_some_and(|a| a.external || a.description.to_ascii_uppercase().contains("EXTERIOR"))
}

/// The legend types whose use fits a wall (Q6812): an outline wall an exterior type, an inside
/// wall any other. A legend with no exterior type says nothing of use: all its types fit.
fn use_fits(types: &[WallType], outside: bool) -> Vec<&WallType> {
    let legend: Vec<&WallType> = types.iter().filter(|t| super::wallgen::legend_thickness(t).is_some()).collect();
    if !legend.iter().any(|t| exterior_type(t)) {
        return legend;
    }
    legend.into_iter().filter(|t| exterior_type(t) == outside).collect()
}

/// What [`fill_marks`] did on a level: the walls given a type, and how many walls each way.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Filled {
    pub marks: Vec<cadaddy_walk3d::WallMark>,
    /// Typed like the tagged walls of their thickness and use.
    pub by_tagged: usize,
    /// Typed by the legend thickness their drawn line pair matches.
    pub by_legend: usize,
    /// No legend type within the match: the nearest one of their use.
    pub by_nearest: usize,
    /// Left untyped (no legend type of their use near their drawn thickness): the walls'
    /// indices.
    pub untyped: Vec<usize>,
}

/// The walls no tag typed (Q6812), each given a legend type, never a name made up from its
/// thickness, in order: the type most tagged walls of its drawn thickness and its use (outline
/// or inside) on its level carry; the legend type of its use whose total thickness matches its
/// drawn line pair within `match_in` (several: the one its level's tags use most, else the
/// legend's first, the others said); the nearest one of its use within `nearest_in`. Else it is
/// left untyped and counted. Each is a guess that says why. `walls`: the level's planned walls;
/// `outside`: which lie on the outline ([`outline_walls`]); `tagged`: the level's marks from tags;
/// `types`: the legend's types.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill_marks(
    walls: &[(Vec2, Vec2, f64)],
    outside: &[bool],
    tagged: &[cadaddy_walk3d::WallMark],
    types: &[WallType],
    level: &str,
    upf: f64,
    source: &str,
    (match_in, nearest_in): (f64, f64),
) -> Filled {
    let same = |w: &(Vec2, Vec2, f64), m: &cadaddy_walk3d::WallMark| {
        let tol = upf / 12.0;
        (w.0.dist(Vec2::new(m.a[0], m.a[1])) <= tol && w.1.dist(Vec2::new(m.b[0], m.b[1])) <= tol)
            || (w.0.dist(Vec2::new(m.b[0], m.b[1])) <= tol && w.1.dist(Vec2::new(m.a[0], m.a[1])) <= tol)
    };
    let on_outline = |i: usize| outside.get(i).copied().unwrap_or(false);
    let side = |o: bool| if o { "outline" } else { "inside" };
    // The tagged walls' drawn thickness (inches), use and type.
    let known: Vec<(f64, bool, &str)> = walls
        .iter()
        .enumerate()
        .filter_map(|(i, w)| tagged.iter().find(|m| same(w, m)).map(|m| (w.2 / upf * 12.0, on_outline(i), m.wall_type.as_str())))
        .collect();
    // How often the level's tags use each type.
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for (_, _, n) in &known {
        *used.entry(n.to_ascii_uppercase()).or_default() += 1;
    }
    let uses = |t: &WallType| used.get(&t.name.to_ascii_uppercase()).copied().unwrap_or(0);
    let mut out = Filled::default();
    for (i, w) in walls.iter().enumerate() {
        if tagged.iter().any(|m| same(w, m)) {
            continue;
        }
        let t = w.2 / upf * 12.0;
        if !t.is_finite() {
            out.untyped.push(i);
            continue;
        }
        let o = on_outline(i);
        let fits = use_fits(types, o);
        let fits_named = |n: &str| fits.iter().any(|f| f.name.eq_ignore_ascii_case(n));
        // The tagged walls of its thickness and use.
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for (k, ko, name) in &known {
            if (k - t).abs() <= SAME_THICKNESS_IN && *ko == o && (fits.is_empty() || fits_named(name)) {
                *count.entry(name).or_default() += 1;
            }
        }
        let from_tags = count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)));
        let thick = |x: &WallType| super::wallgen::legend_thickness(x).map_or(f64::INFINITY, |l| (l - t).abs());
        let (name, why) = if let Some((name, n)) = from_tags {
            out.by_tagged += 1;
            (name.to_string(), format!("no tag: {n} tagged {} walls {} thick on its level are {name}", side(o), frac(t)))
        } else {
            let mut matching: Vec<&WallType> = fits.iter().copied().filter(|x| thick(x) <= match_in).collect();
            // The one the level's tags use most (a stable sort keeps the legend's order).
            matching.sort_by_key(|x| std::cmp::Reverse(uses(x)));
            if let Some(first) = matching.first() {
                out.by_legend += 1;
                let others: Vec<&str> = matching.iter().skip(1).map(|x| x.name.as_str()).collect();
                let lt = super::wallgen::legend_thickness(first).unwrap_or(t);
                (
                    first.name.clone(),
                    format!(
                        "no tag: its drawn {} matches type {}'s legend {} (within {}){}{}",
                        frac(t),
                        first.name,
                        frac(lt),
                        frac(match_in),
                        if o { ", an outline wall" } else { "" },
                        if others.is_empty() { String::new() } else { format!("; {} fit too", others.join(", ")) }
                    ),
                )
            } else if let Some(near) = fits.iter().copied().filter(|x| thick(x) <= nearest_in).min_by(|a, b| thick(a).total_cmp(&thick(b))) {
                out.by_nearest += 1;
                let lt = super::wallgen::legend_thickness(near).unwrap_or(t);
                (
                    near.name.clone(),
                    format!(
                        "no tag, and no legend type of an {} wall within {} of its drawn {}: the nearest, {} ({})",
                        side(o),
                        frac(match_in),
                        frac(t),
                        near.name,
                        frac(lt)
                    ),
                )
            } else {
                out.untyped.push(i);
                continue;
            }
        };
        out.marks.push(cadaddy_walk3d::WallMark {
            level: level.to_string(),
            a: [w.0.x, w.0.y],
            b: [w.1.x, w.1.y],
            wall_type: name,
            height_ft: None,
            guess: Some(why),
            source: format!("{source} (no tag)"),
            status: Some(cadaddy_walk3d::MarkStatus::Guess),
            height_source: String::new(),
        });
    }
    out
}

/// Most lines one leader is followed along.
const MAX_LEADER_LINES: usize = 6;

/// The lines a plan's tags' leaders may be drawn with (not wall faces), kept by their ends for
/// finding the leader of a tag (Q6812).
pub(crate) struct Leaders {
    segs: Vec<(Vec2, Vec2)>,
    cell: f64,
    by_cell: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl Leaders {
    /// The straight lines of `d` (lines, open polylines' edges) whose layer `keep` keeps and that
    /// have an end in `region`. `cell`: the lookup's cell (a few text heights).
    pub(crate) fn of(d: &Drawing, region: Option<[f64; 4]>, keep: &dyn Fn(&str) -> bool, cell: f64) -> Leaders {
        let inside = |p: Vec2| region.is_none_or(|[x0, y0, x1, y1]| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1));
        let mut segs = Vec::new();
        for e in d.model.iter() {
            if segs.len() >= MAX_SEGS {
                break;
            }
            if !keep(&e.common.layer) {
                continue;
            }
            let mut push = |a: Vec2, b: Vec2| {
                if a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 && (inside(a) || inside(b)) {
                    segs.push((a, b));
                }
            };
            match &e.kind {
                EntityKind::Line(l) => push(l.a.xy(), l.b.xy()),
                EntityKind::LwPolyline(p) if !p.closed => {
                    for w in p.vertices.windows(2) {
                        push(w[0].p, w[1].p);
                    }
                }
                _ => {}
            }
        }
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        let mut by_cell: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for (i, (a, b)) in segs.iter().enumerate() {
            for p in [a, b] {
                by_cell.entry(((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)).or_default().push(i);
            }
        }
        Leaders { segs, cell, by_cell }
    }

    /// The lines with an end within `r` of `p`: (line, that end, its other end).
    fn ends_near(&self, p: Vec2, r: f64) -> Vec<(usize, Vec2, Vec2)> {
        let c = |v: f64| (v / self.cell).floor() as i64;
        let n = (r / self.cell).ceil().clamp(0.0, 8.0) as i64;
        let (cx, cy) = (c(p.x), c(p.y));
        let mut out = Vec::new();
        for gx in cx - n..=cx + n {
            for gy in cy - n..=cy + n {
                for &i in self.by_cell.get(&(gx, gy)).into_iter().flatten() {
                    let Some((a, b)) = self.segs.get(i) else { continue };
                    for (near, far) in [(*a, *b), (*b, *a)] {
                        if near.dist(p) <= r && !out.iter().any(|(j, n, _): &(usize, Vec2, Vec2)| *j == i && *n == near) {
                            out.push((i, near, far));
                        }
                    }
                }
            }
        }
        out
    }

    /// Where the leader of a tag printed at `centre` (its lettering `half_w` wide each side,
    /// `h` high) lands: a line starting just outside its symbol (within a few text heights of
    /// its lettering) and running away from it, followed along the lines joined end to end to the
    /// last end. None when no line leaves the tag (a tag on its wall).
    pub(crate) fn tip(&self, centre: Vec2, half_w: f64, h: f64) -> Option<Vec2> {
        let h = if h.is_finite() && h > 0.0 { h } else { return None };
        let reach = half_w.max(0.5 * h) + 2.5 * h;
        let (mut used, mut end) = self
            .ends_near(centre, reach)
            .into_iter()
            .filter(|(_, near, far)| {
                let (dn, df) = (near.dist(centre), far.dist(centre));
                df >= reach && df >= dn + h
            })
            .min_by(|x, y| x.1.dist(centre).total_cmp(&y.1.dist(centre)))
            .map(|(i, _, far)| (vec![i], far))?;
        for _ in 0..MAX_LEADER_LINES {
            let next = self
                .ends_near(end, 0.2 * h)
                .into_iter()
                .filter(|(i, _, far)| !used.contains(i) && far.dist(centre) > end.dist(centre))
                .min_by(|x, y| x.1.dist(end).total_cmp(&y.1.dist(end)));
            let Some((i, _, far)) = next else { break };
            used.push(i);
            end = far;
        }
        Some(end)
    }
}

/// A tag's lettering's middle and half width from its insertion point (the baseline's start of
/// a line of text, its height `h` and characters `n`, turned `rotation`).
pub(crate) fn tag_centre(at: Vec2, h: f64, n: usize, rotation: f64) -> (Vec2, f64) {
    let half_w = 0.35 * h * n as f64;
    let (s, c) = rotation.sin_cos();
    let (along, up) = (Vec2::new(c, s), Vec2::new(-s, c));
    (at + along * half_w + up * (0.5 * h), half_w)
}

/// The face of a wall type a box on it is on, and that face's finish: by the face the legend
/// names (`side 1: CORRIDOR SIDE` — a box in a room the name holds is on that face, else on the
/// other); faces alike need no side. None when the type has no face layers. The depth, the
/// words for it, and a note when the faces differ and nothing says which.
pub(crate) fn box_face(t: &WallType, room: &str) -> Option<(f64, String, Option<String>)> {
    let f1 = face_depth(t, LayerSide::Side1);
    let f2 = face_depth(t, LayerSide::Side2);
    let same = match (&f1, &f2) {
        (Some(a), Some(b)) => (a.0 - b.0).abs() < 1e-6,
        _ => false,
    };
    if same || f2.is_none() {
        return f1.map(|(d, w)| (d, w, None));
    }
    if f1.is_none() {
        return f2.map(|(d, w)| (d, w, None));
    }
    let named = t
        .assembly
        .as_ref()
        .and_then(|a| a.notes.iter().find_map(|n| n.strip_prefix("side 1: ").map(|x| x.trim_end_matches(" SIDE").trim().to_ascii_uppercase())));
    let (a, b) = (f1?, f2?);
    match named {
        Some(face) if !face.is_empty() => {
            let on_named = room.to_ascii_uppercase().contains(&face);
            let (d, w) = if on_named { a } else { b };
            Some((d, w, None))
        }
        _ => {
            let deeper = if a.0 >= b.0 { a.clone() } else { b.clone() };
            Some((deeper.0, deeper.1, Some(format!("the faces differ ({} | {}): check which face the box is on", frac(a.0), frac(b.0)))))
        }
    }
}

/// The finish on one face of a wall type, inches: its board and the channels or furring it is
/// hung on (what a box on the studs has to reach through), and the words for it.
pub(crate) fn face_depth(t: &WallType, side: LayerSide) -> Option<(f64, String)> {
    let a = t.assembly.as_ref()?;
    let on: Vec<&AssemblyLayer> = a.layers.iter().filter(|l| l.side == side && matches!(l.category.as_str(), "board" | "furring")).collect();
    if on.is_empty() {
        return None;
    }
    let depth: f64 = on.iter().map(|l| l.thickness_in).sum();
    Some((depth, on.iter().map(|l| l.material.as_str()).collect::<Vec<_>>().join(" + ")))
}

/// Plaster (mud) ring depths stocked, inches.
const RING_DEPTHS: [f64; 8] = [0.25, 0.5, 0.625, 0.75, 1.0, 1.25, 1.5, 2.0];

/// The ring for a face's finish: the shallowest stocked ring at least as deep (a box may sit back
/// from a noncombustible face by no more than 1/4", NEC 314.20; one deeper stands proud).
pub(crate) fn ring_for(depth_in: f64) -> Option<f64> {
    RING_DEPTHS.iter().copied().find(|r| *r + 1e-6 >= depth_in)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Line as DLine, Space, Text};
    use cadaddy_geom::Vec3;

    #[test]
    fn a_legend_region_that_is_no_rectangle_is_refused() {
        let mut s = Session::new();
        s.execute("new", &json!({})).expect("new");
        for bad in [
            json!({"region": "abc"}),
            json!({"region": [10, 10, 0, 0]}),
            json!({"region": [0, 0, 5]}),
            json!({"region": [0, 0, "x", 5]}),
            json!({"sheet": 7}),
            json!({"apply": "yes"}),
        ] {
            assert!(s.execute("walls.legend", &bad).is_err(), "{bad}");
        }
        assert!(s.execute("walls.legend", &json!({"region": [0, 0, 100, 50]})).is_ok());
    }

    fn text(d: &mut Drawing, v: &str, x: f64, y: f64, h: f64) {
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
        d.add(&Space::Model, Common::default(), EntityKind::Text(t)).ok();
    }

    fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
        d.add(&Space::Model, Common::default(), EntityKind::Line(DLine { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).ok();
    }

    /// A made-up legend: family Q (a wall between a hall and a suite: board each face, a
    /// resilient channel on the right face only, studs), family W (two layers each face; one
    /// mark's left face is moisture resistant), and the head key.
    fn legend() -> Drawing {
        let mut d = Drawing::default();
        let h = 2.0;
        // Q's section: the wall's faces at x 100 and 110; callouts at x 130 with leaders.
        text(&mut d, "5/8\" TYPE-X GYP. BD.", 130.0, 200.0, h);
        text(&mut d, "EACH SIDE", 130.0, 197.0, h);
        line(&mut d, (129.0, 201.0), (99.0, 190.0));
        line(&mut d, (129.0, 201.0), (111.0, 190.0));
        text(&mut d, "1/2\" RESILIENT CHANNEL", 130.0, 185.0, h);
        text(&mut d, "@ 16\" O.C.", 130.0, 182.0, h);
        line(&mut d, (129.0, 186.0), (125.0, 186.0));
        line(&mut d, (125.0, 186.0), (110.5, 180.0));
        text(&mut d, "WOOD STUDS", 130.0, 170.0, h);
        line(&mut d, (129.0, 171.0), (105.0, 165.0));
        text(&mut d, "SOUND BATT INSULATION", 130.0, 160.0, h);
        line(&mut d, (129.0, 161.0), (104.0, 150.0));
        text(&mut d, "HALL SIDE", 70.0, 175.0, h);
        text(&mut d, "SUITE SEPARATION WALL", 90.0, 135.0, h);
        text(&mut d, "TYPE Q PARTITION", 90.0, 128.0, 3.0);
        text(&mut d, "Q4B", 92.0, 118.0, h);
        text(&mut d, "3 1/2\"", 102.0, 118.0, h);
        text(&mut d, "1 HOUR", 115.0, 118.0, h);
        text(&mut d, "UL U999", 135.0, 118.0, h);
        text(&mut d, "52", 150.0, 118.0, h);
        // W's section further down: faces at x 100 and 112.
        text(&mut d, "(2) LAYERS 5/8\" TYPE-X", 130.0, 60.0, h);
        text(&mut d, "GYP. BD. EACH SIDE", 130.0, 57.0, h);
        line(&mut d, (129.0, 61.0), (99.0, 50.0));
        line(&mut d, (129.0, 61.0), (113.0, 50.0));
        text(&mut d, "5/8\" WATER RESISTANT", 130.0, 45.0, h);
        text(&mut d, "TYPE-X GYP. BD. FOR", 130.0, 42.0, h);
        text(&mut d, "PARTITION W6", 130.0, 39.0, h);
        line(&mut d, (129.0, 46.0), (99.5, 40.0));
        text(&mut d, "2X6 WOOD STUDS", 130.0, 30.0, h);
        line(&mut d, (129.0, 31.0), (106.0, 25.0));
        text(&mut d, "TYPE W PARTITION", 90.0, 10.0, 3.0);
        text(&mut d, "W4A", 92.0, 0.0, h);
        text(&mut d, "3 1/2\"", 102.0, 0.0, h);
        text(&mut d, "2 HOUR", 115.0, 0.0, h);
        text(&mut d, "W6A", 92.0, -4.0, h);
        text(&mut d, "5 1/2\"", 102.0, -4.0, h);
        text(&mut d, "2 HOUR", 115.0, -4.0, h);
        // The head key.
        text(&mut d, "A - PARTITION TO EXTEND TO UNDERSIDE OF DECK", 300.0, 100.0, h);
        text(&mut d, "B - PARTITION TO EXTEND TO UNDERSIDE OF FIRE", 300.0, 95.0, h);
        text(&mut d, "RATED CEILING ASSEMBLY", 304.0, 92.0, h);
        d
    }

    fn side(t: &WallType, s: LayerSide) -> Vec<String> {
        t.assembly.as_ref().unwrap().layers.iter().filter(|l| l.side == s).map(|l| l.material.clone()).collect()
    }

    /// A made-up exterior wall family: sheathing (left face) and board (right face) with leaders,
    /// studs, and callouts with no leader read: an exterior finish and rigid insulation.
    fn exterior_legend(finish: bool) -> Drawing {
        let mut d = Drawing::default();
        let h = 2.0;
        text(&mut d, "1/2\" WOOD STRUCTURAL PANEL SHEATHING", 130.0, 200.0, h);
        line(&mut d, (129.0, 201.0), (99.0, 190.0));
        text(&mut d, "5/8\" TYPE-X GYP. BD.", 130.0, 190.0, h);
        line(&mut d, (129.0, 191.0), (111.0, 180.0));
        text(&mut d, "2X6 WOOD STUDS @ 16\" O.C.", 130.0, 175.0, h);
        line(&mut d, (129.0, 176.0), (105.0, 165.0));
        if finish {
            text(&mut d, "PORTLAND CEMENT STUCCO", 60.0, 200.0, h);
        }
        text(&mut d, "R-3.8 RIGID INSULATION", 60.0, 185.0, h);
        text(&mut d, "TYPE E PARTITION", 90.0, 128.0, 3.0);
        text(&mut d, "E6A", 92.0, 118.0, h);
        text(&mut d, "5 1/2\"", 102.0, 118.0, h);
        text(&mut d, "1 HOUR", 115.0, 118.0, h);
        d
    }

    #[test]
    fn an_exterior_finish_with_no_leader_read_goes_on_the_walls_outside() {
        let lg = read_legend(&exterior_legend(true), None, "X000", None);
        let e = lg.types.iter().find(|t| t.name == "E6A").unwrap_or_else(|| panic!("{:?}", lg.report));
        // The stucco and the rigid insulation under it go on the sheathed face (side 1), outer
        // first; the board stays inside.
        let one = side(e, LayerSide::Side1);
        assert_eq!(one.len(), 3, "{one:?} {:?} {:?}", e.assembly.as_ref().map(|a| &a.notes), lg.report);
        assert!(one[0].contains("stucco") && one[1].contains("rigid insulation") && one[2].contains("sheathing"), "{one:?}");
        assert_eq!(side(e, LayerSide::Side2), vec!["5/8\" Type X gypsum board"]);
        let a = e.assembly.as_ref().unwrap();
        assert!(a.external, "an exterior finish: an exterior wall");
        assert_eq!(a.notes.iter().filter(|n| n.contains("trade practice puts an exterior finish outside")).count(), 2, "{:?}", a.notes);
        assert!(!a.notes.iter().any(|n| n.starts_with("one face, which not read")), "{:?}", a.notes);
        // With no exterior finish, rigid insulation with no leader stays unread (it may be either
        // face).
        let lg = read_legend(&exterior_legend(false), None, "X000", None);
        let e = lg.types.iter().find(|t| t.name == "E6A").unwrap_or_else(|| panic!("{:?}", lg.report));
        let one = side(e, LayerSide::Side1);
        assert!(one.len() == 1 && one[0].contains("sheathing"), "{one:?}");
        assert!(e.assembly.as_ref().unwrap().notes.iter().any(|n| n.starts_with("one face, which not read") && n.contains("RIGID")));
    }

    #[test]
    fn each_mark_of_a_legend_family_is_a_wall_type_with_its_layers_on_the_faces_its_leaders_point_at() {
        let lg = read_legend(&legend(), None, "X000", None);
        let names: Vec<&str> = lg.types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["Q4B", "W4A", "W6A"], "{:?}", lg.report);
        let q = &lg.types[0];
        let a = q.assembly.as_ref().unwrap();
        // Board each face; the channel on the right face (side 2), under its board.
        assert_eq!(side(q, LayerSide::Side1), vec!["5/8\" Type X gypsum board"]);
        assert_eq!(side(q, LayerSide::Side2), vec!["1/2\" resilient channel", "5/8\" Type X gypsum board"]);
        assert_eq!(side(q, LayerSide::Core), vec!["3 1/2\" wood studs", "sound batt insulation"]);
        // Every layer has a thickness (the spec refuses a 0" layer: the build stopped on it), and
        // a spec holding these types builds.
        for t in &lg.types {
            assert!(t.assembly.as_ref().is_some_and(|a| a.layers.iter().all(|l| l.thickness_in > 0.0)), "{}: {:?}", t.name, t.assembly);
        }
        let sp = cadaddy_walk3d::BuildingSpec { wall_types: lg.types.clone(), ..Default::default() };
        let errors: Vec<String> = sp.check().into_iter().filter(|i| i.error).map(|i| format!("{}: {}", i.path, i.message)).collect();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!((a.fire_rating.as_deref(), a.acoustic_rating.as_deref()), (Some("1 HR"), Some("STC 52")));
        assert_eq!(a.height, Some(HeightRule::Ceiling), "B: up to the rated ceiling");
        assert!(a.to_rated_ceiling, "B's ceiling is a fire rated ceiling assembly");
        // Q6652: a rated wall to the rated ceiling is as designed, not an RFI.
        let rated: Vec<String> =
            cadaddy_walk3d::rfi::list(&sp).into_iter().filter(|r| r.kind == Some(cadaddy_walk3d::RfiKind::RatedToCeiling)).map(|r| r.about).collect();
        assert!(rated.is_empty(), "{rated:?}");
        assert!(a.notes.contains(&"side 1: HALL SIDE".to_string()) && a.notes.contains(&"tested assembly UL U999".to_string()), "{:?}", a.notes);
        assert_eq!(a.description, "TYPE Q PARTITION - SUITE SEPARATION WALL");
        // What a box has to reach through on each face.
        assert_eq!(face_depth(q, LayerSide::Side1).map(|f| f.0), Some(0.625));
        assert_eq!(face_depth(q, LayerSide::Side2).map(|f| f.0), Some(1.125));
        assert_eq!(ring_for(1.125), Some(1.25));
        assert_eq!(ring_for(0.625), Some(0.625));
        // Two layers each face; W6's left face is moisture resistant in place of its outer board.
        let (w4, w6) = (&lg.types[1], &lg.types[2]);
        assert_eq!(side(w4, LayerSide::Side1), vec!["5/8\" Type X gypsum board", "5/8\" Type X gypsum board"]);
        assert_eq!(side(w6, LayerSide::Side1), vec!["5/8\" water resistant Type X gypsum board", "5/8\" Type X gypsum board"]);
        assert_eq!(side(w6, LayerSide::Side2), side(w4, LayerSide::Side2));
        assert_eq!(side(w6, LayerSide::Core), vec!["5 1/2\" wood studs"], "2X6 is 5 1/2\"");
        assert_eq!(w4.assembly.as_ref().unwrap().height, Some(HeightRule::Deck));
        assert_eq!(face_depth(w4, LayerSide::Side2).map(|f| f.0), Some(1.25));
    }

    fn tag(mark: &str, x: f64, y: f64, source: &str) -> WallTag {
        WallTag { mark: mark.into(), at: Vec2::new(x, y), tip: None, source: source.into() }
    }

    #[test]
    fn a_plan_tag_types_its_wall_and_the_wall_carrying_on_past_a_door_but_not_a_crossing_wall() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        // Inches. A corridor wall in two pieces either side of a 3' door, a wall crossing it, and
        // a far parallel wall.
        let walls = vec![
            (v(0.0, 0.0), v(240.0, 0.0), 6.0),
            (v(276.0, 0.0), v(600.0, 0.0), 6.0),
            (v(120.0, 3.0), v(120.0, 200.0), 6.0),
            (v(0.0, 300.0), v(600.0, 300.0), 6.0),
        ];
        // The tag beside the first piece; a second tag of another mark beside the far wall.
        let tags = vec![tag("Q4B", 60.0, -18.0, "A-102"), tag("W6A", 300.0, 318.0, "A-102"), tag("W6A", 900.0, 900.0, "A-102")];
        let (marks, lost) = plan_marks(&tags, &walls, "Level 2", 12.0);
        assert_eq!(lost, 1, "the tag near no wall");
        let typed: Vec<(f64, f64, &str)> = marks.iter().map(|m| (m.a[0], m.a[1], m.wall_type.as_str())).collect();
        assert_eq!(typed, vec![(0.0, 0.0, "Q4B"), (276.0, 0.0, "Q4B"), (0.0, 300.0, "W6A")]);
        assert!(marks.iter().all(|m| m.level == "Level 2" && m.source == "A-102" && m.status() == cadaddy_walk3d::MarkStatus::Drawing));
    }

    #[test]
    fn an_untagged_wall_takes_the_type_of_the_tagged_walls_of_its_thickness_and_says_so() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        // Inches: two 7" walls tagged Q4B, one 5" wall tagged W6A; untagged: a 7" wall, a 5" one
        // and a 12" one (no tagged wall that thick, and a legend of no types: nothing to go by).
        let walls = vec![
            (v(0.0, 0.0), v(100.0, 0.0), 7.0),
            (v(0.0, 50.0), v(100.0, 50.0), 7.0),
            (v(0.0, 100.0), v(100.0, 100.0), 5.0),
            (v(0.0, 150.0), v(100.0, 150.0), 7.2),
            (v(0.0, 200.0), v(100.0, 200.0), 5.0),
            (v(0.0, 250.0), v(100.0, 250.0), 12.0),
        ];
        let tags = vec![tag("Q4B", 50.0, -10.0, "A-101"), tag("Q4B", 50.0, 40.0, "A-101"), tag("W6A", 50.0, 90.0, "A-101")];
        // (Tags reach 4': only the nearest wall each, no runs: the walls are not in line.)
        let (tagged, _) = plan_marks(&tags, &walls, "L1", 12.0);
        assert_eq!(tagged.len(), 3);
        let filled = fill_marks(&walls, &[false; 6], &tagged, &[], "L1", 12.0, "A-101", (0.25, 1.5));
        let got: Vec<(f64, &str)> = filled.marks.iter().map(|m| (m.a[1], m.wall_type.as_str())).collect();
        assert_eq!(got, vec![(150.0, "Q4B"), (200.0, "W6A")]);
        assert_eq!((filled.by_tagged, filled.untyped.clone()), (2, vec![5]), "the 12\" wall is left untyped and counted");
        assert!(
            filled
                .marks
                .iter()
                .all(|m| m.status() == cadaddy_walk3d::MarkStatus::Guess && m.guess.as_deref().is_some_and(|g| g.starts_with("no tag")))
        );
    }

    /// A made-up legend type `name` of total thickness `t` inches (studs and one board each
    /// face), exterior when `external`.
    fn legend_type(name: &str, t: f64, external: bool) -> WallType {
        let board = |side| AssemblyLayer { side, ..layer("5/8\" gyp. bd.".into(), 0.625, "board") };
        let studs = AssemblyLayer { side: LayerSide::Core, ..layer("studs".into(), t - 1.25, "framing") };
        WallType {
            name: name.into(),
            height_ft: None,
            thickness_in: t,
            from: WallFrom::Pairs,
            assembly: Some(Assembly {
                tag: name.into(),
                layers: vec![board(LayerSide::Side1), studs, board(LayerSide::Side2)],
                external,
                ..Assembly::default()
            }),
        }
    }

    /// Q6812: a wall no tag reaches is typed from the legend by its drawn thickness and its use
    /// (outline walls an exterior type), never by a name made up from its thickness, and walls no
    /// legend type fits are counted.
    #[test]
    fn untagged_walls_take_the_legend_type_of_their_drawn_thickness_and_use() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let types = vec![legend_type("PA", 4.75, false), legend_type("PB", 6.75, false), legend_type("XA", 7.25, true)];
        // Inches: a 40' x 30' box of 7 1/4" outside walls, inside it a 4 3/4" wall, a 6 7/8" wall
        // and a 7 1/4" one (an inside wall as thick as the outside's), and a 10" inside wall.
        let walls = vec![
            (v(0.0, 0.0), v(480.0, 0.0), 7.25),
            (v(480.0, 0.0), v(480.0, 360.0), 7.25),
            (v(480.0, 360.0), v(0.0, 360.0), 7.25),
            (v(0.0, 360.0), v(0.0, 0.0), 7.25),
            (v(100.0, 0.0), v(100.0, 360.0), 4.75),
            (v(200.0, 0.0), v(200.0, 360.0), 6.875),
            (v(300.0, 0.0), v(300.0, 360.0), 7.25),
            (v(400.0, 0.0), v(400.0, 360.0), 10.0),
        ];
        let outside = outline_walls(&walls);
        assert_eq!(outside, vec![true, true, true, true, false, false, false, false]);
        let filled = fill_marks(&walls, &outside, &[], &types, "L1", 12.0, "A-101", (0.25, 1.5));
        let got: Vec<(usize, &str)> = filled
            .marks
            .iter()
            .map(|m| (walls.iter().position(|w| w.0.x == m.a[0] && w.0.y == m.a[1]).unwrap_or(99), m.wall_type.as_str()))
            .collect();
        assert_eq!(got, vec![(0, "XA"), (1, "XA"), (2, "XA"), (3, "XA"), (4, "PA"), (5, "PB"), (6, "PB")]);
        // The inside 7 1/4" wall: no inside type within 1/4"; the nearest inside type (PB, 1/2" off).
        assert_eq!((filled.by_legend, filled.by_nearest, filled.untyped.clone()), (6, 1, vec![7]));
        assert!(filled.marks.iter().all(|m| types.iter().any(|t| t.name == m.wall_type)), "no type outside the legend");
        let why = filled.marks.iter().find(|m| m.a == [200.0, 0.0]).and_then(|m| m.guess.clone()).unwrap_or_default();
        assert!(why.contains("matches type PB's legend 6 3/4\""), "{why}");
    }

    /// Q6812: a tag standing off its wall on a leader types the wall the leader lands on, not the
    /// wall nearest the tag.
    #[test]
    fn a_tag_on_a_leader_types_the_wall_its_leader_lands_on() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        // Inches: two parallel walls 8' apart; the tag stands 2' off the upper one, its leader
        // running down past it to the lower one.
        let walls = vec![(v(0.0, 0.0), v(240.0, 0.0), 6.0), (v(0.0, 96.0), v(240.0, 96.0), 6.0)];
        let mut d = Drawing::default();
        // The leader in two pieces (a dogleg) from just below the tag to the lower wall's face.
        line(&mut d, (120.0, 115.0), (120.0, 60.0));
        line(&mut d, (120.0, 60.0), (110.0, 3.5));
        let leaders = Leaders::of(&d, None, &|_| true, 12.0);
        let (centre, half_w) = tag_centre(v(114.0, 118.0), 4.0, 3, 0.0);
        let tip = leaders.tip(centre, half_w, 4.0);
        assert_eq!(tip, Some(v(110.0, 3.5)));
        let tags = vec![WallTag { mark: "PB".into(), at: centre, tip, source: "A-101".into() }];
        let (marks, lost) = plan_marks(&tags, &walls, "L1", 12.0);
        assert_eq!(lost, 0);
        assert_eq!(marks.iter().map(|m| (m.a[1], m.wall_type.as_str())).collect::<Vec<_>>(), vec![(0.0, "PB")]);
        // With no leader the tag types the wall beside it.
        let tags = vec![WallTag { mark: "PB".into(), at: centre, tip: None, source: "A-101".into() }];
        let (marks, _) = plan_marks(&tags, &walls, "L1", 12.0);
        assert_eq!(marks.iter().map(|m| m.a[1]).collect::<Vec<_>>(), vec![96.0]);
    }

    #[test]
    fn a_box_takes_the_finish_of_the_face_it_is_on() {
        let lg = read_legend(&legend(), None, "X000", None);
        let (q, w4) = (&lg.types[0], &lg.types[1]);
        // Q's faces differ; side 1 is the HALL SIDE: a box in the hall is on the plain face, one
        // in the suite on the channel face.
        assert_eq!(box_face(q, "Hall 210").map(|f| f.0), Some(0.625));
        let suite = box_face(q, "Suite 214").expect("face");
        assert_eq!((suite.0, suite.2.is_none()), (1.125, true), "{}", suite.1);
        assert_eq!(ring_for(suite.0), Some(1.25));
        // Faces alike: no side needed.
        assert_eq!(box_face(w4, "anything").map(|f| (f.0, f.2.is_none())), Some((1.25, true)));
        // Faces differ and nothing names one: the deeper, and a note to check.
        let mut unnamed = q.clone();
        if let Some(a) = unnamed.assembly.as_mut() {
            a.notes.retain(|n| !n.starts_with("side 1:"));
        }
        let f = box_face(&unnamed, "Suite 214").expect("face");
        assert_eq!(f.0, 1.125);
        assert!(f.2.is_some_and(|n| n.contains("check which face")));
    }

    /// Two made-up partition details side by side (the second's callouts inside the first's
    /// reach), their callouts stacked one under another each on its own leader, and their
    /// schedule rows on one line: P (board each side, wood studs, batt) and M (masonry, board on
    /// furring on one face). `framed`: each detail in its frame, the second written first.
    fn side_by_side(framed: bool) -> Drawing {
        let mut d = Drawing::default();
        let h = 2.0;
        let p = |d: &mut Drawing| {
            text(d, "5/8\" TYPE-X GYP. BD. EACH SIDE", 130.0, 200.0, h);
            line(d, (129.0, 201.0), (99.0, 190.0));
            line(d, (129.0, 201.0), (108.0, 190.0));
            text(d, "WOOD STUDS PER STRUCTURAL", 130.0, 197.0, h);
            line(d, (129.0, 198.0), (103.0, 185.0));
            text(d, "SOUND BATT", 130.0, 194.0, h);
            line(d, (129.0, 195.0), (104.0, 180.0));
            text(d, "TYPE P PARTITION", 90.0, 128.0, 3.0);
            text(d, "P6A", 92.0, 118.0, h);
            text(d, "5 1/2\"", 102.0, 118.0, h);
            text(d, "1 HOUR", 115.0, 118.0, h);
        };
        let m = |d: &mut Drawing| {
            text(d, "CMU 7 5/8\"", 240.0, 200.0, h);
            line(d, (239.0, 201.0), (205.0, 190.0));
            text(d, "5/8\" GYP ON 7/8\" FURRING", 240.0, 197.0, h);
            line(d, (239.0, 198.0), (214.0, 185.0));
            text(d, "TYPE M PARTITION", 200.0, 128.0, 3.0);
            text(d, "M8A", 202.0, 118.0, h);
            text(d, "7 5/8\"", 212.0, 118.0, h);
            text(d, "2 HOUR", 225.0, 118.0, h);
        };
        if framed {
            m(&mut d);
            p(&mut d);
            for (x0, x1) in [(80.0, 185.0), (190.0, 300.0)] {
                for (p, q) in [((x0, 110.0), (x1, 110.0)), ((x1, 110.0), (x1, 215.0)), ((x1, 215.0), (x0, 215.0)), ((x0, 215.0), (x0, 110.0))] {
                    line(&mut d, p, q);
                }
            }
        } else {
            p(&mut d);
            m(&mut d);
        }
        d
    }

    #[test]
    fn side_by_side_details_each_give_their_own_layers_studs_and_rating() {
        for framed in [false, true] {
            let lg = read_legend(&side_by_side(framed), None, "X000", None);
            let get = |n: &str| lg.types.iter().find(|t| t.name == n).unwrap_or_else(|| panic!("{n}: {:?}", lg.report));
            let (p6, m8) = (get("P6A"), get("M8A"));
            let (aa, la) = (p6.assembly.as_ref().unwrap(), m8.assembly.as_ref().unwrap());
            assert_eq!(side(p6, LayerSide::Core), vec!["5 1/2\" wood studs", "sound batt insulation"], "framed {framed}");
            assert_eq!(side(p6, LayerSide::Side1), vec!["5/8\" Type X gypsum board"], "framed {framed}");
            assert_eq!(side(p6, LayerSide::Side2), vec!["5/8\" Type X gypsum board"], "framed {framed}");
            assert_eq!(aa.fire_rating.as_deref(), Some("1 HR"), "P's rating is its own row's (framed {framed})");
            assert_eq!(p6.thickness_in, 6.75, "framed {framed}");
            assert_eq!(side(m8, LayerSide::Core), vec!["7 5/8\" concrete masonry units"], "no studs in a masonry type (framed {framed})");
            assert!(side(m8, LayerSide::Side1).is_empty(), "framed {framed}: {:?}", side(m8, LayerSide::Side1));
            assert_eq!(side(m8, LayerSide::Side2), vec!["7/8\" furring channel", "5/8\" gypsum board"], "framed {framed}");
            assert_eq!(la.fire_rating.as_deref(), Some("2 HR"), "framed {framed}");
            assert_eq!(m8.thickness_in, 9.125, "framed {framed}");
        }
    }

    /// A made-up detail whose stud callout names no material, and a structural notes sheet off to
    /// the side that names the walls' studs.
    fn unnamed_studs(note: &str) -> Drawing {
        let mut d = Drawing::default();
        let h = 2.0;
        text(&mut d, "5/8\" GYP. BD. EACH SIDE", 130.0, 200.0, h);
        line(&mut d, (129.0, 201.0), (99.0, 190.0));
        line(&mut d, (129.0, 201.0), (108.0, 190.0));
        text(&mut d, "STUDS PER STRUCTURAL", 130.0, 197.0, h);
        line(&mut d, (129.0, 198.0), (103.0, 185.0));
        text(&mut d, "TYPE K PARTITION", 90.0, 128.0, 3.0);
        text(&mut d, "K6A", 92.0, 118.0, h);
        text(&mut d, "-", 102.0, 118.0, h);
        text(&mut d, "1 HOUR", 115.0, 118.0, h);
        // The structural sheet: a heading and its note under it, and a joist note (no walls).
        text(&mut d, "FRAMING NOTES", 1000.0, 200.0, h);
        text(&mut d, "2X10 FLOOR JOISTS @ 16\" O.C.", 1000.0, 190.0, h);
        text(&mut d, "STUD WALLS:", 1000.0, 180.0, h);
        text(&mut d, note, 1000.0, 177.0, h);
        d
    }

    #[test]
    fn studs_the_detail_names_no_material_for_take_the_framing_notes_else_a_marked_default() {
        let notes = [([900.0, 100.0, 1200.0, 300.0], "S000".to_string())];
        let d = unnamed_studs("2X6 @ 16\" O.C. U.N.O.");
        let f = framing_note(&d, &notes).expect("the stud wall note");
        assert!(f.wood && f.lumber_in == Some(5.5) && f.source.contains("S000"), "{f:?}");
        let lg = read_legend(&d, Some([0.0, 0.0, 500.0, 300.0]), "X000", Some(&f));
        let k = &lg.types[0];
        assert_eq!(side(k, LayerSide::Core), vec!["5 1/2\" wood studs"], "the note's 2X6 (the schedule gives no depth)");
        assert!(k.assembly.as_ref().unwrap().notes.iter().any(|n| n.contains("structural framing notes") && n.contains("S000")));
        // Steel in the notes: metal studs; nothing names it: the default, marked a default.
        let steel = unnamed_studs("3 5/8\" 20 GA METAL STUDS @ 16\" O.C.");
        let f = framing_note(&steel, &notes).expect("the steel note");
        assert!(!f.wood);
        assert_eq!(framing_note(&steel, &[]), None);
        let lg = read_legend(&steel, Some([0.0, 0.0, 500.0, 300.0]), "X000", None);
        let k = &lg.types[0];
        assert_eq!(side(k, LayerSide::Core), vec!["3 1/2\" metal studs (material not given) (depth not given)"]);
        assert!(
            k.assembly.as_ref().unwrap().notes.iter().any(|n| n.contains("metal studs assumed") && n.contains("company default")),
            "{:?}",
            k.assembly
        );
        // The command reads the notes regions it is given.
        let mut s = Session::new();
        s.execute("new", &json!({})).expect("new");
        *s.doc_mut().unwrap() = unnamed_studs("WOOD STUDS SPF NO. 2");
        let out =
            s.execute("walls.legend", &json!({"region": [0, 0, 500, 300], "framing_notes": [[900, 100, 1200, 300]], "apply": true})).expect("legend");
        let mat = out["types"][0]["layers"].as_array().unwrap().iter().find(|l| l["side"] == "core").unwrap()["material"].clone();
        assert_eq!(mat, json!("3 1/2\" wood studs (depth not given)"), "{out}");
        assert!(s.execute("walls.legend", &json!({"framing_notes": [[0, 0, 5]]})).is_err());
        assert!(s.execute("walls.legend", &json!({"framing_notes": "S"})).is_err());
    }

    #[test]
    fn a_line_under_a_callout_runs_on_unless_it_is_a_layer_of_its_own() {
        assert!(starts_callout("5/8\" TYPE-X GYP. BD. EACH SIDE", "WOOD STUDS PER STRUCTURAL"));
        assert!(starts_callout("CMU 7 5/8\"", "5/8\" GYP ON 7/8\" FURRING"));
        assert!(starts_callout("2X6 WOOD STUDS", "SOUND BATT"));
        // Run-on words, and the channels a board is on.
        assert!(!starts_callout("(2) LAYERS 5/8\" TYPE-X", "GYP. BD. EACH SIDE"));
        assert!(!starts_callout("5/8\" TYPE-X GYP. BD.", "ON 7/8\" FURRING CHANNELS"));
        assert!(!starts_callout("WOOD STUDS", "@ 16\" O.C."));
        assert_eq!(material_named("STUDS PER STRUCTURAL"), None);
        assert_eq!(material_named("3 5/8\" 20 GA STUDS"), Some(false));
        assert_eq!(material_named("2X4 STUDS"), Some(true));
    }

    #[test]
    fn marks_titles_and_head_keys_are_read_and_notes_are_not() {
        assert_eq!(mark_parts("B6A"), Some(('B', 'A')));
        assert_eq!(mark_parts("L8A"), Some(('L', 'A')));
        assert_eq!(mark_parts("A111"), None);
        assert_eq!(mark_parts("U341"), None);
        assert_eq!(family_title("TYPE M PARTITION"), Some('M'));
        assert_eq!(family_title("PARTITION TYPE LEGEND"), None);
        assert_eq!(head_key("C - PARTITION TO EXTEND 6\" ABOVE SUSPENDED CEILING").map(|k| k.0), Some('C'));
        assert_eq!(head_rule("PARTITION TO EXTEND 6\" ABOVE SUSPENDED CEILING"), Some((HeightRule::AboveCeiling, 6.0)));
        assert_eq!(head_rule("PARTIAL HEIGHT PARTITION REF. ELEVATION"), None);
        assert!(head_to_rated_ceiling("PARTITION TO EXTEND TO UNDERSIDE OF FIRE RATED CEILING ASSEMBLY"));
        assert!(!head_to_rated_ceiling("PARTITION TO EXTEND 6\" ABOVE SUSPENDED CEILING"));
        assert!(!head_to_rated_ceiling("RATED PARTITION TO EXTEND TO UNDERSIDE OF DECK"), "a rated wall to the deck");
        assert!(!head_to_rated_ceiling("RATED PARTITION TO EXTEND TO THE CEILING"), "the wall is rated, not the ceiling");
        assert_eq!(inches_in("3 1/2\" & 5 1/2\""), vec![3.5, 5.5]);
        assert_eq!(inches_in("5/8\" TYPE-X GYP. BD. ON 7/8\" FURRING CHANNELS 16\" O.C."), vec![0.625, 0.875, 16.0]);
        assert_eq!(says("ACOUSTICAL SEALANT @ EACH SIDE - ON TOP & BOTTOM OF WALL"), None);
        assert!(
            matches!(says("5/8\" TYPE-X GYP. BD. ON 7/8\" FURRING CHANNELS 16\" O.C."), Some(Says::Face { ref layers, both: false, .. }) if layers.len() == 2)
        );
        assert_eq!(frac(1.125), "1 1/8\"");
    }
}
