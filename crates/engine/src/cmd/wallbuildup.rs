//! The build-up of a wall type no legend lists (Q6712). A set with no wall type legend (or one
//! whose legend leaves a drawn thickness out) has its walls typed by their drawn thickness alone
//! (`7 5/8" walls`): no layers, so the takeoff boarded both faces with gypsum board even on a
//! block building or one whose finish schedule puts plywood and FRP on the walls. The field still
//! builds those walls, from what the rest of the documents say:
//!
//! - **The structural system the set prints.** A note naming block walls of a nominal width
//!   (`8" CMU WALLS`) makes a type drawn at that unit's actual width (nominal less the
//!   mortar joint: 7 5/8") a concrete masonry wall: block, no studs and no board.
//! - **The finish schedule.** Where the scheduled wall finishes (the rooms' rows, else the
//!   finish legend's wall finishes for the whole building) name a panel substrate (`1/2" CDX`)
//!   and no gypsum board, a framed type's faces are that substrate, with the panel finish they
//!   name over it (FRP), on studs.
//!
//! Board stays only where a type or a finish says board; a type the documents say nothing more
//! about keeps no layers (the takeoff's stud-and-board default). Every build-up made here is
//! marked derived ([`DERIVED`] in its `source`, with the basis and the usual alternative in its
//! notes), so it never passes for a legend's. The words, the joint and the fit are rule data
//! (`masonry.*`, `finishes.wall_*` in tradeatoms.json).

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{Assembly, AssemblyLayer, BuildingSpec, LayerSide};

use super::tradeatoms::Rules;
use super::walltypes::{frac, inches_in};

/// A derived build-up's `source` starts with this (the basis follows).
pub(crate) const DERIVED: &str = "derived: ";
/// Texts looked at for masonry notes, at most (hostile files).
const MAX_TEXTS: usize = 200_000;
/// Masonry notes kept, at most.
const MAX_NOTES: usize = 64;
/// A note is at most this many characters (a paragraph of a spec is no wall note).
const MAX_NOTE_CHARS: usize = 120;
/// Wall types looked at, at most.
const MAX_TYPES: usize = 512;
/// Scheduled wall finishes looked at, at most.
const MAX_FINISHES: usize = 2_000;

/// Whether a build-up was derived here (not read off a legend).
pub(crate) fn is_derived(a: &Assembly) -> bool {
    a.source.starts_with(DERIVED)
}

/// A note naming block walls of a nominal width.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MasonryNote {
    /// The unit's nominal width, inches (8 for `8" CMU`).
    pub nominal_in: f64,
    /// The note as printed (trimmed).
    pub text: String,
    /// The sheet it is on, when known.
    pub sheet: String,
}

/// The rule data's masonry wall words.
struct MasonryWords {
    wall: Vec<String>,
    not_wall: Vec<String>,
    nominal: (f64, f64),
}

impl MasonryWords {
    fn of(r: &Rules) -> MasonryWords {
        let n = r.nums("masonry.nominal_in");
        MasonryWords {
            wall: r.words("masonry.wall_words"),
            not_wall: r.words("masonry.wall_not_words"),
            nominal: (n.first().copied().unwrap_or(4.0), n.get(1).copied().unwrap_or(16.0)),
        }
    }

    /// The nominal width a note gives block walls, if it names them.
    fn nominal(&self, text: &str) -> Option<f64> {
        let u = format!(" {} ", text.to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" "));
        if u.len() > MAX_NOTE_CHARS + 2 || !self.wall.iter().any(|w| u.contains(w.as_str())) {
            return None;
        }
        if self.not_wall.iter().any(|w| u.contains(&format!(" {w}")) || u.contains(&format!("-{w}"))) {
            return None;
        }
        let (lo, hi) = self.nominal;
        inches_in(&u).into_iter().next().filter(|v| (lo..=hi).contains(v)).map(|v| v.round())
    }
}

