//! Girder bearings on stud walls (Q6754): where a girder truss bears on a stud wall, the wall's
//! stud layout stands a stud pack under the bearing, centred on it, in place of the layout studs
//! there; continued down through the walls under it to the next support when the documents say
//! so, else flagged for the engineer.
//!
//! How many studs, in order of authority:
//! - the documents: the structural bearing detail (`GIRDER TRUSS BEARING ... (3) 2X STUD PACK`,
//!   read off the structural sheets by the job, or a note in a specification section or a truss
//!   submittal: the trades' fact `framing.girder_bearing_studs`), or a project rule;
//! - the girder's own truss design: the bearing width it needs (`REQ'D BEARING 4.5"`, a stud a
//!   stud's thickness) and its reaction against the plate's bearing strength (rule data `Fc⊥`);
//!   a design that needs more than the detail gives corrects it, the detail's count kept beside;
//! - else trade practice (rule data): a stud under each ply of the girder, at least the rule's
//!   minimum, inferred and flagged for the engineer.
//!
//! The words a detail is read by are rule data (`wordrules.json` `girder_bearing.*`).

use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_mepfix::wordrules;

/// Most texts per sheet and sheets looked at for the detail, and girders and packs kept.
const MAX_TEXTS: usize = 50_000;
const MAX_SHEETS: usize = 64;
const MAX_GIRDERS: usize = 20_000;
const MAX_STOREYS: usize = 60;
/// A detail's callouts are within this many title heights of its title.
const DETAIL_REACH_H: f64 = 40.0;

// ─── Reading the detail ─────────────────────────────────────────────────────

/// A girder bearing detail as the documents give it: the studs in the pack, whether it continues
/// down to the foundation, the words it was read from and the sheet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Detail {
    pub studs: u32,
    pub continuous: bool,
    pub quote: String,
    pub sheet: String,
}

fn up(t: &str) -> String {
    format!(" {} ", t.trim().to_ascii_uppercase().replace(['’', '′'], "'").replace(['”', '″'], "\""))
}

fn has_any(u: &str, words: &[&str]) -> bool {
    words.iter().any(|w| u.contains(w))
}