/// The notes in `texts` naming block walls of a nominal width, each with its sheet (`sheets`: each
/// sheet's rectangle and number). One note per width and text.
pub(crate) fn masonry_notes(texts: &[TextItem], sheets: &[([f64; 4], String)], r: &Rules) -> Vec<MasonryNote> {
    let words = MasonryWords::of(r);
    let sheet_at = |p: Vec2| {
        sheets
            .iter()
            .find(|(b, _)| p.x >= b[0].min(b[2]) && p.x <= b[0].max(b[2]) && p.y >= b[1].min(b[3]) && p.y <= b[1].max(b[3]))
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    };
    let mut out: Vec<MasonryNote> = Vec::new();
    for t in texts.iter().take(MAX_TEXTS) {
        let Some(nominal_in) = words.nominal(&t.value) else { continue };
        let text = t.value.split_whitespace().collect::<Vec<_>>().join(" ");
        if out.iter().any(|n| n.nominal_in == nominal_in && n.text.eq_ignore_ascii_case(&text)) {
            continue;
        }
        out.push(MasonryNote { nominal_in, text, sheet: sheet_at(t.at) });
        if out.len() >= MAX_NOTES {
            break;
        }
    }
    out
}

/// The scheduled wall finishes of a spec: each room's (and each unmatched schedule row's) wall
/// finish read off the set, then the building's own wall finish (a finish legend's wall finishes
/// when no room takes them). Each with where it was read.
pub(crate) fn scheduled_wall_finishes(sp: &BuildingSpec) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for r in sp.rooms.iter().chain(&sp.room_finishes).take(MAX_FINISHES) {
        let (Some(w), Some(src)) = (r.materials.wall.as_deref().map(str::trim).filter(|w| !w.is_empty()), r.finishes_source.as_deref()) else {
            continue;
        };
        if !out.iter().any(|(x, _)| x.eq_ignore_ascii_case(w)) {
            out.push((w.to_string(), src.to_string()));
        }
    }
    if let Some(w) = sp.materials.wall.as_deref().map(str::trim).filter(|w| !w.is_empty())
        && !out.iter().any(|(x, _)| x.eq_ignore_ascii_case(w))
    {
        out.push((w.to_string(), "the building's wall finishes (finish legend)".into()));
    }
    out
}

/// What the scheduled wall finishes say a framed wall's faces are: a panel substrate and the
/// finish over it (outer first), with the basis; None when they name gypsum board, or no
/// substrate.
fn finish_faces(finishes: &[(String, String)], r: &Rules) -> Option<(Vec<AssemblyLayer>, String)> {
    let up: Vec<(String, &str)> = finishes.iter().map(|(f, s)| (f.to_ascii_uppercase(), s.as_str())).collect();
    let has = |t: &str, path: &str| r.words(path).iter().any(|w| t.contains(w.as_str()));
    if up.is_empty() || up.iter().any(|(f, _)| has(f, "finishes.wall_board_words")) {
        return None;
    }
    let (sub, sub_src) = up.iter().find(|(f, _)| has(f, "finishes.wall_substrate_words"))?;
    // The substrate's thickness: the inch figure next to its words (`1/2" CDX`), else the rule's.
    let th = inches_in(sub).into_iter().find(|v| *v > 0.0 && *v <= 1.5).unwrap_or_else(|| r.num("finishes.wall_substrate_in", 0.5).clamp(0.125, 1.5));
    let named = r.words("finishes.wall_substrate_words").into_iter().find(|w| sub.contains(w.as_str())).unwrap_or_default();
    let item = r.text("finishes.wall_substrate_item");
    let material = if named.is_empty() || item.to_ascii_uppercase().contains(&named) {
        format!("{} {item}", frac(th))
    } else {
        format!("{} {named} {item}", frac(th))
    };
    let mut layers = Vec::new();
    let mut said = vec![format!("{} ({sub_src})", sub.trim())];
    if let Some((over, over_src)) = up.iter().find(|(f, _)| has(f, "finishes.wall_overlay_words")) {
        let t = r.num("finishes.wall_overlay_in", 0.09).clamp(0.01, 1.0);
        layers.push(AssemblyLayer {
            material: r.text("finishes.wall_overlay_item"),
            thickness_in: t,
            category: "finish".into(),
            ..Default::default()
        });
        if !over.eq_ignore_ascii_case(sub) {
            said.push(format!("{} ({over_src})", over.trim()));
        }
    }
    layers.push(AssemblyLayer { material, thickness_in: th, category: "board".into(), ..Default::default() });
    let basis = format!("the scheduled wall finishes name {} and no gypsum board ({})", said.join(" and "), r.source_text("finishes.wall_substrate"));
    Some((layers, basis))
}