/// The studs a callout's words put in a pack (`(3) 2X6 STUD PACK`, `3-2X STUDS`, `TRIPLE STUD`),
/// none when it names no stud pack (or names a header's jacks).
pub(crate) fn pack_count(text: &str) -> Option<u32> {
    let u = up(text);
    if !has_any(&u, wordrules::words("girder_bearing.pack_words")) || has_any(&u, wordrules::words("girder_bearing.not_words")) {
        return None;
    }
    let chars: Vec<char> = u.chars().take(400).collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars.get(i).copied().unwrap_or(' ');
        let before = if i == 0 { ' ' } else { chars.get(i - 1).copied().unwrap_or(' ') };
        if c.is_ascii_digit() && !before.is_ascii_alphanumeric() && before != '/' && before != '.' {
            let mut j = i;
            let mut n = 0u32;
            while let Some(d) = chars.get(j).and_then(|c| c.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(d);
                j += 1;
            }
            // `(3)`, `3-`, `3 ` then a stud (`2X6`, `STUD`, `PLY`).
            let rest: String = chars.iter().skip(j).take(16).collect();
            let rest = rest.trim_start_matches([')', ' ', '-']);
            let next_is_stud = rest.starts_with("2X") || rest.starts_with("STUD") || rest.starts_with("PLY");
            let after_digit = chars.get(j).is_some_and(|c| *c == ')' || *c == ' ' || *c == '-');
            if next_is_stud && after_digit && (1..=12).contains(&n) {
                return Some(n);
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    // A count in words (`TRIPLE STUD`).
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    wordrules::first_rule("girder_bearing.count_words", |w| words.contains(&w)).and_then(|r| r.value.parse().ok())
}

/// Whether a callout says the pack continues down (`CONT. TO FOUNDATION`).
fn continues(u: &str) -> bool {
    has_any(u, wordrules::words("girder_bearing.continuous_words"))
}

/// The girder bearing detail the structural sheets give, if any: a note naming a girder and its
/// stud pack in one text, or a detail titled for a girder's bearing (`TYPICAL GIRDER TRUSS
/// BEARING`) with its stud pack callout drawn over or beside the title. Several: the largest
/// pack (the conservative one).
pub(crate) fn detail_of(sheets: &[(String, Vec<TextItem>)]) -> Option<Detail> {
    let mut best: Option<Detail> = None;
    let mut keep = |d: Detail| {
        if best.as_ref().is_none_or(|b| d.studs > b.studs || (d.studs == b.studs && d.continuous && !b.continuous)) {
            best = Some(d);
        }
    };
    for (sheet, texts) in sheets.iter().take(MAX_SHEETS) {
        let texts: Vec<&TextItem> = texts.iter().take(MAX_TEXTS).collect();
        for t in &texts {
            let u = up(&t.value);
            if !has_any(&u, wordrules::words("girder_bearing.subject_words")) {
                continue;
            }
            // A note: the girder and its pack in one text.
            if let Some(n) = pack_count(&t.value) {
                keep(Detail { studs: n, continuous: continues(&u), quote: t.value.trim().chars().take(160).collect(), sheet: sheet.clone() });
                continue;
            }
            // A detail's title: its callouts over and beside it.
            if !has_any(&u, wordrules::words("girder_bearing.title_words")) {
                continue;
            }
            let h = t.height.max(1e-9);
            let reach = DETAIL_REACH_H * h;
            let near: Vec<&&TextItem> = texts
                .iter()
                .filter(|c| !std::ptr::eq(**c, *t))
                .filter(|c| (c.at.x - t.at.x).abs() <= reach && c.at.y >= t.at.y - 2.0 * h && c.at.y <= t.at.y + reach)
                .collect();
            let pack =
                near.iter().filter_map(|c| pack_count(&c.value).map(|n| (n, c))).min_by(|a, b| a.1.at.dist(t.at).total_cmp(&b.1.at.dist(t.at)));
            if let Some((n, c)) = pack {
                // It continues down when its callout says so, or another callout of the detail
                // says the pack (or the blocking under it) does.
                let cont = continues(&up(&c.value))
                    || near.iter().any(|o| {
                        let ou = up(&o.value);
                        continues(&ou) && has_any(&ou, wordrules::words("girder_bearing.pack_words"))
                    });
                keep(Detail {
                    studs: n,
                    continuous: cont,
                    quote: format!("{}: {}", t.value.trim(), c.value.trim()).chars().take(160).collect(),
                    sheet: sheet.clone(),
                });
            }
        }
    }
    best
}

/// The facts a detail gives the trades' layout: the pack's studs, and whether it continues down
/// (only when it says so: a detail silent on it leaves it to the engineer).
pub(crate) fn detail_facts(d: &Detail) -> Vec<Fact> {
    let src = format!("sheet {}", d.sheet.chars().take(40).collect::<String>());
    let mut out = vec![Fact::new("framing.girder_bearing_studs", format!("({}) stud pack", d.studs), Some(f64::from(d.studs)), &src, &d.quote)];
    if d.continuous {
        out.push(Fact::new("framing.girder_pack_continuous", "continues down to the foundation", Some(1.0), &src, &d.quote));
    }
    out
}

/// Keep a detail's facts in the spec beside the trades' documents' (a later reading of the same
/// key replaces it).
pub(crate) fn store_detail(sp: &mut BuildingSpec, d: &Detail) {
    let read = docs::Read { facts: detail_facts(d), ..docs::Read::default() };
    docs::store(sp, &read, false);
}

/// A specification section's or submittal's lines that give a girder's stud pack (`PROVIDE (3)
/// 2X STUD PACK UNDER EACH GIRDER TRUSS BEARING`), as facts.
pub(super) fn line_facts(lines: &[(usize, &str)], src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    for (at, l) in lines.iter().take(400_000) {
        let u = up(l);
        if !has_any(&u, wordrules::words("girder_bearing.subject_words")) {
            continue;
        }
        let Some(n) = pack_count(l) else { continue };
        if out.iter().any(|f| f.key == "framing.girder_bearing_studs" && f.number.is_some_and(|v| v >= f64::from(n))) {
            continue;
        }
        out.retain(|f| f.key != "framing.girder_bearing_studs");
        out.push(Fact::new("framing.girder_bearing_studs", format!("({n}) stud pack"), Some(f64::from(n)), &src(*at), l));
        if continues(&u) && !out.iter().any(|f| f.key == "framing.girder_pack_continuous") {
            out.push(Fact::new("framing.girder_pack_continuous", "continues down to the foundation", Some(1.0), &src(*at), l));
        }
    }
}

// ─── The packs ───────────────────────────────────────────────────────────────

/// A stud pack a wall's layout stands under a girder's bearing: the plan point it is centred
/// on, its studs, what it carries and why so many (the source, and the rule when inferred).
#[derive(Clone, Debug)]
pub(super) struct Pack {
    pub at: Vec2,
    pub studs: usize,
    pub carries: String,
    pub why: String,
    pub source: Source,
    pub inferred: Option<String>,
    /// The detail's count where the girder's design needs more (the design's is laid).
    pub detail_studs: Option<usize>,
    /// Continued down from the wall over it (its level).
    pub from_above: Option<String>,
}

/// A girder the roof build made: its mark and plies, its ends, its bottom, and what its design
/// says it needs at a bearing.
struct Girder {
    level: String,
    mark: String,
    ply: u32,
    a: Vec2,
    b: Vec2,
    z0: f64,
    bearing_in: Option<f64>,
    reaction_lb: Option<f64>,
    basis: String,
}

/// The roof's girders: the framing members tagged a girder truss, or of two plies or more.
fn girders(d: &Drawing) -> Vec<Girder> {
    let tag = |e: &cadaddy_doc::Entity, k: &str| super::super::bimlook::made_tag(e, k).map(str::to_string);
    let num = |e: &cadaddy_doc::Entity, k: &str| tag(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
    d.model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some(super::super::exterior::ROOF_MEMBER))
        .filter_map(|e| {
            let ply = num(e, "ply").map_or(1, |v| v.round().clamp(1.0, 8.0) as u32);
            let girder = tag(e, "truss_type").is_some_and(|k| k.eq_ignore_ascii_case("girder"));
            if !(girder || ply >= 2) {
                return None;
            }
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let b = super::floors::member_block(m)?;
            let z0 = m.vertices.iter().map(|v| v.z).filter(|z| z.is_finite()).fold(f64::INFINITY, f64::min);
            if !z0.is_finite() {
                return None;
            }
            Some(Girder {
                level: super::super::bspec::made_level(e).unwrap_or_default(),
                mark: tag(e, "mark").unwrap_or_default().chars().take(24).collect(),
                ply,
                a: b.a,
                b: b.b,
                z0,
                bearing_in: num(e, "bearing_in"),
                reaction_lb: num(e, "reaction_lb"),
                basis: tag(e, super::super::exterior::DRAWN_ON).unwrap_or_default().chars().take(200).collect(),
            })
        })
        .take(MAX_GIRDERS)
        .collect()
}

/// A wall's framing as a pack needs it: whether it is studded, the stud's thickness and depth
/// (inches); none when its type has no framing layer (masonry, concrete) or none is known.
fn framing_of(w: &super::walls::Wall, sp: &BuildingSpec, r: &Rules) -> Option<(f64, f64)> {
    let wt = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type))?;
    let asm = wt.assembly.as_ref()?;
    let layer =
        asm.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS).find(|l| l.category.trim().eq_ignore_ascii_case("framing") && !l.in_cavity)?;
    let wood = super::walls::is_wood(r, &layer.material);
    let f = if wood { r.num("framing.wood_thickness_in", 1.5) } else { r.num("framing.steel_flange_in", 1.25) };
    Some((f.max(0.5), super::walls::layer_depth(layer).max(1.5)))
}