/// One face's layers on side 1 (outer first) and the same on side 2 (mirrored).
fn both_faces(face: &[AssemblyLayer], core: Vec<AssemblyLayer>) -> Vec<AssemblyLayer> {
    let mut out: Vec<AssemblyLayer> = face
        .iter()
        .cloned()
        .map(|mut l| {
            l.side = LayerSide::Side1;
            l
        })
        .collect();
    out.extend(core.into_iter().map(|mut l| {
        l.side = LayerSide::Core;
        l
    }));
    out.extend(face.iter().rev().cloned().map(|mut l| {
        l.side = LayerSide::Side2;
        l
    }));
    out
}

/// What [`derive`] did to the spec's wall types.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Derived {
    /// The types made concrete masonry: name, nominal width, the note.
    pub masonry: Vec<(String, f64, String)>,
    /// The types given the scheduled finishes' faces on studs.
    pub finished: Vec<String>,
    /// The types no legend lists that the documents say no more about (stud-and-board default).
    pub left: Vec<String>,
}

impl Derived {
    /// One line per kind of change, for the job's progress.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.masonry.is_empty() {
            let each: Vec<String> = self.masonry.iter().map(|(t, n, note)| format!("{t} = {}\" block (\"{note}\")", n)).collect();
            out.push(format!("concrete masonry by the documents' block walls: {}", each.join(", ")));
        }
        if !self.finished.is_empty() {
            out.push(format!("faces from the scheduled wall finishes (on studs where the core is a stud's depth): {}", self.finished.join(", ")));
        }
        if !self.left.is_empty() {
            out.push(format!(
                "no legend and nothing else in the documents says what they are (stud and gypsum board default): {}",
                self.left.join(", ")
            ));
        }
        out
    }
}

/// Give each wall type no legend lists (no layers) the build-up the documents imply: concrete
/// masonry where a masonry note names block walls of the width it is drawn at, else the scheduled
/// wall finishes' substrate and panel on studs where they name one and no board. `stud`: the stud
/// material where nothing names it (the framing notes' or the rules' default) and why. A type a
/// legend lists, or a person gave layers, is never touched.
pub(crate) fn derive(sp: &mut BuildingSpec, notes: &[MasonryNote], stud: (&str, &str), r: &Rules) -> Derived {
    let mut out = Derived::default();
    let joint = r.num("masonry.joint_in", 0.375).clamp(0.0, 1.0);
    let fit = r.num("masonry.unit_width_fit_in", 0.25).clamp(0.0, 1.0);
    let faces = finish_faces(&scheduled_wall_finishes(sp), r);
    for wt in sp.wall_types.iter_mut().take(MAX_TYPES) {
        if wt.assembly.as_ref().is_some_and(|a| !a.layers.is_empty()) || !(wt.thickness_in.is_finite() && wt.thickness_in > 0.0) {
            continue;
        }
        let th = wt.thickness_in;
        let block = notes
            .iter()
            .filter(|n| (n.nominal_in - joint - th).abs() <= fit + 1e-9)
            .min_by(|a, b| (a.nominal_in - joint - th).abs().total_cmp(&(b.nominal_in - joint - th).abs()));
        if let Some(n) = block {
            let at = if n.sheet.is_empty() { String::new() } else { format!("{}: ", n.sheet) };
            let basis = format!(
                "no wall type legend lists {}; the documents name {}\" block walls ({at}\"{}\") and that unit is {} wide, the thickness these walls are drawn ({})",
                wt.name,
                n.nominal_in,
                n.text,
                frac(n.nominal_in - joint),
                r.source_text("masonry.unit_width")
            );
            let core = AssemblyLayer {
                material: format!("{}\" concrete masonry units", n.nominal_in),
                thickness_in: th,
                category: "masonry".into(),
                ..Default::default()
            };
            wt.assembly = Some(Assembly {
                description: format!("{}\" CONCRETE MASONRY WALL (derived)", n.nominal_in),
                layers: vec![core],
                above_ceiling_in: 6.0,
                notes: vec![
                    format!("basis: {basis}"),
                    "alternative: a framed wall furred to the same thickness; check the wall sections and the structural plans".into(),
                ],
                source: format!("{DERIVED}{basis}"),
                ..Default::default()
            });
            out.masonry.push((wt.name.clone(), n.nominal_in, n.text.clone()));
            continue;
        }
        if let Some((face, why)) = &faces {
            let face_in: f64 = face.iter().map(|l| l.thickness_in).sum();
            let depth = ((th - 2.0 * face_in) * 8.0).round() / 8.0;
            if depth >= 0.125 {
                // One row of studs where the core between the faces is a stud's depth; a core
                // thicker or thinner than any stud (a chase, a furred wall, a misread pair) gets
                // the faces with its core left unstated: no studs are made up for it.
                let studs = r.nums("finishes.wall_stud_in");
                let (lo, hi) = (studs.first().copied().unwrap_or(2.5), studs.get(1).copied().unwrap_or(7.25));
                let framed = (lo - 1e-9..=hi + 1e-9).contains(&depth);
                let (core, how) = if framed {
                    let l = AssemblyLayer {
                        material: format!("{} {} (depth from the drawn wall thickness)", frac(depth), stud.0),
                        thickness_in: depth,
                        category: "framing".into(),
                        ..Default::default()
                    };
                    (l, format!("{} studs ({})", stud.0, stud.1))
                } else {
                    let l = AssemblyLayer {
                        material: format!("{} core not stated (no one row of studs is that deep)", frac(depth)),
                        thickness_in: depth,
                        category: "core".into(),
                        ..Default::default()
                    };
                    (l, format!("its {} core is no stud's depth ({}): left unstated, no studs", frac(depth), r.source_text("finishes.wall_stud")))
                };
                let basis = format!("no wall type legend lists {}; {why}; {how}", wt.name);
                wt.assembly = Some(Assembly {
                    description: if framed { "FRAMED WALL, SCHEDULED FINISHES (derived)" } else { "WALL, SCHEDULED FINISHES (derived)" }.into(),
                    layers: both_faces(face, vec![core]),
                    above_ceiling_in: 6.0,
                    notes: vec![
                        format!("basis: {basis}"),
                        "alternative: an exterior face takes the exterior finish the elevations give, not the interior finish".into(),
                    ],
                    source: format!("{DERIVED}{basis}"),
                    ..Default::default()
                });
                out.finished.push(wt.name.clone());
                continue;
            }
        }
        out.left.push(wt.name.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f64, y: f64, v: &str) -> TextItem {
        TextItem { value: v.to_string(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 }
    }

    fn spec(types: &[(&str, f64)]) -> BuildingSpec {
        BuildingSpec {
            wall_types: types
                .iter()
                .map(|(n, th)| cadaddy_walk3d::WallType { name: (*n).into(), thickness_in: *th, ..serde_json::from_str("{\"name\":\"x\"}").unwrap() })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn block_wall_notes_give_their_nominal_width_and_veneer_or_a_lintel_none() {
        let r = Rules::default();
        let texts = [
            t(1.0, 1.0, "8\" CMU WALLS, REINFORCED PER STRUCTURAL"),
            t(1.0, 2.0, "12\" CONCRETE BLOCK WALL, GROUTED SOLID"),
            t(1.0, 3.0, "4\" CMU VENEER, TEXTURED"),
            t(1.0, 4.0, "8\" CMU LINTEL"),
            t(1.0, 5.0, "CMU WALLS AS SHOWN"),
            t(1.0, 6.0, "5/8\" GYP. BD. ON 3 5/8\" STUDS"),
            t(30.0, 1.0, "8\" CMU WALLS, REINFORCED PER STRUCTURAL"),
        ];
        let sheets = [([0.0, 0.0, 20.0, 20.0], "S-1".to_string())];
        let n = masonry_notes(&texts, &sheets, &r);
        let got: Vec<(f64, &str, &str)> = n.iter().map(|m| (m.nominal_in, m.text.as_str(), m.sheet.as_str())).collect();
        assert_eq!(got, vec![(8.0, "8\" CMU WALLS, REINFORCED PER STRUCTURAL", "S-1"), (12.0, "12\" CONCRETE BLOCK WALL, GROUTED SOLID", "S-1")]);
    }

    #[test]
    fn a_type_drawn_at_a_named_blocks_width_is_masonry_and_others_stay() {
        let r = Rules::default();
        let mut sp = spec(&[("7 5/8\" walls", 7.625), ("4 7/8\" walls", 4.875), ("11 5/8\" walls", 11.6)]);
        let notes = vec![MasonryNote { nominal_in: 8.0, text: "8\" CMU WALLS, REINFORCED PER STRUCTURAL".into(), sheet: "S-1".into() }];
        let d = derive(&mut sp, &notes, ("wood studs", "rules"), &r);
        assert_eq!(d.masonry.len(), 1, "{d:?}");
        assert_eq!(d.left, vec!["4 7/8\" walls".to_string(), "11 5/8\" walls".to_string()], "no 12\" note: the 11 5/8\" type stays");
        let a = sp.wall_types[0].assembly.as_ref().expect("the block type's build-up");
        assert!(is_derived(a), "{}", a.source);
        assert_eq!(a.layers.len(), 1);
        assert_eq!(a.layers[0].category, "masonry");
        assert!(a.layers.iter().all(|l| l.category != "board"), "no board on block");
        assert!(a.source.contains("S-1") && a.source.contains("7 5/8"), "{}", a.source);
        assert!(a.notes.iter().any(|n| n.starts_with("alternative:")));
        assert!(sp.wall_types[1].assembly.is_none());
        // A type a legend lists is never touched.
        let mut listed = spec(&[("A1", 7.625)]);
        listed.wall_types[0].assembly = Some(Assembly {
            layers: vec![AssemblyLayer {
                material: "5/8\" gypsum board".into(),
                thickness_in: 0.625,
                category: "board".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let before = listed.clone();
        derive(&mut listed, &notes, ("wood studs", "rules"), &r);
        assert_eq!(listed, before);
    }

    #[test]
    fn scheduled_plywood_and_frp_faces_replace_the_board_and_gypsum_named_anywhere_keeps_it() {
        let r = Rules::default();
        let mut sp = spec(&[("6\" walls", 6.0), ("18\" walls", 18.0)]);
        sp.materials.wall = Some("XW-7 FIBERGLASS REINFORCED PANEL; XW-8 1/2\" CDX PLYWOOD".into());
        let d = derive(&mut sp, &[], ("wood studs", "the framing default"), &r);
        assert_eq!(d.finished, vec!["6\" walls".to_string(), "18\" walls".to_string()], "{d:?}");
        // A core no stud is that deep: the faces, its core unstated, no studs made up.
        let thick = sp.wall_types[1].assembly.as_ref().expect("the thick type's build-up");
        assert!(thick.layers.iter().all(|l| l.category != "framing"), "{:?}", thick.layers);
        assert!(thick.layers.iter().any(|l| l.side == LayerSide::Core && l.category == "core"), "{:?}", thick.layers);
        let a = sp.wall_types[0].assembly.as_ref().expect("the finished type's build-up");
        assert!(is_derived(a));
        let cats: Vec<(&str, LayerSide)> = a.layers.iter().map(|l| (l.category.as_str(), l.side)).collect();
        assert_eq!(
            cats,
            vec![
                ("finish", LayerSide::Side1),
                ("board", LayerSide::Side1),
                ("framing", LayerSide::Core),
                ("board", LayerSide::Side2),
                ("finish", LayerSide::Side2)
            ]
        );
        assert!(a.layers.iter().all(|l| !l.material.to_ascii_lowercase().contains("gypsum")), "{:?}", a.layers);
        assert!(a.layers[1].material.contains("1/2\"") && a.layers[1].material.contains("plywood"), "{}", a.layers[1].material);
        let sum: f64 = a.layers.iter().map(|l| l.thickness_in).sum();
        assert!((sum - 6.0).abs() < 0.07, "the layers fill the drawn thickness: {sum}");
        // A room whose scheduled walls are painted board: board is named, the type stays.
        let mut gyp = spec(&[("6\" walls", 6.0)]);
        gyp.materials.wall = Some("XW-8 1/2\" CDX PLYWOOD".into());
        gyp.rooms.push(cadaddy_walk3d::SpecRoom {
            name: "OFFICE".into(),
            materials: cadaddy_walk3d::Surfaces { wall: Some("XP-2 PAINT ON GYP. BD.".into()), ..Default::default() },
            finishes_source: Some("A-6 ROOM FINISH SCHEDULE".into()),
            ..Default::default()
        });
        let d = derive(&mut gyp, &[], ("wood studs", "rules"), &r);
        assert!(d.finished.is_empty() && gyp.wall_types[0].assembly.is_none(), "{d:?}");
        // Paint alone says nothing of the substrate.
        let mut paint = spec(&[("6\" walls", 6.0)]);
        paint.materials.wall = Some("XP-9 PAINT".into());
        assert!(derive(&mut paint, &[], ("wood studs", "rules"), &r).finished.is_empty());
    }
}