/// The wall a point bears on at `z` (a girder's end over the wall's top): the nearest across it
/// within the wall's half thickness and the rule's reach, its top at or a little under `z`. `p`
/// is in the stacked building's plan; each level's walls are moved onto it by `shift`.
#[allow(clippy::too_many_arguments)]
fn wall_at(
    walls: &[super::walls::Wall],
    shift: &dyn Fn(&str) -> Vec2,
    p: Vec2,
    z_lo: f64,
    z_hi: f64,
    reach: f64,
    skip_level: Option<&str>,
) -> Option<usize> {
    walls
        .iter()
        .enumerate()
        .filter(|(_, w)| w.zt >= z_lo && w.zt <= z_hi && skip_level.is_none_or(|l| !w.level.eq_ignore_ascii_case(l)))
        .filter_map(|(i, w)| {
            let o = w.o + shift(&w.level);
            let s = (p - o).dot(w.u);
            let off = (p - o).dot(w.n).abs();
            (s >= w.s0 - w.t / 2.0 && s <= w.s1 + w.t / 2.0 && off <= w.t / 2.0 + reach).then_some((i, off, w.zt))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
        .map(|(i, _, _)| i)
}

/// Each wall's stud packs (by the walls' order), with the notes and what is left for the engineer.
pub(super) fn packs(d: &Drawing, sp: &BuildingSpec, r: &Rules, upf: f64, walls: &[super::walls::Wall], batch: &mut Batch) -> Vec<Vec<Pack>> {
    let mut out: Vec<Vec<Pack>> = vec![Vec::new(); walls.len()];
    let gs = girders(d);
    if gs.is_empty() || walls.is_empty() {
        return out;
    }
    let reach = r.num("framing.girder_bearing_reach_in", 12.0).clamp(0.0, 48.0) / 12.0 * upf;
    let drop = r.num("framing.girder_load_drop_ft", 3.0).clamp(0.0, 10.0) * upf;
    let min_studs = r.num("framing.girder_bearing_min_studs", 2.0).round().clamp(1.0, 8.0) as usize;
    let fc = r.num("framing.stud_fc_perp_psi", 425.0).max(1.0);
    let documented = (r.origin("framing.girder_bearing_studs").is_some() && r.num("framing.girder_bearing_studs", 0.0) >= 1.0)
        .then(|| (r.num("framing.girder_bearing_studs", 0.0).round().clamp(1.0, 8.0) as usize, r.source("framing.girder_bearing_studs")));
    let continuous = r.num("framing.girder_pack_continuous", -1.0);
    let lowest = walls.iter().map(|w| w.zf).fold(f64::INFINITY, f64::min);
    // The trades are laid out before the build stacks the levels: each level's plan moved onto
    // the lowest's by the stack's own moves (the roof centred over the storey under it).
    let offsets = super::super::bspec::stack_offsets(d, sp);
    let shift = |level: &str| offsets.iter().find(|(n, _)| n.eq_ignore_ascii_case(level)).map_or(Vec2::ZERO, |(_, o)| *o);
    let (mut bearings, mut on_studs, mut not_studs, mut stops, mut unsupported, mut corrected) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut inferred_n = 0usize;
    for g in &gs {
        let gs_shift = shift(&g.level);
        for p in [g.a + gs_shift, g.b + gs_shift] {
            // Its bearing: a wall whose top is at the girder's bottom (within 2'), else none (it
            // hangs on another girder).
            let Some(wi) = wall_at(walls, &shift, p, g.z0 - 2.0 * upf, g.z0 + 0.5 * upf, reach, None) else { continue };
            bearings += 1;
            let Some(w) = walls.get(wi) else { continue };
            let Some((f_in, depth_in)) = framing_of(w, sp, r) else {
                not_studs += 1;
                continue;
            };
            on_studs += 1;
            let carries = format!("girder truss {}({} ply)", if g.mark.is_empty() { String::new() } else { format!("{} ", g.mark) }, g.ply);
            // What the girder's design needs: its bearing width, its reaction on the plate.
            let by_width = g.bearing_in.map(|b| (b / f_in - 1e-6).ceil().max(1.0) as usize);
            let by_reaction = g.reaction_lb.map(|rl| (rl / (fc * depth_in * f_in) - 1e-6).ceil().max(1.0) as usize);
            let design = by_width.into_iter().chain(by_reaction).max().map(|n| n.clamp(1, 8));
            let design_why = || {
                let mut v = Vec::new();
                if let Some(b) = g.bearing_in {
                    v.push(format!("bearing width {}\"", num_text(b)));
                }
                if let Some(rl) = g.reaction_lb {
                    v.push(format!("reaction {} lb on {} psi ({})", rl.round(), num_text(fc), r.source_text("framing.stud_fc_perp_psi")));
                }
                format!("{} truss design: {}", g.mark, v.join(", "))
            };
            let design_src =
                Source::from_doc(SourceKind::Submittal, &if g.basis.is_empty() { design_why() } else { format!("{}; {}", g.basis, design_why()) });
            let (studs, why, source, inferred, detail_studs) = match (&documented, design) {
                (Some((dn, _)), Some(gn)) if gn > *dn => {
                    corrected += 1;
                    (gn, format!("{}: more than the bearing detail's ({dn}), the design's laid", design_why()), design_src, None, Some(*dn))
                }
                (Some((dn, src)), _) => {
                    (*dn, format!("bearing detail: ({dn}) stud pack ({})", r.source_text("framing.girder_bearing_studs")), src.clone(), None, None)
                }
                (None, Some(gn)) => (gn, design_why(), design_src, None, None),
                (None, None) => {
                    inferred_n += 1;
                    let n = (g.ply as usize).max(min_studs).clamp(1, 8);
                    let rule =
                        format!("{}: a stud under each ply of the girder, at least {min_studs}", r.source_text("framing.girder_bearing_min_studs"));
                    (n, rule.clone(), r.source("framing.girder_bearing_min_studs"), Some(rule), None)
                }
            };
            let pack = Pack { at: p - shift(&w.level), studs, carries, why, source, inferred, detail_studs, from_above: None };
            // Down through the walls under it to the next support, when the documents say so.
            let mut cur = wi;
            let on_ground = |w: &super::walls::Wall| w.zf <= lowest + upf;
            if continuous >= 0.5 {
                for _ in 0..MAX_STOREYS {
                    let Some(w) = walls.get(cur) else { break };
                    if on_ground(w) {
                        break;
                    }
                    let Some(below) = wall_at(walls, &shift, p, w.zf - drop, w.zf + 0.25 * upf, 3.0 / 12.0 * upf, Some(&w.level)) else {
                        unsupported += 1;
                        break;
                    };
                    if let (Some(v), Some(b)) = (out.get_mut(below), walls.get(below)) {
                        v.push(Pack { at: p - shift(&b.level), from_above: Some(w.level.clone()), ..pack.clone() });
                    }
                    cur = below;
                }
            } else if continuous < 0.0 && !on_ground(w) {
                stops += 1;
            }
            if let Some(v) = out.get_mut(wi) {
                v.push(pack);
            }
        }
    }
    if bearings > 0 {
        let how = match &documented {
            Some((n, _)) => format!("({n}) studs by the bearing detail ({})", r.source_text("framing.girder_bearing_studs")),
            None => "studs by each girder's design, else a stud under each ply".to_string(),
        };
        batch.notes.push(format!(
            "girder truss bearings: {bearings} on walls, {on_studs} on stud walls, each with a stud pack centred under it ({how}){}",
            if corrected > 0 {
                format!("; {corrected} packs the girder's design needs larger than the detail's, laid as the design")
            } else {
                String::new()
            }
        ));
    }
    if not_studs > 0 {
        batch.notes.push(format!("girder truss bearings on walls with no stud framing (masonry, concrete or untyped): {not_studs}, no stud pack"));
    }
    if inferred_n > 0 {
        batch.missing.insert(
            "girder bearing detail".into(),
            format!(
                "{inferred_n} girder truss bearings on stud walls: the documents give no bearing detail and the girder's design no bearing width or reaction; packs laid by trade practice (a stud under each ply), for the engineer to confirm"
            ),
        );
    }
    if stops > 0 {
        batch.missing.insert(
            "girder point loads below".into(),
            format!(
                "{stops} girder truss bearings on walls over another storey: the documents don't say whether the stud pack continues down to the foundation; the pack is laid in the bearing wall only, for the engineer"
            ),
        );
    }
    if unsupported > 0 {
        batch.missing.insert(
            "girder packs with no wall under".into(),
            format!("{unsupported} girder stud packs continued down have no wall under them on the storey below: the point load needs a post or beam there, for the engineer"),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    #[test]
    fn a_pack_callout_reads_its_studs() {
        assert_eq!(pack_count("(3) 2X6 STUD PACK"), Some(3));
        assert_eq!(pack_count("(3)2x stud pack"), Some(3));
        assert_eq!(pack_count("3-2X6 STUDS UNDER GIRDER"), Some(3));
        assert_eq!(pack_count("4 STUDS MIN."), Some(4));
        assert_eq!(pack_count("TRIPLE STUD AT BEARING"), Some(3));
        // A stud's size is no count; a header's jacks are no pack.
        assert_eq!(pack_count("2X6 STUD PACK"), None);
        assert_eq!(pack_count("(2) 2X10 HEADER W/ (2) JACK STUDS"), None);
        assert_eq!(pack_count("HURRICANE TIE AT 1.5 EACH END"), None);
    }

    #[test]
    fn a_girder_bearing_detail_reads_from_a_note_or_a_titled_detail() {
        // A general note: the girder and its pack in one text.
        let note = vec![("S-001".to_string(), vec![text("12. PROVIDE (3) 2X STUD PACK UNDER EACH GIRDER TRUSS BEARING.", 1.0, 20.0, 0.1)])];
        let d = detail_of(&note).expect("the note");
        assert_eq!((d.studs, d.continuous, d.sheet.as_str()), (3, false, "S-001"));
        // A detail: its title under it, the callouts over it; another detail beside it is not its.
        let sheet = vec![(
            "S-501".to_string(),
            vec![
                text("TYPICAL GIRDER TRUSS BEARING", 2.0, 1.0, 0.125),
                text("GIRDER TRUSS PER MFR.", 2.2, 3.0, 0.09),
                text("(4) 2X6 STUD PACK, CONT. TO FOUNDATION", 2.4, 2.4, 0.09),
                text("DBL TOP PLATE", 2.6, 2.7, 0.09),
                text("TYPICAL HEADER DETAIL", 12.0, 1.0, 0.125),
                text("(2) 2X10 W/ (2) JACK STUDS", 12.1, 2.0, 0.09),
            ],
        )];
        let d = detail_of(&sheet).expect("the detail");
        assert_eq!((d.studs, d.continuous), (4, true), "{d:?}");
        assert!(d.quote.starts_with("TYPICAL GIRDER TRUSS BEARING"), "{d:?}");
        // No girder words: none.
        let none = vec![("S-502".to_string(), vec![text("TYPICAL WALL SECTION", 1.0, 1.0, 0.1), text("(3) 2X6 STUD PACK", 1.0, 2.0, 0.1)])];
        assert_eq!(detail_of(&none), None);
        // Its facts: the studs, and continuous only when it says so.
        let f = detail_facts(&Detail { studs: 3, continuous: false, quote: "q".into(), sheet: "S-1".into() });
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].key.as_str(), f[0].number), ("framing.girder_bearing_studs", Some(3.0)));
        assert_eq!(docs::rule_path("framing.girder_bearing_studs"), Some("framing.girder_bearing_studs"));
        assert_eq!(docs::rule_path("framing.girder_pack_continuous"), Some("framing.girder_pack_continuous"));
    }

    #[test]
    fn a_spec_sections_girder_line_is_a_fact() {
        let lines = [(0usize, "3.4 FRAMING"), (12, "B. GIRDER TRUSSES SHALL BEAR ON (3) 2X STUDS MINIMUM, CONTINUOUS TO FOUNDATION.")];
        let mut out = Vec::new();
        line_facts(&lines, &|_| "specification 06 10 00 p.3".to_string(), &mut out);
        assert_eq!(out.iter().find(|f| f.key == "framing.girder_bearing_studs").and_then(|f| f.number), Some(3.0), "{out:?}");
        assert!(out.iter().any(|f| f.key == "framing.girder_pack_continuous"), "{out:?}");
    }
}
