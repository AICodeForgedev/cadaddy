//! A trade's plan of the site built as site work (Q6358).
//!
//! A site plan an electrical or combined MEP set issues (its sheet number's discipline or its
//! title names a trade), or any site sheet carrying a trade's content (a luminaire type its fixture
//! schedule lists, a panel circuit tag, a power or communications note), is that trade's plan of
//! the site, not a civil sheet: its pole lights, site equipment and buried runs are work the job
//! builds. Only a site sheet with no trade content stays `site/civil`.
//!
//! - [`trade_site_sheet`] and [`trade_content`]: which site sheets are a trade's.
//! - [`read`]: on one site sheet, the building outline it draws, the luminaires its fixture
//!   schedule types (each at its symbol), the panel circuit tags, the site equipment its labels
//!   name (each at its symbol), the conduit notes and the drawn lines (a dashed line's dashes
//!   joined).
//! - [`register`]: the sheet laid onto the slab level's plan by the building outline it draws
//!   (turned square to the model by its walls, centred on the footprint); when the outline isn't
//!   the footprint's size, by its centre, and said so.
//! - [`plan`]: what it builds. Each pole light: the luminaire at the pole's top, the pole and its
//!   concrete base. The site equipment (a transformer the gear step proposed by rule moves to where
//!   the site plan draws it). The runs drawn between them, or called by a note at its count and
//!   size. The circuits from their tags, a circuit's undrawn links and its home run to its panel
//!   (inferred). Every buried run in PVC at its cover, with its stub-ups.
//! - [`site_loads`]: the panel schedules' circuits whose load is on the site that no site plan
//!   carries: each is asked about.
//!
//! Every value comes from the documents or from `sitework.json` (rules data, each with its
//! source); every object made carries its provenance (drawn, derived, inferred) and its basis.

use cadaddy_mepfix::key;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

use cadaddy_doc::{Drawing, EntityKind, Handle};
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::levels::SheetRegistration;
use cadaddy_walk3d::tags::ElementTag;
use cadaddy_walk3d::{BuildingSpec, ConcreteElement, Made, MepEquipment, MepRun, PadDecision};
use serde::Deserialize;

use super::ugplan::Callout;

const RULES: &str = include_str!("sitework.json");

/// Why a trade's plan of the site is built on no storey: it is built as site work.
pub(crate) const SITE_WORK: &str = "site work";
/// The level code a trade's site plan reads on: the site datum, no storey's.
pub(crate) const SITE_LEVEL: &str = "SITE";
/// How the runs made here name their source (`site work E-001`): a rerun replaces them.
pub(crate) const SOURCE_PREFIX: &str = "site work ";
/// The `sources` key (equipment), the field (device tags) and the property (built elements)
/// marking what was made here.
pub(crate) const MARK: &str = "site_work";
/// The concrete made here: `SITE-PB-1`.
pub(crate) const CONCRETE_PREFIX: &str = "SITE-PB-";

/// Texts, shapes and segments of one sheet looked at, at most (hostile input).
const MAX_TEXTS: usize = 200_000;
const MAX_SHAPES: usize = 100_000;
const MAX_SEGS: usize = 200_000;
/// Luminaires, tags, equipment and notes kept per sheet, at most.
pub(crate) const MAX_ITEMS: usize = 2_000;
/// Segments of one drawn line followed, at most (a civil layer's linework is no run).
const MAX_COMPONENT: usize = 4_000;
/// Building outlines weighed per sheet, at most.
const MAX_OUTLINES: usize = 30;
/// Lines of one label read, at most.
const MAX_LABEL_LINES: usize = 4;
/// Conduits one note's run is built as, at most.
const MAX_CONDUITS: u32 = 12;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Register {
    pub area_ratio_min: f64,
    pub area_ratio_max: f64,
    pub scale_tolerance: f64,
    pub on_wall_ft: f64,
    /// The share of the outline's corners that must land on the model's walls (within
    /// `on_wall_ft`) for the sheet to count as laid on the building by it: the measured
    /// agreement, never the size the scale was solved to match.
    pub on_wall_min: f64,
    pub source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct EquipKind {
    pub kind: String,
    pub words: Vec<String>,
    pub height_in: f64,
    /// Its symbol's largest side drawn, feet (a pad's, a sign's).
    pub max_ft: f64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Pole {
    pub words: Vec<String>,
    pub default_height_ft: f64,
    pub height_source: String,
    pub size_in: f64,
    pub size_source: String,
    /// Each row: the tallest pole it holds (ft), the base's diameter, depth and height above
    /// grade (in).
    pub bases: Vec<[f64; 4]>,
    pub base_source: String,
}

/// The heads a pole carries by its schedule row's words (`TWIN`, `QUAD`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Heads {
    pub heads: usize,
    pub words: Vec<String>,
    /// The angle between neighbouring heads round the pole (`BACK TO BACK`: 180), when the
    /// words say it.
    pub spread_deg: Option<f64>,
}

/// A luminaire schedule's mounting codes (`PL` pole; `WS`, `CS`, `R` letters of the building's
/// mountings: wall, ceiling, surface, recessed, pendant).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MountCodes {
    pub pole: Vec<String>,
    pub building_letters: Vec<String>,
    pub max_letters: usize,
    pub source: String,
}

/// A site plan's luminaire on the building that no building plan places, built on it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BuildingLight {
    pub wall_words: Vec<String>,
    pub wall_letters: Vec<String>,
    pub wall_height_in: f64,
    pub height_source: String,
    pub source: String,
}

/// A box mark's letters and the box they name (`J` a junction box, `PB` a pull box).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxMark {
    pub mark: String,
    pub kind: String,
}

/// A box kind's size where no document gives one, and how it is mounted.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BoxSize {
    pub kind: String,
    pub size_in: [f64; 2],
    pub height_in: f64,
    pub mounting: String,
    pub source: String,
}

/// The site boxes a plan marks (`J`, `PB`, `HH`, Q6901): each at the one small symbol its mark
/// sits in or touches, its size by its note or its kind's default.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Boxes {
    pub marks: Vec<BoxMark>,
    pub marks_source: String,
    /// How far from its mark its symbol may be, in text heights.
    pub touch_h: f64,
    /// Its symbol's least size: in, and in text heights (the larger rules).
    pub symbol_min_in: f64,
    pub symbol_min_h: f64,
    /// Its symbol's largest size: ft, and in text heights (the larger rules).
    pub symbol_max_ft: f64,
    pub symbol_max_h: f64,
    pub symbol_source: String,
    /// How far from its symbol a key note's number marker ties it, in text heights.
    pub keynote_reach_h: f64,
    /// How far from its symbol an equipment label ties it, in text heights.
    pub tie_reach_h: f64,
    pub tie_source: String,
    pub sizes: Vec<BoxSize>,
    /// The largest box a note may size, ft (a vault).
    pub noted_max_ft: f64,
    pub size_source: String,
}

impl Boxes {
    /// The box kind a mark names (`J` → `junction_box`).
    pub(crate) fn kind_of(&self, mark: &str) -> Option<&str> {
        self.marks.iter().find(|m| m.mark.eq_ignore_ascii_case(mark)).map(|m| m.kind.as_str())
    }
    /// A box kind's default size (`pull_box`).
    pub(crate) fn size_of(&self, kind: &str) -> Option<&BoxSize> {
        self.sizes.iter().find(|s| s.kind == kind)
    }
}

/// The box size (in) a label or note prints: `17"X30"`, `17" x 30"`, `4'X4'`, `2'-0" X 3'-0"`;
/// the first two sides of the first such size, each over 2 in and up to `max_in`.
pub(crate) fn noted_box_in(text: &str, max_in: f64) -> Option<[f64; 2]> {
    let up = foot_marks(text).to_ascii_uppercase();
    // `17" X 30"` read as one token.
    let joined = up.replace(" X ", "X").replace(" X", "X").replace("X ", "X");
    let side = |v: &str| -> Option<f64> {
        let v = v.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '.')).trim_end_matches('.');
        if let Some((ft, rest)) = v.split_once('\'') {
            let ft: f64 = ft.parse().ok()?;
            let inch = rest.trim_start_matches('-').trim_end_matches('"');
            let inch: f64 = if inch.is_empty() { 0.0 } else { inch.parse().ok()? };
            Some(ft * 12.0 + inch)
        } else {
            v.strip_suffix('"')?.parse().ok()
        }
    };
    joined.split_whitespace().take(400).find_map(|tok| {
        let parts: Vec<&str> = tok.split('X').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let a = side(parts.first()?)?;
        let b = side(parts.get(1)?)?;
        [a, b].iter().all(|v| v.is_finite() && *v > 2.0 && *v <= max_in).then_some([a, b])
    })
}

/// A site plan laid by the luminaires it draws on the building (`building_lights_fit`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BuildingLightsFit {
    /// Building-mounted luminaires the sheet must draw to be laid by them.
    pub min_lights: usize,
    pub on_wall_ft: f64,
    /// Their share within `on_wall_ft` of the model's walls for the fit to be sure.
    pub min_share: f64,
    /// The model's walls sampled every this many feet.
    pub sample_ft: f64,
    /// The search's steps, coarse to fine, ft.
    pub step_ft: Vec<f64>,
    /// Two luminaires put on the building are never closer than this unless drawn so, ft.
    pub spacing_ft: f64,
    pub source: String,
}

/// The rules data (`sitework.json`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub trade_disciplines: Vec<String>,
    pub trade_title_words: Vec<String>,
    pub trade_source: String,
    pub content_note_words: Vec<String>,
    pub content_source: String,
    pub building_layer_words: Vec<String>,
    pub building_source: String,
    pub text_layers: Vec<String>,
    pub glyph_layer: String,
    pub glyph_max_h: f64,
    pub symbol_reach_h: f64,
    pub symbol_join_h: f64,
    pub symbol_max_ft: f64,
    pub equipment_reach_h: f64,
    pub equipment_min_ft: f64,
    pub equipment_max_ft: f64,
    pub label_max_chars: usize,
    pub line_gap_h: f64,
    pub line_turn_deg: f64,
    pub line_touch_h: f64,
    pub line_break_h: f64,
    pub line_break_deg: f64,
    pub line_end_reach_h: f64,
    pub line_source: String,
    pub register: Register,
    pub equipment: Vec<EquipKind>,
    pub equipment_source: String,
    pub utility_words: Vec<String>,
    pub action_words: Vec<String>,
    pub pole: Pole,
    pub building_mount_words: Vec<String>,
    pub building_mount_installs: Vec<String>,
    pub building_mount_source: String,
    pub mount_codes: MountCodes,
    pub building_light: BuildingLight,
    pub building_lights_fit: BuildingLightsFit,
    pub building_only_words: Vec<String>,
    pub building_only_source: String,
    pub tag_heads_source: String,
    pub tag_mount_source: String,
    pub head_spread_ft: f64,
    pub tag_size_min: f64,
    pub tag_size_source: String,
    pub head_spread_source: String,
    pub photometric_view_words: Vec<String>,
    /// A photometric plan's luminaire within this of a lighting plan's of its mark (or of any, where
    /// it prints no mark) is that fixture (Q6888).
    pub photometric_same_fixture_ft: f64,
    pub photometric_copy_source: String,
    pub views_source: String,
    pub pole_clear_ft: f64,
    pub pole_clear_source: String,
    pub heads: Vec<Heads>,
    pub heads_source: String,
    pub head_arm_ft: f64,
    pub head_arm_source: String,
    pub max_heads: usize,
    pub angle_heads: usize,
    pub arrangement_source: String,
    pub same_pole_ft: f64,
    pub same_pole_source: String,
    pub aim_source: String,
    pub mounting_source: String,
    pub grade_unread: String,
    pub existing_words: Vec<String>,
    pub existing_phrases: Vec<String>,
    pub existing_sheet_words: Vec<String>,
    pub new_sheet_words: Vec<String>,
    pub existing_source: String,
    pub pattern_min: usize,
    pub pattern_reach: f64,
    pub pattern_source: String,
    pub legend_row_chars: usize,
    pub legend_source: String,
    pub ground_words: Vec<String>,
    pub boxes: Boxes,
    pub site_light_words: Vec<String>,
    pub site_type_words: Vec<String>,
    pub site_type_source: String,
    pub trench_item: String,
    pub parallel_spacing_in: f64,
    pub parallel_source: String,
    pub cover_in: f64,
    pub cover_source: String,
    pub branch_conduit_in: f64,
    pub branch_conduit_source: String,
    pub stub_top_ft: f64,
    pub stub_source: String,
    pub primary_out_ft: f64,
    pub primary_source: String,
    pub site_load_words: Vec<String>,
    pub site_load_source: String,
    pub max_sheets: usize,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

fn has_any(up: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.is_empty() && up.contains(w.as_str()))
}

fn words_of(up: &str) -> Vec<&str> {
    up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

// ---------------- which site sheets are a trade's ----------------

/// Whether a site sheet is a trade's plan of the site by its discipline (`E`, `MEP`) or its
/// title (`SITE PLAN - ELECTRICAL`, `M/E/P SITE PLAN`).
pub(crate) fn trade_site_sheet(discipline: &str, title: &str) -> bool {
    let r = rules();
    let d = discipline.trim().to_ascii_uppercase();
    if !d.is_empty() && r.trade_disciplines.iter().any(|x| x.eq_ignore_ascii_case(&d)) {
        return true;
    }
    let up = title.to_ascii_uppercase();
    // `M/E/P` reads as `MEP`.
    let joined = up.replace('/', "");
    [up.as_str(), joined.as_str()].iter().any(|t| words_of(t).iter().any(|w| r.trade_title_words.iter().any(|x| x == w)))
}

/// A panel circuit tag as printed (`LP-7`, `A-1,3`, an arrow's glyph after it): the tag, its
/// panel and its circuits.
pub(crate) fn circuit_label(v: &str) -> Option<(String, String, String)> {
    let clean: String = v.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ',').collect();
    let clean = clean.trim_end_matches(',').to_string();
    if !cadaddy_mepfix::sheet_facts::is_circuit_label(&clean) {
        return None;
    }
    let (panel, circuits) = clean.split_once('-')?;
    Some((clean.clone(), panel.to_string(), circuits.to_string()))
}

/// What makes a site sheet a trade's by its content (none: a civil sheet): a luminaire type the
/// set's fixture schedule lists, a panel circuit tag, a power or communications note.
pub(crate) fn trade_content(texts: &[TextItem], lum_types: &BTreeSet<String>) -> Option<String> {
    let r = rules();
    for t in texts.iter().take(MAX_TEXTS) {
        // (A type printed in quotes or brackets, `(ZX1)`, is the mark inside them, Q6745.)
        let v = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
        if v.is_empty() {
            continue;
        }
        // A lone letter (`A`, `C`) is a grid's, a detail's or a room's mark as often as a type's:
        // no evidence of a trade on its own (an architectural site plan stays civil by it).
        if lum_types.contains(&v) && v.chars().count() > 1 {
            return Some(format!("luminaire type {v} (the fixture schedule's)"));
        }
        if let Some((tag, _, _)) = circuit_label(&v) {
            return Some(format!("circuit tag {tag}"));
        }
        if v.len() > 12 && has_any(&v, &r.content_note_words) {
            return Some(format!("a power note: {}", v.chars().take(60).collect::<String>()));
        }
    }
    None
}

/// Whether a sheet or view title names an existing-conditions or demolition plan (`EXISTING
/// SITE PLAN`, `DEMOLITION SITE PLAN`) and no new work (`EXISTING AND NEW`): what it draws is
/// there already.
pub(crate) fn existing_sheet(title: &str) -> bool {
    let r = rules();
    let up = title.to_ascii_uppercase();
    let w = words_of(&up);
    w.iter().any(|x| r.existing_sheet_words.iter().any(|e| e == x)) && !w.iter().any(|x| r.new_sheet_words.iter().any(|e| e == x))
}

/// Whether a label says what it names is existing (`EXISTING POLE`, `EX. LIGHT`, `(E)`, `TO
/// REMAIN`).
pub(crate) fn says_existing(up: &str) -> bool {
    let r = rules();
    words_of(up).iter().any(|x| r.existing_words.iter().any(|e| e == x)) || has_any(up, &r.existing_phrases)
}

/// Whether a text within `reach` of `bbox` labels it existing.
fn labelled_existing(texts: &[&TextItem], bbox: &[f64; 4], reach: f64) -> bool {
    texts.iter().any(|t| box_gap(bbox, &text_box(t)) <= reach && says_existing(&t.value.to_ascii_uppercase()))
}

/// The shapes that are a pattern's pieces, not symbols: each with at least `min` others on its
/// layer about its size (half to twice) whose centres are within `reach` of its size (a hatch,
/// a landscape bed's tufts, paving), and the pattern's edge pieces next to one of those. Only
/// shapes up to `max` are weighed.
fn patterned_shapes(shapes: &[Shape], min: usize, reach: f64, max: f64) -> BTreeSet<Handle> {
    let mut out = BTreeSet::new();
    if min == 0 || !(reach.is_finite() && reach > 0.0) {
        return out;
    }
    let small: Vec<usize> = (0..shapes.len()).filter(|i| shapes.get(*i).is_some_and(|s| s.size() > 0.0 && s.size() <= max)).collect();
    let mut sizes: Vec<f64> = small.iter().filter_map(|i| shapes.get(*i)).map(Shape::size).collect();
    sizes.sort_by(f64::total_cmp);
    let Some(cell) = sizes.get(sizes.len() / 2).map(|m| m * reach).filter(|c| c.is_finite() && *c > 0.0) else { return out };
    let key = |p: [f64; 2]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for i in &small {
        if let Some(sh) = shapes.get(*i) {
            grid.entry(key(centre(&sh.bbox()))).or_default().push(*i);
        }
    }
    // Its like neighbours, at most `cap`.
    let like = |i: usize, cap: usize| -> Vec<usize> {
        let mut found = Vec::new();
        let Some(sh) = shapes.get(i) else { return found };
        let (c, size) = (centre(&sh.bbox()), sh.size());
        let rr = reach * size;
        let span = ((rr / cell).ceil() as i64).clamp(0, 50);
        let (kx, ky) = key(c);
        for gx in kx - span..=kx + span {
            for gy in ky - span..=ky + span {
                for j in grid.get(&(gx, gy)).into_iter().flatten() {
                    let Some(o) = shapes.get(*j) else { continue };
                    if *j != i && o.layer == sh.layer && o.size() >= 0.5 * size && o.size() <= 2.0 * size && dist(centre(&o.bbox()), c) <= rr {
                        found.push(*j);
                        if found.len() >= cap {
                            return found;
                        }
                    }
                }
            }
        }
        found
    };
    let core: BTreeSet<usize> = small.iter().copied().filter(|i| like(*i, min).len() >= min).collect();
    for i in &small {
        if (core.contains(i) || like(*i, 4 * min).iter().any(|j| core.contains(j)))
            && let Some(sh) = shapes.get(*i)
        {
            out.insert(sh.handle);
        }
    }
    out
}

/// Whether a type mark is a legend's or a schedule's row: on its line, just right of it, a longer
/// description (`SL1  LED AREA LIGHT ON 20' POLE`).
fn legend_row(texts: &[&TextItem], t: &TextItem, min_chars: usize) -> bool {
    let h = t.height.max(1e-9);
    let tb = text_box(t);
    min_chars > 0
        && texts.iter().any(|o| {
            o.value.trim().chars().count() >= min_chars
                && (o.at.y - t.at.y).abs() < 0.5 * h
                && o.at.x > tb[2] - 0.1 * h
                && o.at.x - tb[2] < 6.0 * h
                && (o.height - h).abs() < 0.5 * h
        })
}

/// The heads a symbol draws round one pole: its same-size closed pieces (within a fifth of the
/// largest) when it has another piece besides (the pole); else one.
fn heads_drawn(shapes: &[Shape], members: &[Handle], max_heads: usize) -> usize {
    let pieces: Vec<&Shape> = shapes.iter().filter(|s| members.contains(&s.handle)).collect();
    let polys: Vec<f64> = pieces.iter().filter(|s| s.pts.len() >= 3).map(|s| s.size()).collect();
    let Some(big) = polys.iter().copied().reduce(f64::max) else { return 1 };
    let same = polys.iter().filter(|z| **z >= 0.8 * big).count();
    if same >= 2 && pieces.len() > same { same.min(max_heads.max(1)) } else { 1 }
}

/// The heads one pole carries by its schedule row's words (`TWIN`, `QUAD`), if they say.
pub(crate) fn row_heads(up: &str) -> Option<usize> {
    rules().heads.iter().filter(|x| x.heads > 0 && has_any(up, &x.words)).map(|x| x.heads).max()
}

/// The heads one pole carries and the angle between neighbouring heads, as far as an
/// arrangement's words say (`2@180`, `2 @ 90 DEGREES`, `SA@90`, `BACK-BACK`, `SINGLE`, `TWIN`):
/// a count and an angle printed (`N@D`) first, the first printed; else the words' (`heads`); an
/// angle printed with no count sets two heads apart (`angle_heads`). Only an arrangement's cell
/// or a pole light's label: a sentence's `@` (`MOUNTED @ 20'`) is no arrangement.
pub(crate) fn arrangement(text: &str) -> (Option<usize>, Option<f64>) {
    let r = rules();
    let max = r.max_heads.max(1);
    let up = text.to_ascii_uppercase().split_whitespace().take(40).collect::<Vec<_>>().join(" ").replace(" @", "@").replace("@ ", "@");
    let (mut heads, mut spread) = (None, None);
    for tok in up.split(' ') {
        let Some((count, rest)) = tok.split_once('@') else { continue };
        let deg: String = rest.chars().take_while(char::is_ascii_digit).take(3).collect();
        if spread.is_none() {
            spread = deg.parse::<f64>().ok().filter(|d| *d > 0.0 && *d <= 360.0);
        }
        if heads.is_none() && !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) {
            heads = count.parse::<usize>().ok().filter(|n| (1..=max).contains(n));
        }
    }
    if heads.is_none()
        && let Some(x) = r.heads.iter().filter(|x| x.heads > 0 && has_any(&up, &x.words)).max_by_key(|x| x.heads)
    {
        heads = Some(x.heads.min(max));
        spread = spread.or(x.spread_deg);
    }
    if heads.is_none() && spread.is_some() {
        heads = Some(r.angle_heads.clamp(1, max));
    }
    (heads, spread)
}

/// Whether words say a luminaire mounts on the building (`WALL PACK`, `ON BUILDING`,
/// `CANOPY`), never on a pole of its own.
pub(crate) fn mounts_on_building(up: &str) -> bool {
    let r = rules();
    has_any(up, &r.building_mount_words) || words_of(up).iter().any(|w| r.building_mount_installs.iter().any(|x| x == w))
}

/// A length in feet one token prints (`22'`, `(20'`, `25FT`), 3 to 120 ft.
fn feet_token(t: &str) -> Option<f64> {
    let t = t.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '(' | ')'));
    let (num, rest) = match t.find('\'') {
        Some(i) => (t.get(..i)?, t.get(i..)?),
        None => {
            let digits: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            (t.get(..digits.len())?, t.get(digits.len()..)?)
        }
    };
    let v: f64 = num.parse().ok()?;
    let unit_ok = rest.starts_with('\'') || rest.starts_with("FT") || rest.starts_with("FOOT") || rest.starts_with("FEET");
    (unit_ok && v.is_finite() && v > 3.0 && v <= 120.0).then_some(v)
}

/// Text with its typeset foot and inch marks (`’`, `′`, `”`, `″`) as plain ones.
fn foot_marks(v: &str) -> String {
    v.replace(['\u{2019}', '\u{2032}'], "'").replace(['\u{201D}', '\u{2033}'], "\"")
}

/// A height in feet a table's cell gives (`22`, `22'`, `22'-6"`, `22 FT`): a bare number in a
/// height column is feet. 3 to 120 ft.
pub(crate) fn feet_cell(v: &str) -> Option<f64> {
    let up = foot_marks(v.trim()).to_ascii_uppercase();
    let first = up.split_whitespace().next()?;
    let digits: String = first.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let ft: f64 = digits.parse().ok()?;
    let rest = first.get(digits.len()..).unwrap_or("");
    // Inches after the feet (`22'-6"`).
    let inches = rest
        .trim_start_matches('\'')
        .trim_start_matches('-')
        .trim_end_matches('"')
        .parse::<f64>()
        .ok()
        .filter(|i| (0.0..12.0).contains(i))
        .unwrap_or(0.0);
    let v = ft + inches / 12.0;
    (v.is_finite() && v > 3.0 && v <= 120.0).then_some(v)
}

/// A pole's height and its base's height above grade (ft) a note prints (`(20' POLE + 2'
/// BASE)`, `20 FT POLE ON 2 FT BASE`): the length before each word.
pub(crate) fn pole_and_base_ft(up: &str) -> Option<(f64, f64)> {
    let up = foot_marks(up);
    let toks: Vec<&str> = up.split_whitespace().take(60).collect();
    let before = |word: &str| -> Option<f64> {
        let i = toks.iter().position(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()).starts_with(word))?;
        let k = i.checked_sub(1)?;
        let prev = toks.get(k)?;
        feet_token(prev).or_else(|| {
            // `20 FT POLE`: the number before its unit.
            (matches!(*prev, "FT" | "FT." | "FOOT" | "FEET"))
                .then(|| k.checked_sub(1).and_then(|j| toks.get(j)).and_then(|n| n.parse::<f64>().ok()))
                .flatten()
                .filter(|v| *v > 0.0 && *v <= 120.0)
        })
    };
    // The base is short: a few feet at most.
    let base = |word: &str| -> Option<f64> {
        let i = toks.iter().position(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()).starts_with(word))?;
        let prev = toks.get(i.checked_sub(1)?)?.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '+'));
        let n: String = prev.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let rest = prev.get(n.len()..).unwrap_or("");
        let v: f64 = n.parse().ok()?;
        (rest.starts_with('\'') || rest.starts_with("FT")).then_some(v).filter(|v| *v > 0.0 && *v <= 6.0)
    };
    Some((before("POLE")?, base("BASE")?))
}

/// The lights of one pole made one (`head_spread_ft`): same-type lights, each tagged as one head
/// (no count printed with it), drawn within `spread` (sheet units) of another of them are the heads
/// of one pole: one light at their centre, its tags theirs together. At most `max_heads` a pole.
fn one_pole_heads(lights: Vec<Light>, spread: f64, max_heads: usize) -> Vec<Light> {
    if !(spread.is_finite() && spread > 0.0) || lights.len() > MAX_ITEMS {
        return lights;
    }
    let n = lights.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let single = |l: &Light| !l.mark.is_empty() && l.circuit.is_none() && l.tagged_heads.is_none() && !l.existing;
    for i in 0..n {
        for j in i + 1..n {
            let (Some(a), Some(b)) = (lights.get(i), lights.get(j)) else { continue };
            if single(a) && single(b) && a.mark == b.mark && dist(a.at, b.at) <= spread {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj
                    && let Some(p) = parent.get_mut(ri.max(rj))
                {
                    *p = ri.min(rj);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }
    let mut out = Vec::with_capacity(groups.len());
    for members in groups.values() {
        let ls: Vec<&Light> = members.iter().filter_map(|i| lights.get(*i)).collect();
        let Some(first) = ls.first() else { continue };
        let tags: usize = ls.iter().map(|l| l.tags).sum();
        // More heads than a pole carries: not one pole's; each kept.
        if ls.len() == 1 || tags > max_heads.max(1) {
            out.extend(ls.iter().map(|l| (*l).clone()));
            continue;
        }
        let k = ls.len() as f64;
        let at = [ls.iter().map(|l| l.at[0]).sum::<f64>() / k, ls.iter().map(|l| l.at[1]).sum::<f64>() / k];
        out.push(Light {
            at,
            bbox: ls.iter().map(|l| l.bbox).fold(first.bbox, union),
            tags,
            heads_drawn: ls.iter().map(|l| l.heads_drawn).max().unwrap_or(1),
            mount_ft: ls.iter().find_map(|l| l.mount_ft),
            heads_at: ls.iter().map(|l| l.at).collect(),
            ..(*first).clone()
        });
    }
    out
}

/// A type mark as a schedule keys it: the brackets and quote marks it may be printed in aside,
/// upper case (`(A1)` and `"A1"` are `A1`). A plan's tags and a schedule's rows match by it.
pub(crate) fn mark_key(v: &str) -> String {
    v.trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}'))
        .trim()
        .to_ascii_uppercase()
}

/// A luminaire tag as a site plan prints it: its mark key ([`mark_key`]), the heads a count before
/// it gives (`(2)S1`, `2-S1`: `tag_heads_source`) and the mounting height after an `@` (`S1 @ 25'`).
/// None when the text is more than a tag (a sentence's `@`).
pub(crate) fn site_tag(v: &str) -> Option<(String, Option<usize>, Option<f64>)> {
    let up = foot_marks(v.trim()).to_ascii_uppercase();
    if up.is_empty() || up.chars().count() > 24 {
        return None;
    }
    let (left, right) = match up.split_once('@') {
        Some((l, r)) => (l.trim(), Some(r.trim())),
        None => (up.as_str(), None),
    };
    // `@ 25'`: a height and nothing else after it.
    let mount = match right {
        Some(r) => {
            let mut toks = r.split_whitespace();
            let first = toks.next()?;
            let ft = feet_token(first).or_else(|| feet_cell(first).filter(|_| first.contains('\'')))?;
            if toks.next().is_some() {
                return None;
            }
            Some(ft)
        }
        None => None,
    };
    if left.contains(' ') && right.is_none() {
        return None;
    }
    let left = left.split_whitespace().collect::<String>();
    // `(2)S1`, `2-S1`, `2S1`? Only a bracketed or dashed count: `2S1` may be the mark itself.
    let max = rules().max_heads.max(1);
    let (heads, rest) = if let Some(after) = left.strip_prefix('(') {
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        match after.get(digits.len()..).and_then(|x| x.strip_prefix(')')) {
            Some(rest) if !digits.is_empty() && !rest.is_empty() => (digits.parse::<usize>().ok().filter(|n| (1..=max).contains(n)), rest),
            _ => (None, left.as_str()),
        }
    } else {
        let digits: String = left.chars().take_while(char::is_ascii_digit).collect();
        match left.get(digits.len()..).and_then(|x| x.strip_prefix('-')) {
            Some(rest) if !digits.is_empty() && !rest.is_empty() && rest.chars().any(|c| c.is_ascii_alphabetic()) => {
                (digits.parse::<usize>().ok().filter(|n| (1..=max).contains(n)), rest)
            }
            _ => (None, left.as_str()),
        }
    };
    let key = mark_key(rest);
    (!key.is_empty()).then_some((key, heads, mount))
}

/// What a luminaire schedule's mounting cell says by its code (`PL`, `WS`, `CS`, `R`): `Some(true)`
/// on a pole, `Some(false)` on the building, None when it can't tell (`mount_codes`).
pub(crate) fn mount_code(install: &str) -> Option<bool> {
    let r = rules();
    let mut any = None;
    for tok in install.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '/').filter(|w| !w.is_empty()).take(8) {
        let tok = tok.trim_matches('/');
        if r.mount_codes.pole.iter().any(|x| x == tok) {
            return Some(true);
        }
        // A code of building letters (`WS` wall surface, `CS` ceiling surface, `R` recessed).
        let letters = tok.chars().count();
        if (1..=r.mount_codes.max_letters.max(1)).contains(&letters)
            && tok.chars().all(|c| c.is_ascii_alphabetic())
            && tok.chars().all(|c| r.mount_codes.building_letters.iter().any(|x| x.starts_with(c) && x.chars().count() == 1))
        {
            any = Some(false);
        }
    }
    any
}

// ---------------- reading one sheet ----------------

/// A closed shape on a sheet: a symbol, a pad, an outline.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub handle: Handle,
    pub layer: String,
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub pts: Vec<[f64; 2]>,
}

impl Shape {
    fn size(&self) -> f64 {
        (self.max[0] - self.min[0]).max(self.max[1] - self.min[1])
    }
    fn bbox(&self) -> [f64; 4] {
        [self.min[0], self.min[1], self.max[0], self.max[1]]
    }
}

/// A straight piece of a drawn line, its layer by index.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seg {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub layer: usize,
}

/// A luminaire its type tag marks: where its symbol is (sheet units).
#[derive(Clone, Debug)]
pub(crate) struct Light {
    /// Its type mark (empty: a symbol only its circuit tags).
    pub mark: String,
    pub at: [f64; 2],
    pub bbox: [f64; 4],
    pub symbol: Option<Handle>,
    /// The circuit tag printed by it in place of a type mark (`LP-7`).
    pub circuit: Option<String>,
    /// The heads its symbol draws round one pole (1 when it draws one, or can't tell).
    pub heads_drawn: usize,
    /// The type tags printed at this one symbol (a pole's two heads tagged one by one).
    pub tags: usize,
    /// Labelled existing (`EXISTING`, `(E)`): not new work.
    pub existing: bool,
    /// The heads its tag prints before the mark (`(2)S1`: two heads on this pole).
    pub tagged_heads: Option<usize>,
    /// The heads' mounting height above grade its tag prints after the mark (`S1 @ 25'`), ft.
    pub mount_ft: Option<f64>,
    /// Where that height was printed when not on its own tag (the sheet's other view's tags).
    pub mount_from: Option<String>,
    /// Where each of its heads' tags stands when lights drawn one by one were made one pole's
    /// ([`one_pole_heads`]); empty: only this one.
    pub heads_at: Vec<[f64; 2]>,
}

/// A panel circuit tag (`LP-7`) on the sheet.
#[derive(Clone, Debug)]
pub(crate) struct CircuitTag {
    pub label: String,
    pub bbox: [f64; 4],
}

/// Site equipment a label names, at its symbol.
#[derive(Clone, Debug)]
pub(crate) struct Equip {
    pub kind: String,
    pub label: String,
    pub bbox: [f64; 4],
    pub symbol: Handle,
    pub utility: bool,
    pub height_in: f64,
    /// The circuit tags printed by it (`LP-11`).
    pub circuits: Vec<String>,
    /// The box size (in) its label or key note prints (`17"X30"`).
    pub noted_in: Option<[f64; 2]>,
    /// Where its kind and size were told (a box's key note, the label it is tied to).
    pub told_by: Option<String>,
    /// What a box serves: the equipment label or key note it is tied to (a sign's junction box).
    pub serves: Option<String>,
}

/// What the box marks on a sheet came to (Q6901): one box per drawn symbol, the rest counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BoxMarks {
    /// Box marks read (`J`, `PB`, `HH` standing alone on the plan).
    pub read: usize,
    /// Boxes built, one per drawn symbol.
    pub built: usize,
    /// Marks whose only outline by them is no box symbol's size (a dot, a landscape island, a
    /// curb) or a hatch's piece: not built.
    pub refused: usize,
    /// Marks with no closed shape by them: not built.
    pub bare: usize,
    /// Marks in a legend's or schedule's row: no box.
    pub legend: usize,
    /// Marks at a symbol another mark already built.
    pub same_symbol: usize,
}

/// A conduit note and where its lines are.
#[derive(Clone, Debug)]
pub(crate) struct Note {
    pub callout: Callout,
    pub bbox: [f64; 4],
}

/// What one site sheet draws (sheet units).
#[derive(Clone, Debug, Default)]
pub(crate) struct SiteRead {
    pub sheet: String,
    /// Its usual text height: the yardstick of every reach.
    pub h: f64,
    /// Closed outlines that may be the building's, largest first, and whether their layer names
    /// the building.
    pub outlines: Vec<(Vec<[f64; 2]>, bool)>,
    pub lights: Vec<Light>,
    pub tags: Vec<CircuitTag>,
    pub equipment: Vec<Equip>,
    pub notes: Vec<Note>,
    pub segs: Vec<Seg>,
    /// The closed shapes' edges (a building drawn as closed pieces is linework too), layer
    /// unknown.
    pub edges: Vec<Seg>,
    pub layers: Vec<String>,
    /// Labels naming equipment with no symbol by them.
    pub unplaced_labels: Vec<String>,
    /// Luminaires and site equipment labelled existing, left out (not new work).
    pub existing: usize,
    /// Type marks with no symbol by them (a legend's or schedule's row, a note's mention): no
    /// luminaire.
    pub unmarked: usize,
    /// The view area read (`[x0, y0, x1, y1]`).
    pub area: [f64; 4],
    /// The sheet's drawing units per foot its real-world limits were measured in, and how they
    /// were found (Q6443).
    pub upf: f64,
    pub feet: String,
    /// A photometric plan's view beside the site plan on its sheet (`views_source`): a pole of
    /// its within `same_pole_ft` of one of its type already built is that pole.
    pub photometric_view: bool,
    /// What its box marks came to.
    pub boxes: BoxMarks,
}

pub(crate) fn bbox_of(pts: &[[f64; 2]]) -> [f64; 4] {
    pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
        [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
    })
}

pub(crate) fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub(crate) fn centre(b: &[f64; 4]) -> [f64; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

pub(crate) fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far `p` is from the box (0 inside).
pub(crate) fn gap(b: &[f64; 4], p: [f64; 2]) -> f64 {
    let dx = (b[0] - p[0]).max(p[0] - b[2]).max(0.0);
    let dy = (b[1] - p[1]).max(p[1] - b[3]).max(0.0);
    dx.hypot(dy)
}

/// How far apart two boxes are (0 when they touch).
pub(crate) fn box_gap(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
    dx.hypot(dy)
}

/// A text's box, turned with it (its length by its characters).
pub(crate) fn text_box(t: &TextItem) -> [f64; 4] {
    let n = t.value.trim().chars().count().max(1) as f64;
    let (h, len) = (t.height.max(0.0), n * 0.8 * t.height.max(0.0));
    let (c, s) = (t.rotation.cos(), t.rotation.sin());
    let p = [t.at.x, t.at.y];
    bbox_of(&[p, [p[0] + c * len, p[1] + s * len], [p[0] - s * h, p[1] + c * h], [p[0] + c * len - s * h, p[1] + s * len + c * h]])
}

pub(crate) fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if l2 <= 1e-18 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + t * dx, a[1] + t * dy])
}

/// The point on a closed polygon's edge nearest `p`.
pub(crate) fn nearest_on(poly: &[[f64; 2]], p: [f64; 2]) -> Option<[f64; 2]> {
    let n = poly.len();
    let mut best: Option<(f64, [f64; 2])> = None;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 <= 1e-18 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) };
        let q = [a[0] + t * dx, a[1] + t * dy];
        let d = dist(p, q);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, q));
        }
    }
    best.map(|(_, q)| q)
}

pub(crate) fn inside(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

pub(crate) fn poly_area(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let mut s = 0.0;
    for i in 0..n {
        if let (Some(a), Some(b)) = (poly.get(i), poly.get((i + 1) % n)) {
            s += a[0] * b[1] - b[0] * a[1];
        }
    }
    (s / 2.0).abs()
}

/// The usual height of a sheet's texts (their median).
pub(crate) fn usual_height(texts: &[TextItem]) -> f64 {
    let mut hs: Vec<f64> = texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
    hs.sort_by(f64::total_cmp);
    hs.get(hs.len() / 2).copied().unwrap_or(0.0)
}

/// The lines of a label or note: `i`'s line and those next above and below it, left-aligned
/// with it and as tall, in reading order.
fn block(texts: &[&TextItem], i: usize) -> Vec<usize> {
    let Some(first) = texts.get(i) else { return Vec::new() };
    let h = first.height.max(1e-9);
    let mut out = vec![i];
    for up in [true, false] {
        let mut cur = first.at;
        for _ in 0..MAX_LABEL_LINES {
            let next = texts.iter().enumerate().find(|(j, o)| {
                let dy = if up { o.at.y - cur.y } else { cur.y - o.at.y };
                !out.contains(j)
                    && (o.at.x - cur.x).abs() < h
                    && dy > 0.3 * h
                    && dy < 1.9 * h
                    && (o.height - h).abs() < 0.25 * h
                    && o.rotation.abs() < 0.01
            });
            match next {
                Some((j, o)) => {
                    if up {
                        out.insert(0, j);
                    } else {
                        out.push(j);
                    }
                    cur = o.at;
                }
                None => break,
            }
        }
    }
    out.truncate(MAX_LABEL_LINES * 2 + 1);
    out
}

/// The symbol by `near`: the nearest unused shape no larger than `max` within `reach`, with
/// its other pieces on its layer (a pole's circle by its head's box) within `join`: its box and
/// its pieces.
fn cluster_near(
    shapes: &[Shape],
    used: &BTreeSet<Handle>,
    near: &[f64; 4],
    reach: f64,
    join: f64,
    max: f64,
    skip: &dyn Fn(&Shape) -> bool,
) -> Option<([f64; 4], Vec<Handle>)> {
    let s = shapes
        .iter()
        .filter(|s| s.size() <= max && !skip(s) && !used.contains(&s.handle))
        .map(|s| (s, box_gap(near, &s.bbox())))
        .filter(|(_, g)| *g <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s)?;
    let mut bb = s.bbox();
    let mut members = vec![s.handle];
    for _ in 0..12 {
        let more = shapes.iter().find(|o| {
            let grown = union(bb, o.bbox());
            !members.contains(&o.handle)
                && o.layer == s.layer
                && (grown[2] - grown[0]).max(grown[3] - grown[1]) <= max
                && !used.contains(&o.handle)
                && box_gap(&bb, &o.bbox()) <= join
        });
        match more {
            Some(o) => {
                bb = union(bb, o.bbox());
                members.push(o.handle);
            }
            None => break,
        }
    }
    Some((bb, members))
}

/// A label's lines: `i`'s, the lines over it that run into it (none ending a sentence or asking
/// for work), and those under it while it runs on (a line ending `.` ends it).
fn label_lines(texts: &[&TextItem], i: usize, action: &[String]) -> Vec<usize> {
    let all = block(texts, i);
    let at = all.iter().position(|j| *j == i).unwrap_or(0);
    let text = |j: usize| texts.get(j).map(|t| t.value.trim().to_ascii_uppercase()).unwrap_or_default();
    let mut start = at;
    while let Some(k) = start.checked_sub(1) {
        let up = all.get(k).map(|j| text(*j)).unwrap_or_default();
        if up.ends_with('.') || up.ends_with(':') || has_any(&up, action) {
            break;
        }
        start = k;
    }
    let mut end = at;
    while !all.get(end).map(|j| text(*j)).unwrap_or_default().ends_with('.') {
        let Some(next) = all.get(end + 1).map(|j| text(*j)) else { break };
        if has_any(&next, action) {
            break;
        }
        end += 1;
    }
    all.get(start..=end).map(<[usize]>::to_vec).unwrap_or_else(|| vec![i])
}

/// Where a label's leader ends: the line that starts at the label (within `reach` of its box),
/// followed piece by piece where its pieces meet (within `touch`), to its far end.
pub(crate) fn leader_end(segs: &[Seg], bbox: &[f64; 4], reach: f64, touch: f64) -> Option<[f64; 2]> {
    let (mut cur, mut far) = segs.iter().enumerate().find_map(|(i, sg)| {
        let (ga, gb) = (gap(bbox, sg.a), gap(bbox, sg.b));
        if ga <= reach && gb > reach {
            Some((i, sg.b))
        } else if gb <= reach && ga > reach {
            Some((i, sg.a))
        } else {
            None
        }
    })?;
    let mut seen = vec![cur];
    for _ in 0..8 {
        let next = segs.iter().enumerate().find(|(j, sg)| !seen.contains(j) && (dist(sg.a, far) <= touch || dist(sg.b, far) <= touch));
        let Some((j, sg)) = next else { break };
        far = if dist(sg.a, far) <= touch { sg.b } else { sg.a };
        cur = j;
        seen.push(cur);
    }
    (gap(bbox, far) > reach).then_some(far)
}

fn in_area(area: &[f64; 4], p: [f64; 2]) -> bool {
    p[0] >= area[0].min(area[2]) && p[0] <= area[0].max(area[2]) && p[1] >= area[1].min(area[3]) && p[1] <= area[1].max(area[3])
}

/// The views of a trade's site sheet to read one by one (`views_source`): when the sheet prints two
/// or more plan views at a scale (each its own block of linework, none overlapping another) whose
/// luminaire tags the schedule types, each view's area within `area` and whether its title names
/// a photometric plan (`photometric_view_words`); the site plans first. None: the sheet is read
/// whole.
/// Whether a sheet or view title names a photometric plan (`photometric_view_words`).
pub(crate) fn photometric_title(title: &str) -> bool {
    has_any(&title.to_ascii_uppercase(), &rules().photometric_view_words)
}

/// One luminaire placed on its level's plan, for [`photometric_copies`]: its mark, its level (as
/// the caller keys levels: one key a level), where it is (drawing units) and whether it was read
/// off a photometric plan.
#[derive(Debug, Clone)]
pub(crate) struct PlacedLight<'a> {
    pub mark: &'a str,
    pub level: &'a str,
    pub at: [f64; 2],
    pub photometric: bool,
}

/// The photometric plans' luminaires that are copies of the lighting plans' (Q6888), by index,
/// each with why: a photometric plan is the lighting designer's reference copy for the light
/// calculation, so it adds only a luminaire no lighting plan of the building covers. One is a
/// copy when a lighting plan's luminaire of its mark is within `photometric_same_fixture_ft` of
/// it (of any mark, where it prints none), or when it lies inside its level's walls (`inside`)
/// on a level a lighting plan places luminaires on. A level no lighting plan covers keeps its
/// photometric luminaires; so does one outside the walls with no lighting plan's copy by it
/// (a site wall pack only the photometric plan draws). `upf`: drawing units a foot.
pub(crate) fn photometric_copies(lights: &[PlacedLight<'_>], inside: &dyn Fn(&str, [f64; 2]) -> bool, upf: f64) -> Vec<(usize, String)> {
    let reach = rules().photometric_same_fixture_ft.max(0.0) * if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let key = |m: &str| mark_key(m);
    let plan: Vec<&PlacedLight<'_>> = lights.iter().filter(|l| !l.photometric).collect();
    let mut out = Vec::new();
    for (i, p) in lights.iter().enumerate().filter(|(_, l)| l.photometric) {
        let mine: Vec<&&PlacedLight<'_>> = plan.iter().filter(|l| l.level == p.level).collect();
        if mine.is_empty() {
            continue;
        }
        let pk = key(p.mark);
        let dist = |l: &PlacedLight<'_>| ((l.at[0] - p.at[0]).powi(2) + (l.at[1] - p.at[1]).powi(2)).sqrt();
        let near = mine
            .iter()
            .filter(|l| pk.is_empty() || key(l.mark) == pk)
            .map(|l| (dist(l), l.mark))
            .filter(|(d, _)| d.is_finite() && *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, mark)) = near {
            let u = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
            out.push((i, format!("a photometric plan's copy of the lighting plan's {mark} {:.1} ft from it: the same fixture, built once", d / u)));
        } else if inside(p.level, p.at) {
            out.push((
                i,
                "a photometric plan's copy inside the building, which its level's lighting plan covers: built from the lighting plan only"
                    .to_string(),
            ));
        }
    }
    out
}

pub(crate) fn site_views(page: &Drawing, area: [f64; 4], lum_types: &BTreeSet<String>) -> Vec<([f64; 4], bool)> {
    let texts: Vec<TextItem> =
        cadaddy_mepfix::sheet_facts::texts_with_tags(page).into_iter().take(MAX_TEXTS).filter(|t| in_area(&area, [t.at.x, t.at.y])).collect();
    let keys: BTreeSet<String> = lum_types.iter().map(|t| mark_key(t)).filter(|k| !k.is_empty()).collect();
    let (ax0, ax1, ay0, ay1) = (area[0].min(area[2]), area[0].max(area[2]), area[1].min(area[3]), area[1].max(area[3]));
    let mut out: Vec<([f64; 4], bool)> = Vec::new();
    for v in cadaddy_mepfix::sheet_facts::view_titles(page, &texts).into_iter().take(MAX_OUTLINES) {
        let Some(reg) = v.region.filter(|_| !v.not_to_scale) else { continue };
        let b = [reg[0].min(reg[2]).max(ax0), reg[1].min(reg[3]).max(ay0), reg[0].max(reg[2]).min(ax1), reg[1].max(reg[3]).min(ay1)];
        if !(b[2] > b[0] && b[3] > b[1]) {
            continue;
        }
        let tagged = texts.iter().any(|t| in_area(&b, [t.at.x, t.at.y]) && site_tag(&t.value).is_some_and(|(k, ..)| keys.contains(&k)));
        if tagged {
            out.push((b, photometric_title(&v.title)));
        }
    }
    let apart =
        out.iter().enumerate().all(|(i, (a, _))| out.iter().skip(i + 1).all(|(b, _)| a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]));
    if out.len() < 2 || !apart {
        return Vec::new();
    }
    out.sort_by_key(|(_, photometric)| *photometric);
    out
}

/// A sheet's photometric plan laid onto the site plan printed beside it (`views_source`): the two
/// draw one site at one scale, so the photometric plan is the site plan moved by one shift, the
/// one most of its luminaires agree on (each same-type pair a vote; at least two must agree within
/// `same_pole_ft`). Each photometric pole then is the site plan's pole of its type within
/// `same_pole_ft` (nearest first, each once): its printed height and its heads (one tag a head)
/// go to that pole; one the site plan doesn't draw is added where the photometric plan puts it.
/// The shift and the poles matched and added; None: the views don't agree (not laid).
pub(crate) fn merge_view(site: &mut SiteRead, photo: &SiteRead, view: &str) -> Option<([f64; 2], usize, usize)> {
    const MAX_VOTERS: usize = 60;
    let r = rules();
    let tol = r.same_pole_ft.max(3.0) * site.upf;
    if !(tol.is_finite() && tol > 0.0) {
        return None;
    }
    let usable = |l: &&Light| !l.mark.is_empty() && !l.existing;
    // Another sheet's photometric plan may be drawn in its own units: its feet in the site plan's.
    let k = if site.upf.is_finite() && site.upf > 0.0 && photo.upf.is_finite() && photo.upf > 0.0 { site.upf / photo.upf } else { 1.0 };
    let scaled: Vec<Light> = photo
        .lights
        .iter()
        .take(MAX_ITEMS)
        .map(|l| Light {
            at: [l.at[0] * k, l.at[1] * k],
            bbox: [l.bbox[0] * k, l.bbox[1] * k, l.bbox[2] * k, l.bbox[3] * k],
            heads_at: l.heads_at.iter().map(|p| [p[0] * k, p[1] * k]).collect(),
            ..l.clone()
        })
        .collect();
    let photo = &scaled;
    let a: Vec<(usize, &Light)> = site.lights.iter().enumerate().filter(|(_, l)| usable(l)).take(MAX_VOTERS).collect();
    let b: Vec<&Light> = photo.iter().filter(usable).take(MAX_VOTERS).collect();
    let agree = |t: [f64; 2]| -> (usize, f64) {
        let mut n = 0;
        let mut off = 0.0;
        for y in &b {
            let p = [y.at[0] - t[0], y.at[1] - t[1]];
            if let Some(d) = a.iter().filter(|(_, x)| x.mark == y.mark).map(|(_, x)| dist(x.at, p)).filter(|d| *d <= tol).reduce(f64::min) {
                n += 1;
                off += d;
            }
        }
        (n, off)
    };
    let mut best: Option<([f64; 2], usize, f64)> = None;
    for (_, x) in &a {
        for y in b.iter().filter(|y| y.mark == x.mark) {
            let t = [y.at[0] - x.at[0], y.at[1] - x.at[1]];
            let (n, off) = agree(t);
            if best.is_none_or(|(_, bn, bo)| n > bn || (n == bn && off < bo)) {
                best = Some((t, n, off));
            }
        }
    }
    let (t, n, _) = best?;
    if n < 2 {
        return None;
    }
    // Each photometric pole its nearest site plan pole of its type (pairs nearest first).
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (j, y) in photo.iter().enumerate().filter(|(_, l)| usable(l)).take(MAX_ITEMS) {
        let p = [y.at[0] - t[0], y.at[1] - t[1]];
        for (i, x) in site.lights.iter().enumerate().filter(|(_, l)| usable(l)) {
            let d = dist(x.at, p);
            if x.mark == y.mark && d <= tol {
                pairs.push((d, i, j));
            }
        }
    }
    pairs.sort_by(|p, q| p.0.total_cmp(&q.0));
    let (mut seen_i, mut seen_j) = (BTreeSet::new(), BTreeSet::new());
    let mut matched = 0;
    for (_, i, j) in pairs {
        if seen_i.contains(&i) || seen_j.contains(&j) {
            continue;
        }
        seen_i.insert(i);
        seen_j.insert(j);
        let (Some(x), Some(y)) = (site.lights.get_mut(i), photo.get(j)) else { continue };
        if x.mount_ft.is_none()
            && let Some(m) = y.mount_ft
        {
            x.mount_ft = Some(m);
            x.mount_from = Some(format!("the photometric plan beside it ({view}), its tag of that pole,"));
        }
        // A photometric plan tags each head: its tags at the pole are its heads.
        if x.tagged_heads.is_none() && y.tags > 1 {
            x.tags = x.tags.max(y.tags);
        }
        matched += 1;
    }
    // Only the types the site plan draws are its poles; another type the photometric plan alone
    // tags (a wall pack, a canopy light) is the building's plans'.
    let site_types: BTreeSet<String> = site.lights.iter().filter(|l| usable(l)).map(|l| l.mark.clone()).collect();
    let mut added = 0;
    for (j, y) in photo.iter().enumerate().filter(|(_, l)| usable(l)) {
        if seen_j.contains(&j) || site.lights.len() >= MAX_ITEMS || !site_types.contains(&y.mark) {
            continue;
        }
        let shift = |p: [f64; 2]| [p[0] - t[0], p[1] - t[1]];
        site.lights.push(Light {
            at: shift(y.at),
            bbox: [y.bbox[0] - t[0], y.bbox[1] - t[1], y.bbox[2] - t[0], y.bbox[3] - t[1]],
            heads_at: y.heads_at.iter().map(|p| shift(*p)).collect(),
            symbol: None,
            mount_from: y.mount_ft.map(|_| format!("the photometric plan ({view}), its tag")),
            ..y.clone()
        });
        added += 1;
    }
    Some((t, matched, added))
}

/// One site sheet read: `page` is its drawing (sheet units), `area` its view (off its border and
/// title block), `lum_types` the luminaire types the set's fixture schedule lists, `upf` drawing
/// units per foot.
pub(crate) fn read(sheet: &str, page: &Drawing, area: [f64; 4], lum_types: &BTreeSet<String>, upf: f64) -> SiteRead {
    let r = rules();
    // (not the OCR's readings kept for review: a lone letter misread off a hatch is no label)
    let all = cadaddy_mepfix::sheet_facts::mark_texts(page);
    let texts: Vec<&TextItem> = all.iter().take(MAX_TEXTS).filter(|t| in_area(&area, [t.at.x, t.at.y]) && !t.value.trim().is_empty()).collect();
    let owned: Vec<TextItem> = texts.iter().map(|t| (*t).clone()).collect();
    let h = usual_height(&owned);
    let mut out = SiteRead { sheet: sheet.to_string(), h, area, ..SiteRead::default() };
    if !(h.is_finite() && h > 0.0) {
        return out;
    }
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    out.upf = upf;
    let touch = r.line_touch_h * h;
    // The sheet's shapes and line pieces.
    let mut shapes: Vec<Shape> = Vec::new();
    let mut outline_pool: Vec<(Vec<[f64; 2]>, f64, bool)> = Vec::new();
    let mut layer_ix: HashMap<String, usize> = HashMap::new();
    // The layers named for the building that draw a closed outline of it.
    let mut outlined: BTreeSet<String> = BTreeSet::new();
    let text_layer = |l: &str| r.text_layers.iter().any(|x| x.eq_ignore_ascii_case(l));
    for e in page.model.iter().take(MAX_SHAPES * 4) {
        if shapes.len() >= MAX_SHAPES || out.segs.len() >= MAX_SEGS {
            break;
        }
        let layer = e.common.layer.as_str();
        if text_layer(layer) {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(page, e, 0);
        if b.is_empty() || !(b.min.x.is_finite() && b.min.y.is_finite() && b.max.x.is_finite() && b.max.y.is_finite()) {
            continue;
        }
        let bb = [b.min.x, b.min.y, b.max.x, b.max.y];
        if !in_area(&area, centre(&bb)) {
            continue;
        }
        let size = (bb[2] - bb[0]).max(bb[3] - bb[1]);
        // The outline OCR read as lettering keeps its strokes on its own layer: a glyph's are
        // text, a symbol it took for one (a pad's square) is still drawn.
        let glyph = layer.eq_ignore_ascii_case(&r.glyph_layer);
        if glyph && size < r.glyph_max_h * h {
            continue;
        }
        let mut shape = |pts: Vec<[f64; 2]>| {
            shapes.push(Shape { handle: e.handle, layer: layer.to_string(), min: [bb[0], bb[1]], max: [bb[2], bb[3]], pts });
        };
        match &e.kind {
            EntityKind::LwPolyline(p) => {
                let pts: Vec<[f64; 2]> = p.vertices.iter().take(10_000).map(|v| [v.p.x, v.p.y]).collect();
                let n = pts.len();
                let diag = (bb[2] - bb[0]).hypot(bb[3] - bb[1]);
                let ends_meet = match (pts.first(), pts.last()) {
                    (Some(a), Some(z)) => n >= 4 && dist(*a, *z) <= touch.max(0.1 * diag),
                    _ => false,
                };
                if (p.closed && n >= 3) || ends_meet {
                    let a = poly_area(&pts);
                    if n >= 4 && a >= (15.0 * h).powi(2) && outline_pool.len() < MAX_OUTLINES * 20 {
                        let up = layer.to_ascii_uppercase();
                        let named = words_of(&up).iter().any(|w| r.building_layer_words.iter().any(|x| x == w));
                        if named {
                            outlined.insert(layer.to_string());
                        }
                        outline_pool.push((pts.clone(), a, named));
                    }
                    if out.edges.len() < MAX_SEGS {
                        out.edges.extend(pts.iter().zip(pts.iter().cycle().skip(1)).take(n).map(|(a, b)| Seg { a: *a, b: *b, layer: usize::MAX }));
                    }
                    shape(pts);
                } else if !glyph {
                    let mut pieces = Vec::new();
                    super::gridtable::entity_segments(&e.kind, &mut pieces);
                    let li = layer_ix.len();
                    let li = *layer_ix.entry(layer.to_string()).or_insert(li);
                    out.segs.extend(pieces.into_iter().map(|(a, b)| Seg { a: [a.x, a.y], b: [b.x, b.y], layer: li }));
                }
            }
            EntityKind::Line(l) if !glyph => {
                let li = layer_ix.len();
                let li = *layer_ix.entry(layer.to_string()).or_insert(li);
                out.segs.push(Seg { a: [l.a.x, l.a.y], b: [l.b.x, l.b.y], layer: li });
            }
            EntityKind::Circle(_) | EntityKind::Insert(_) => shape(Vec::new()),
            _ => {}
        }
    }
    let mut layers: Vec<(String, usize)> = layer_ix.into_iter().collect();
    layers.sort_by_key(|(_, i)| *i);
    out.layers = layers.into_iter().map(|(l, _)| l).collect();
    // A building drawn in pieces on a layer named for it (each wall, door and light its own line;
    // no closed outline of its own, Q6597): the extent of that layer's linework, square to its
    // lines' main direction, is an outline it may be.
    for (li, name) in out.layers.iter().enumerate() {
        let up = name.to_ascii_uppercase();
        if outlined.contains(name) || !words_of(&up).iter().any(|w| r.building_layer_words.iter().any(|x| x == w)) {
            continue;
        }
        let mine: Vec<&Seg> = out.segs.iter().filter(|g| g.layer == li).collect();
        let shape_pts: Vec<[f64; 2]> = shapes.iter().filter(|sh| sh.layer == *name).flat_map(|sh| sh.pts.iter().copied()).collect();
        if mine.len() < 4 {
            continue;
        }
        let (mut c, mut sn) = (0.0, 0.0);
        for g in &mine {
            let (dx, dy) = (g.b[0] - g.a[0], g.b[1] - g.a[1]);
            let l = dx.hypot(dy);
            if l > 0.0 {
                let t = dy.atan2(dx) * 4.0;
                c += l * t.cos();
                sn += l * t.sin();
            }
        }
        let theta = sn.atan2(c) / 4.0;
        let turn = |p: [f64; 2], a: f64| [a.cos() * p[0] - a.sin() * p[1], a.sin() * p[0] + a.cos() * p[1]];
        let all: Vec<[f64; 2]> = mine.iter().flat_map(|g| [g.a, g.b]).chain(shape_pts).map(|p| turn(p, -theta)).collect();
        let b = bbox_of(&all);
        let rect: Vec<[f64; 2]> = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].iter().map(|p| turn(*p, theta)).collect();
        let a = poly_area(&rect);
        if a.is_finite() && a >= (15.0 * h).powi(2) && outline_pool.len() < MAX_OUTLINES * 20 {
            outline_pool.push((rect, a, true));
        }
    }
    // The building outlines: those on a layer named for the building first, then the largest.
    outline_pool.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.total_cmp(&a.1)));
    out.outlines = outline_pool.into_iter().take(MAX_OUTLINES).map(|(p, _, named)| (p, named)).collect();
    let symbol_max = r.symbol_max_ft * upf;
    // A hatch's or a pattern's pieces are no symbols (a landscape bed read as pull boxes).
    let patterned = patterned_shapes(&shapes, r.pattern_min, r.pattern_reach, symbol_max);
    let big = |s: &Shape| out.outlines.iter().any(|(o, _)| o.len() == s.pts.len() && o.first() == s.pts.first()) || patterned.contains(&s.handle);
    // The luminaires: each type tag the fixture schedule lists, at the symbol by it. A legend's
    // or schedule's row, or a mark with no symbol by it, is no luminaire; a second tag at a
    // symbol already found is another head on its pole.
    let (reach, join) = (r.symbol_reach_h * h, r.symbol_join_h * h);
    let mut used: BTreeSet<Handle> = BTreeSet::new();
    // The schedule's types by their key: a tag printed `(A1)` or `S1 @ 25'` is the row's.
    let by_key: BTreeMap<String, &String> = lum_types.iter().map(|t| (mark_key(t), t)).filter(|(k, _)| !k.is_empty()).collect();
    // A tag of a schedule type, read as printed or without the quotes, brackets or sub-tag it
    // may be wrapped in (`(ZX1)`, Q6745).
    let tag_of = |v: &str| {
        let of_set = |v: &str| site_tag(v).filter(|(k, ..)| by_key.contains_key(k));
        of_set(v).or_else(|| of_set(cadaddy_walk3d::marks::bare_mark(v)))
    };
    // A type's tags share a text size: one much smaller than its others is a stray letter
    // (`tag_size_min`), no tag of it.
    let mut sizes: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for t in &texts {
        if let Some((k, ..)) = tag_of(&t.value) {
            sizes.entry(k).or_default().push(t.height);
        }
    }
    let usual: BTreeMap<String, f64> = sizes
        .into_iter()
        .filter(|(_, v)| v.len() >= 3)
        .filter_map(|(k, mut v)| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().map(|m| (k, m))
        })
        .collect();
    for t in &texts {
        if out.lights.len() >= MAX_ITEMS {
            break;
        }
        let Some((key, tagged_heads, mount_ft)) = tag_of(&t.value) else {
            continue;
        };
        if usual.get(&key).is_some_and(|u| t.height < r.tag_size_min * u) {
            out.unmarked += 1;
            continue;
        }
        let Some(mark) = by_key.get(&key).map(|ty| (*ty).clone()) else { continue };
        if legend_row(&texts, t, r.legend_row_chars) {
            out.unmarked += 1;
            continue;
        }
        let tb = text_box(t);
        if let Some(l) = out
            .lights
            .iter_mut()
            .filter(|l| l.mark == mark && l.symbol.is_some() && box_gap(&tb, &l.bbox) <= 2.0 * join)
            .min_by(|a, b| box_gap(&tb, &a.bbox).total_cmp(&box_gap(&tb, &b.bbox)))
        {
            l.tags += 1;
            l.mount_ft = l.mount_ft.or(mount_ft);
            continue;
        }
        match cluster_near(&shapes, &used, &tb, reach, join, symbol_max, &big) {
            Some((bb, members)) => {
                let symbol = members.first().copied();
                let heads = heads_drawn(&shapes, &members, r.max_heads);
                let existing = labelled_existing(&texts, &union(bb, tb), 3.0 * h);
                used.extend(members);
                out.lights.push(Light {
                    mark,
                    at: centre(&bb),
                    bbox: bb,
                    symbol,
                    circuit: None,
                    heads_drawn: heads,
                    tags: 1,
                    existing,
                    tagged_heads,
                    mount_ft,
                    mount_from: None,
                    heads_at: Vec::new(),
                });
            }
            None => out.unmarked += 1,
        }
    }
    out.lights = one_pole_heads(std::mem::take(&mut out.lights), r.head_spread_ft * upf, r.max_heads);
    // The boxes their marks name (`J`, `PB`, `HH`, Q6901): each at the one small closed shape its
    // mark sits in or touches, never a cluster of the linework round it; its kind and size told
    // by its key note or the label it is tied to after the labels are read.
    // The sheet's key note lists: their notes are no labels at a symbol (a note naming a handhole
    // is told to the box its number marks).
    let key_lists = super::keynotes::any_lists(&all);
    let in_list = |t: &TextItem| key_lists.iter().any(|l| in_area(&l.area, [t.at.x, t.at.y]));
    let bx = &r.boxes;
    let mut legend_rows: BTreeSet<usize> = BTreeSet::new();
    let (box_min, box_max) = ((bx.symbol_min_in / 12.0 * upf).max(bx.symbol_min_h * h), (bx.symbol_max_ft * upf).max(bx.symbol_max_h * h));
    for t in &texts {
        let mark = t.value.trim().to_ascii_uppercase();
        let Some(kind) = bx.kind_of(&mark) else { continue };
        if out.equipment.len() >= MAX_ITEMS {
            break;
        }
        out.boxes.read += 1;
        if in_list(t) || legend_row(&texts, t, r.legend_row_chars) {
            out.boxes.legend += 1;
            // Its row's description (`JUNCTION BOX`) is no label at a symbol either.
            let tb = text_box(t);
            legend_rows.extend(
                texts
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| (o.at.y - t.at.y).abs() < 0.5 * t.height && o.at.x > tb[2] - 0.1 * t.height && o.at.x - tb[2] < 6.0 * t.height)
                    .map(|(j, _)| j),
            );
            continue;
        }
        let tb = text_box(t);
        let mid = centre(&tb);
        let touch = bx.touch_h * h;
        // The closed shapes it sits in or touches, the one holding it first, then the nearest.
        let mut by: Vec<(&Shape, bool, f64)> =
            shapes.iter().map(|s| (s, gap(&s.bbox(), mid) <= 0.0, box_gap(&tb, &s.bbox()))).filter(|(_, _, g)| *g <= touch).collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)).then(a.0.size().total_cmp(&b.0.size())));
        let fits = |s: &Shape| s.size() >= box_min && s.size() <= box_max && !big(s);
        let Some(&(sym, ..)) = by.iter().find(|(s, ..)| fits(s)) else {
            if by.is_empty() {
                out.boxes.bare += 1;
            } else {
                out.boxes.refused += 1;
            }
            continue;
        };
        if used.contains(&sym.handle) {
            out.boxes.same_symbol += 1;
            continue;
        }
        used.insert(sym.handle);
        let bb = sym.bbox();
        if labelled_existing(&texts, &union(bb, tb), 3.0 * h) {
            out.existing += 1;
            continue;
        }
        out.equipment.push(Equip {
            kind: kind.to_string(),
            label: mark,
            bbox: bb,
            symbol: sym.handle,
            utility: false,
            height_in: bx.size_of(kind).map_or(24.0, |k| k.height_in),
            circuits: Vec::new(),
            noted_in: None,
            told_by: None,
            serves: None,
        });
    }
    // The site equipment its labels name, at the symbol by each.
    let equip_words: BTreeSet<&str> = r.equipment.iter().flat_map(|k| k.words.iter().flat_map(|w| words_of(w))).collect();
    let mut labelled: BTreeSet<usize> = legend_rows;
    for (i, t) in texts.iter().enumerate() {
        if out.equipment.len() >= MAX_ITEMS || labelled.contains(&i) || in_list(t) {
            continue;
        }
        // A line with a word of an equipment's name (`MONUMENT` over `SIGN`): its label read.
        let up = t.value.to_ascii_uppercase();
        if !words_of(&up).iter().any(|w| equip_words.contains(*w)) {
            continue;
        }
        let lines = label_lines(&texts, i, &r.action_words);
        labelled.extend(lines.iter().copied());
        let label = lines.iter().filter_map(|j| texts.get(*j)).map(|x| x.value.trim()).collect::<Vec<_>>().join(" ");
        let label_up = label.to_ascii_uppercase();
        if label.chars().count() > r.label_max_chars || has_any(&label_up, &r.action_words) {
            continue;
        }
        let existing = says_existing(&label_up);
        let Some(kind) = r.equipment.iter().find(|k| has_any(&label_up, &k.words)) else { continue };
        let lb = lines.iter().filter_map(|j| texts.get(*j)).map(|x| text_box(x)).fold(text_box(t), union);
        let max_ft = if kind.max_ft > 0.0 { kind.max_ft.min(r.equipment_max_ft) } else { r.equipment_max_ft };
        // A box its label sizes (`4'X6' VAULT`) may be drawn as large.
        let noted_in = bx.size_of(&kind.kind).and_then(|_| noted_box_in(&label_up, bx.noted_max_ft * 12.0));
        let max_ft = noted_in.map_or(max_ft, |n| max_ft.max(n[0].max(n[1]) / 12.0 * 1.25));
        let fits = |s: &&Shape| {
            let size = s.size();
            size >= r.equipment_min_ft * upf && size <= max_ft * upf && !big(s) && !used.contains(&s.handle)
        };
        // Its leader's end first (a label beside the plan points at what it names), else the
        // nearest symbol by the label.
        let by_leader = leader_end(&out.segs, &lb, 1.5 * h, r.line_touch_h * h).and_then(|end| {
            let spot = [end[0], end[1], end[0], end[1]];
            shapes
                .iter()
                .filter(fits)
                .map(|s| (s, box_gap(&spot, &s.bbox())))
                .filter(|(_, g)| *g <= 2.0 * h)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(s, _)| s)
        });
        let symbol = by_leader.or_else(|| {
            shapes
                .iter()
                .filter(fits)
                .map(|s| (s, box_gap(&lb, &s.bbox())))
                .filter(|(_, g)| *g <= r.equipment_reach_h * h)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(s, _)| s)
        });
        match symbol {
            Some(s) if existing => {
                used.insert(s.handle);
                out.existing += 1;
            }
            Some(s) => {
                used.insert(s.handle);
                out.equipment.push(Equip {
                    kind: kind.kind.clone(),
                    label: label.chars().take(r.label_max_chars).collect(),
                    bbox: s.bbox(),
                    symbol: s.handle,
                    utility: has_any(&label_up, &r.utility_words),
                    height_in: kind.height_in,
                    circuits: Vec::new(),
                    told_by: noted_in.map(|_| format!("its label \"{}\"", label.chars().take(r.label_max_chars).collect::<String>())),
                    noted_in,
                    serves: None,
                });
            }
            None => out.unplaced_labels.push(label),
        }
    }
    // Each marked box told by its key note's marker by it (the note's kind and size) and tied to
    // the equipment labelled beside it (a sign's junction box), Q6901.
    let pull_kind = r.equipment.iter().find(|k| k.kind == "pull_box");
    let marked: Vec<usize> = (0..out.equipment.len()).filter(|k| out.equipment.get(*k).is_some_and(|q| bx.kind_of(&q.label).is_some())).collect();
    for k in marked {
        let Some(bb) = out.equipment.get(k).map(|q| q.bbox) else { continue };
        let note = key_lists
            .iter()
            .flat_map(|l| {
                texts.iter().filter(move |t| !in_area(&l.area, [t.at.x, t.at.y])).filter_map(move |t| {
                    let n = l.notes.iter().find(|n| n.number == t.value.trim())?;
                    let ok = t.height >= 0.6 * l.number_h && t.height <= 1.6 * l.number_h;
                    ok.then(|| (n, box_gap(&text_box(t), &bb)))
                })
            })
            .filter(|(_, g)| *g <= bx.keynote_reach_h * h)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n.clone());
        let device = out
            .equipment
            .iter()
            .filter(|o| bx.size_of(&o.kind).is_none())
            .map(|o| (o, box_gap(&o.bbox, &bb)))
            .filter(|(_, g)| *g <= bx.tie_reach_h * h)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(o, _)| o.label.clone());
        let Some(q) = out.equipment.get_mut(k) else { continue };
        if let Some(n) = note {
            let up = n.text.to_ascii_uppercase();
            let cite = format!("key note {}: {}", n.number, n.text.chars().take(r.label_max_chars).collect::<String>());
            if pull_kind.is_some_and(|pk| has_any(&up, &pk.words)) {
                q.kind = "pull_box".into();
                q.height_in = bx.size_of("pull_box").map_or(q.height_in, |s| s.height_in);
            } else if q.kind == "junction_box" {
                q.serves = Some(cite.clone());
            }
            q.noted_in = noted_box_in(&up, bx.noted_max_ft * 12.0);
            q.told_by = Some(cite);
        }
        if q.kind == "junction_box"
            && let Some(d) = device
        {
            q.serves = Some(d);
        }
    }
    out.boxes.built = out.equipment.iter().filter(|q| bx.kind_of(&q.label).is_some()).count();
    // The panel circuit tags: a column of them (a sign's three circuits) or a line of several is
    // one group. A group by a piece of site equipment (a sign, a box) gives it its circuits (side
    // by side by boxes side by side, each its own); one by a symbol no type mark names marks that
    // symbol (a site plan tagging its pole lights by their circuit): what its schedule's load is
    // says what it is.
    let tag_of = |t: &TextItem| -> Vec<(String, [f64; 4])> {
        let tb = text_box(t);
        let n = t.value.chars().count().max(1) as f64;
        let mut at = 0usize;
        let mut out = Vec::new();
        for tok in t.value.split(' ') {
            if let Some((label, _, _)) = circuit_label(tok) {
                // The token's share of the line's box.
                let (f0, f1) = (at as f64 / n, (at + tok.chars().count()) as f64 / n);
                let w = tb[2] - tb[0];
                out.push((label, [tb[0] + f0 * w, tb[1], tb[0] + f1 * w, tb[3]]));
            }
            at += tok.chars().count() + 1;
        }
        out
    };
    let mut grouped: BTreeSet<usize> = BTreeSet::new();
    for (i, t) in texts.iter().enumerate() {
        if out.tags.len() >= MAX_ITEMS || grouped.contains(&i) || tag_of(t).is_empty() {
            continue;
        }
        let members: Vec<usize> = block(&texts, i).into_iter().filter(|j| texts.get(*j).is_some_and(|x| !tag_of(x).is_empty())).collect();
        let labels: Vec<(String, [f64; 4])> = members.iter().filter_map(|j| texts.get(*j)).flat_map(|x| tag_of(x)).take(12).collect();
        grouped.extend(members.iter().copied());
        let Some(gb) = labels.iter().map(|(_, b)| *b).reduce(union) else { continue };
        let typed = out.lights.iter().any(|l| l.circuit.is_none() && box_gap(&gb, &l.bbox) <= reach);
        let mut near: Vec<(usize, f64)> =
            out.equipment.iter().enumerate().map(|(k, q)| (k, box_gap(&gb, &q.bbox))).filter(|(_, g)| *g <= reach).collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        let one_line = members.len() == 1 && labels.len() > 1;
        if one_line && near.len() >= labels.len() {
            // Boxes side by side under a line of tags: each tag its box, left to right.
            let mut boxes: Vec<usize> = near.iter().take(labels.len()).map(|(k, _)| *k).collect();
            boxes.sort_by(|a, b| {
                let x = |k: &usize| out.equipment.get(*k).map_or(0.0, |q| q.bbox[0] + q.bbox[2]);
                x(a).total_cmp(&x(b))
            });
            for ((label, _), k) in labels.iter().zip(boxes) {
                if let Some(q) = out.equipment.get_mut(k)
                    && !q.circuits.contains(label)
                {
                    q.circuits.push(label.clone());
                }
            }
        } else if let Some(q) = near.first().and_then(|(k, _)| out.equipment.get_mut(*k)) {
            for (label, _) in &labels {
                if !q.circuits.contains(label) && q.circuits.len() < 12 {
                    q.circuits.push(label.clone());
                }
            }
        } else if !typed
            && out.lights.len() < MAX_ITEMS
            && let Some((bb, parts)) = cluster_near(&shapes, &used, &gb, reach, join, symbol_max, &big)
        {
            let symbol = parts.first().copied();
            let heads = heads_drawn(&shapes, &parts, r.max_heads);
            used.extend(parts);
            let circuit = labels.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>().join(" ");
            let existing = labelled_existing(&texts, &union(bb, gb), 3.0 * h);
            out.lights.push(Light {
                mark: String::new(),
                at: centre(&bb),
                bbox: bb,
                symbol,
                circuit: Some(circuit),
                heads_drawn: heads,
                tags: 1,
                existing,
                tagged_heads: None,
                mount_ft: None,
                mount_from: None,
                heads_at: Vec::new(),
            });
        }
        for (label, _) in labels {
            out.tags.push(CircuitTag { label, bbox: gb });
        }
    }
    // The conduit notes (the underground readers' callouts) and where their lines are.
    for c in super::ugplan::callouts(sheet, &owned).into_iter().filter(|c| c.trade == "E").take(MAX_ITEMS) {
        let up = c.text.to_ascii_uppercase();
        let Some(first) = texts.iter().position(|t| {
            let v = t.value.trim().to_ascii_uppercase();
            v.chars().count() >= 6 && up.starts_with(&v)
        }) else {
            continue;
        };
        let bbox = block(&texts, first)
            .iter()
            .filter_map(|j| texts.get(*j))
            .filter(|x| up.contains(&x.value.trim().to_ascii_uppercase()))
            .map(|x| text_box(x))
            .fold(texts.get(first).map_or([0.0; 4], |t| text_box(t)), union);
        out.notes.push(Note { callout: c, bbox });
    }
    out
}

/// The pole lights a photometric plan labels (Q6787), at its printed scale (`upf` its drawing
/// units a foot): each label of `labels` (upper case, with the heads its arrangement gives) at the
/// heads drawn by it. A calculation program draws each head its own outline (often several
/// nested), the pole between them, the label beside: the nearest outline a luminaire's size within
/// reach of the label and its kind (same size) round it, as far as the arrangement's heads; the
/// pole at their centre. `skip`: where no pole is read (the table's sample symbols). Each a light
/// of its label, the heads it found drawn.
pub(crate) fn photometric_poles(
    page: &Drawing,
    area: [f64; 4],
    labels: &BTreeMap<String, usize>,
    upf: f64,
    skip: &dyn Fn([f64; 2]) -> bool,
) -> Vec<Light> {
    let r = rules();
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let text_layer = |l: &str| r.text_layers.iter().any(|x| x.eq_ignore_ascii_case(l)) || l.eq_ignore_ascii_case(&r.glyph_layer);
    // The outlines a luminaire's size: (centre, size, box, handle).
    let (least, most) = (r.equipment_min_ft.max(0.0) * upf / 3.0, r.symbol_max_ft.max(0.0) * upf);
    let mut heads: Vec<([f64; 2], f64, [f64; 4], Handle)> = Vec::new();
    for e in page.model.iter().take(MAX_SHAPES * 4) {
        if heads.len() >= MAX_SHAPES || text_layer(&e.common.layer) {
            continue;
        }
        let closed = match &e.kind {
            EntityKind::LwPolyline(p) => {
                p.vertices.len() >= 3
                    && (p.closed || matches!((p.vertices.first(), p.vertices.last()), (Some(a), Some(z)) if (a.p - z.p).len() <= 1e-6 * upf))
            }
            EntityKind::Circle(_) => true,
            _ => false,
        };
        if !closed {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(page, e, 0);
        if b.is_empty() {
            continue;
        }
        let bb = [b.min.x, b.min.y, b.max.x, b.max.y];
        let size = (bb[2] - bb[0]).max(bb[3] - bb[1]);
        let c = centre(&bb);
        if bb.iter().all(|v| v.is_finite()) && size >= least && size <= most && in_area(&area, c) && !skip(c) {
            heads.push((c, size, bb, e.handle));
        }
    }
    let texts = cadaddy_mepfix::sheet_facts::mark_texts(page);
    let mut used: BTreeSet<Handle> = BTreeSet::new();
    let mut out: Vec<Light> = Vec::new();
    for t in texts.iter().take(MAX_TEXTS) {
        if out.len() >= MAX_ITEMS {
            break;
        }
        let label = t.value.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        let Some(k) = labels.get(&label).copied() else { continue };
        let tb = text_box(t);
        if !in_area(&area, centre(&tb)) || skip(centre(&tb)) {
            continue;
        }
        let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { continue };
        // The nearest head outline by the label.
        let Some(first) = heads
            .iter()
            .filter(|x| !used.contains(&x.3))
            .map(|x| (x, box_gap(&tb, &x.2)))
            .filter(|(_, g)| *g <= r.symbol_reach_h * h)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(x, _)| *x)
        else {
            continue;
        };
        // Its kind round it (within its arrangement's reach), nested outlines one head.
        let k = k.clamp(1, r.max_heads.max(1));
        let reach = first.1 * (k as f64 + 1.0);
        let mut kind: Vec<&([f64; 2], f64, [f64; 4], Handle)> =
            heads.iter().filter(|x| !used.contains(&x.3) && dist(x.0, first.0) <= reach && (x.1 - first.1).abs() <= SAME_HEAD * first.1).collect();
        kind.sort_by(|a, b| dist(a.0, first.0).total_cmp(&dist(b.0, first.0)));
        let mut drawn: Vec<([f64; 2], [f64; 4])> = Vec::new();
        for x in &kind {
            if drawn.len() >= k {
                break;
            }
            if !drawn.iter().any(|(c, _)| dist(*c, x.0) <= SAME_HEAD * first.1) {
                drawn.push((x.0, x.2));
            }
        }
        let n = drawn.len().max(1) as f64;
        let at = [drawn.iter().map(|(c, _)| c[0]).sum::<f64>() / n, drawn.iter().map(|(c, _)| c[1]).sum::<f64>() / n];
        let bbox = drawn.iter().map(|(_, b)| *b).reduce(union).unwrap_or(first.2);
        // Every outline of its heads is this pole's.
        used.extend(heads.iter().filter(|x| drawn.iter().any(|(c, _)| dist(*c, x.0) <= SAME_HEAD * first.1)).map(|x| x.3));
        out.push(Light {
            mark: label,
            at,
            bbox,
            symbol: Some(first.3),
            circuit: None,
            heads_drawn: drawn.len(),
            tags: 1,
            existing: false,
            tagged_heads: None,
            mount_ft: None,
            mount_from: None,
            heads_at: Vec::new(),
        });
    }
    out
}

/// Two outlines are one kind of head within this share of a head's size; nested outlines of one
/// head are this share of its size apart at most.
const SAME_HEAD: f64 = 0.25;

/// The site plans' untyped pole lights each matched to the pole light a photometric plan labels
/// there (Q6787): `reads` the site plans, `spots` the photometric plans' poles (model point,
/// label, sheet). Nearest pairs first, each pole and each label once, within `same_pole_ft`; a
/// light its circuit makes site equipment (a sign) is none. Each `(sheet, light index) → (label,
/// sheet it is from, feet apart, spot index)`.
pub(crate) fn assign_labels(
    sp: &BuildingSpec,
    reads: &[(String, SiteRead, Fit)],
    spots: &[([f64; 2], String, String)],
) -> BTreeMap<(String, usize), (String, String, f64, usize)> {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let reach = r.same_pole_ft.max(0.0) * upf;
    let mut pairs: Vec<(f64, usize, usize, usize)> = Vec::new();
    for (ri, (_, read, fit)) in reads.iter().enumerate() {
        for (li, l) in read.lights.iter().enumerate().take(MAX_ITEMS) {
            if !l.mark.is_empty() || l.existing {
                continue;
            }
            let load_up = l.circuit.as_deref().and_then(|c| circuit_load(sp, c)).map(|(d, _)| d.to_ascii_uppercase()).unwrap_or_default();
            if !has_any(&load_up, &r.site_light_words) && r.equipment.iter().any(|k| has_any(&load_up, &k.words)) {
                continue;
            }
            let m = fit.to_model(l.at);
            for (si, (p, ..)) in spots.iter().enumerate().take(MAX_ITEMS) {
                let d = dist(*p, m);
                if d <= reach {
                    pairs.push((d, ri, li, si));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = BTreeMap::new();
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for (d, ri, li, si) in pairs {
        let Some((sheet, ..)) = reads.get(ri) else { continue };
        let key = (sheet.clone(), li);
        if taken.contains(&si) || out.contains_key(&key) {
            continue;
        }
        let Some((_, label, from)) = spots.get(si) else { continue };
        taken.insert(si);
        out.insert(key, (label.clone(), from.clone(), d / upf, si));
    }
    out
}

/// One site sheet read and laid on the slab level's plan, its real-world limits (a luminaire
/// symbol's largest size, a piece of equipment's least and largest) measured in the sheet's own
/// feet, never the model's (Q6443: a sheet still at paper size read in model inches found no
/// equipment and took anything for a luminaire). `imported` is how the sheet came in: at its
/// printed scale (more than 1x) or a drawing file (drawn full size) its feet are the model's;
/// still at paper size, they are the scale its plans print (the import's, else its own scale
/// note), else what laying its building outline on the footprint makes them. Not known (a
/// checkpoint keeps no sheet scales): the laid outline's, else the model's. With none of these,
/// the model's, and said so. `site`: the civil sheets' site lines; when they fix it the sheet is laid
/// by them, its outline only confirming it (Q6785).
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_laid(
    sheet: &str,
    page: &Drawing,
    area: [f64; 4],
    lum_types: &BTreeSet<String>,
    sp: &BuildingSpec,
    slab: &str,
    imported: Option<&super::guided::SheetScale>,
    site: &[super::sitereg::SiteRef],
) -> (SiteRead, Fit) {
    let model_upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let positive = |v: &f64| v.is_finite() && *v > 0.0;
    let scale = imported.map(|x| x.scale).filter(positive);
    let sheet_real = scale.is_some_and(|k| k > 1.0);
    let full_size = sheet_real || imported.is_some_and(|x| x.how() == "drawing");
    // Known to be at paper size: drawing units per sheet inch, times the sheet inches a foot
    // prints. A note alone never says a sheet of unknown import is at paper size.
    let printed = match imported {
        Some(x) if !full_size => {
            let per_inch = scale.unwrap_or(1.0) * super::perceive::units_per_inch(page);
            x.plan_scale
                .filter(positive)
                .map(|k| (k, "the scale its plans print".to_string()))
                .or_else(|| cadaddy_mepfix::sheet_facts::sheet_plan_print_scale(page).map(|(k, _)| (k, "its plan view's scale note".to_string())))
                .or_else(|| cadaddy_mepfix::sheet_reader::scale_note(page).map(|(t, k)| (k, format!("its scale note {t}"))))
                .map(|(k, how)| (k * per_inch, how))
                .filter(|(u, _)| positive(u))
        }
        _ => None,
    };
    let first = printed.as_ref().map_or(model_upf, |(u, _)| *u);
    let mut out = read(sheet, page, area, lum_types, first);
    // Laying the sheet takes only its outlines and view, which no limit touches.
    let fit = register(&out, sp, slab, sheet_real);
    // Laid by the site it shares with the civil sheets when they fix it; its outline then only
    // confirms it (Q6785).
    let fit = if site.is_empty() {
        fit
    } else {
        match super::sitereg::by_site(&out, &fit, site, sp, slab) {
            Ok(f) => f,
            Err(why) => Fit { why: format!("{}; not laid by the civil sheets' site lines: {why}", fit.why), ..fit },
        }
    };
    // Its outline not on the model's walls: laid by the luminaires it draws on the building
    // (by the building's walls on its linework round them, else by those luminaires).
    let fit = if fit.fitted() || !sheet_real {
        fit
    } else {
        let texts: Vec<TextItem> = cadaddy_mepfix::sheet_facts::texts_with_tags(page)
            .into_iter()
            .filter(|t| {
                t.at.x >= area[0].min(area[2]) && t.at.x <= area[0].max(area[2]) && t.at.y >= area[1].min(area[3]) && t.at.y <= area[1].max(area[3])
            })
            .take(MAX_TEXTS)
            .collect();
        by_building_lights(&out, &texts, sp, slab, sheet_real, fit)
    };
    let laid = Some(fit.reg.scale()).filter(|s| fit.fitted() && positive(s)).map(|s| model_upf / s);
    let tolerance = rules().register.scale_tolerance;
    out.feet = if full_size {
        let how = if sheet_real {
            format!("imported at its printed scale ({}x)", scale.unwrap_or(1.0))
        } else {
            "a drawing file, drawn full size".to_string()
        };
        format!("{how}: the model's feet")
    } else if let Some((u, how)) = &printed {
        let mut feet = format!("at paper size, measured by {how}: {u:.4} units a foot");
        if let Some(l) = laid.filter(|l| (l / u - 1.0).abs() > tolerance) {
            feet.push_str(&format!(" (its building outline laid on {slab} makes it {l:.4}: verify its scale)"));
        }
        feet
    } else if let Some(l) = laid {
        if (l / first - 1.0).abs() > 1e-9 {
            out = read(sheet, page, area, lum_types, l);
        }
        let how = if imported.is_some() { "at paper size with no scale note" } else { "its import scale not known" };
        format!("{how}, measured by its building outline laid on {slab}: {l:.4} units a foot")
    } else if imported.is_some() {
        format!(
            "at paper size with no scale note and no building outline laid: measured in the model's feet ({model_upf} units a foot; verify its sizes)"
        )
    } else {
        format!("its import scale not known and no building outline laid: measured in the model's feet ({model_upf} units a foot)")
    };
    (out, fit)
}

// ---------------- laying the sheet onto the model ----------------

/// How a site sheet was laid onto the slab level's plan.
#[derive(Clone, Debug)]
pub(crate) struct Fit {
    pub reg: SheetRegistration,
    /// `building outline` (fitted to the footprint), `outline centre` (by its centre: the sizes
    /// differ), `view centre` (no outline drawn), `none`.
    pub method: &'static str,
    pub why: String,
    /// The building outline on the model (empty: none read).
    pub outline: Vec<[f64; 2]>,
    /// The same outline as the sheet draws it (sheet units; empty: none read).
    pub sheet_outline: Vec<[f64; 2]>,
    /// Laid by the features it shares with the civil sheets (Q6785): how, and where its outline
    /// alone put it.
    pub site: Option<Box<super::sitereg::SiteCheck>>,
}

impl Fit {
    pub(crate) fn to_model(&self, p: [f64; 2]) -> [f64; 2] {
        self.reg.to_project(p)
    }
    /// Laid by the building it draws, at the footprint's size.
    pub(crate) fn fitted(&self) -> bool {
        self.method == "building outline" || self.method == super::sitereg::METHOD
    }
}

/// The outline's walls' direction, square-wise (radians, in [-π/4, π/4)): its edges' directions
/// four-fold, weighted by length.
fn wall_angle(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let (mut c, mut s) = (0.0, 0.0);
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l > 0.0 {
            let t = dy.atan2(dx) * 4.0;
            c += l * t.cos();
            s += l * t.sin();
        }
    }
    s.atan2(c) / 4.0
}

/// The site sheet laid onto the slab level's plan by the building outline it draws.
/// `sheet_real`: the sheet was imported at its printed scale (its feet are the model's).
pub(crate) fn register(read: &SiteRead, sp: &BuildingSpec, slab: &str, sheet_real: bool) -> Fit {
    let r = &rules().register;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let reference = sp
        .sheets
        .iter()
        .find(|l| {
            l.level.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(slab)) && l.discipline.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("A"))
        })
        .map_or_else(|| slab.to_string(), |l| l.number.clone());
    let none = |why: String| Fit {
        reg: SheetRegistration { reference: reference.clone(), method: "none".into(), a: 1.0, b: 0.0, tx: 0.0, ty: 0.0, matched: 0, residual: None },
        method: "none",
        why,
        outline: Vec::new(),
        sheet_outline: Vec::new(),
        site: None,
    };
    let Some(fp) = super::ugplan::slab_box(sp, slab) else { return none(format!("{slab} has no outline or region to lay the site plan on")) };
    let shells: Vec<[f64; 4]> = sp
        .shells
        .iter()
        .find(|(l, _)| l.eq_ignore_ascii_case(slab))
        .map(|(_, b)| b.iter().filter(|x| x.iter().all(|v| v.is_finite())).copied().collect())
        .unwrap_or_default();
    let fc = centre(&fp);
    let fp_area = ((fp[2] - fp[0]) * (fp[3] - fp[1])).abs();
    // The outline: one on a layer named for the building (the largest), else the one nearest the
    // footprint's size.
    // Several buildings on a layer named for them (a site of several lots): at its printed scale,
    // the one nearest the footprint's size; else the largest.
    let ratio_off = |p: &Vec<[f64; 2]>| if fp_area > 0.0 { (poly_area(p) / fp_area).ln().abs() } else { 0.0 };
    let named = if sheet_real && fp_area > 0.0 {
        read.outlines.iter().filter(|(_, n)| *n).map(|(p, _)| p).filter(|p| poly_area(p) > 0.0).min_by(|a, b| ratio_off(a).total_cmp(&ratio_off(b)))
    } else {
        read.outlines.iter().find(|(_, n)| *n).map(|(p, _)| p)
    };
    let sized = || {
        read.outlines
            .iter()
            .map(|(p, _)| p)
            .filter(|p| {
                sheet_real && fp_area > 0.0 && {
                    let ratio = poly_area(p) / fp_area;
                    ratio >= r.area_ratio_min * 0.5 && ratio <= r.area_ratio_max
                }
            })
            .min_by(|a, b| ((poly_area(a) / fp_area).ln().abs()).total_cmp(&(poly_area(b) / fp_area).ln().abs()))
    };
    let Some(poly) = named.or_else(sized).filter(|p| p.len() >= 3) else {
        // No building drawn: the view's middle on the footprint's.
        let ac = centre(&read.area);
        return Fit {
            reg: SheetRegistration {
                reference: reference.clone(),
                method: "view centre".into(),
                a: 1.0,
                b: 0.0,
                tx: fc[0] - ac[0],
                ty: fc[1] - ac[1],
                matched: 0,
                residual: None,
            },
            method: "view centre",
            why: "no building outline read on the site plan: its view's centre put on the building's (verify where the site work stands)".into(),
            outline: Vec::new(),
            sheet_outline: Vec::new(),
            site: None,
        };
    };
    let theta = wall_angle(poly);
    let rot = |p: [f64; 2], phi: f64, s: f64| [s * (phi.cos() * p[0] - phi.sin() * p[1]), s * (phi.sin() * p[0] + phi.cos() * p[1])];
    let tol = r.on_wall_ft.max(0.5) * upf;
    let mut best: Option<(f64, f64, f64, f64, [f64; 2], f64)> = None; // (score, |phi|, phi, s, t, rms off)
    for k in 0..4 {
        let mut phi = -theta + f64::from(k) * std::f64::consts::FRAC_PI_2;
        while phi > std::f64::consts::PI {
            phi -= 2.0 * std::f64::consts::PI;
        }
        while phi <= -std::f64::consts::PI {
            phi += 2.0 * std::f64::consts::PI;
        }
        let turned: Vec<[f64; 2]> = poly.iter().map(|p| rot(*p, phi, 1.0)).collect();
        let tb = bbox_of(&turned);
        let t_area = ((tb[2] - tb[0]) * (tb[3] - tb[1])).abs();
        let s = if sheet_real || t_area <= 0.0 || fp_area <= 0.0 { 1.0 } else { (fp_area / t_area).sqrt() };
        let placed: Vec<[f64; 2]> = turned.iter().map(|p| [p[0] * s, p[1] * s]).collect();
        let pc = centre(&bbox_of(&placed));
        let t = [fc[0] - pc[0], fc[1] - pc[1]];
        // Each corner's distance to the model's walls (the footprint's edge where no walls are
        // known).
        let off: Vec<f64> = placed
            .iter()
            .map(|p| [p[0] + t[0], p[1] + t[1]])
            .map(|p| {
                if shells.is_empty() {
                    let to_edge = (p[0] - fp[0]).abs().min((p[0] - fp[2]).abs()).min((p[1] - fp[1]).abs()).min((p[1] - fp[3]).abs());
                    if gap(&fp, p) > 0.0 { gap(&fp, p) } else { to_edge }
                } else {
                    shells.iter().map(|b| gap(b, p)).fold(f64::INFINITY, f64::min)
                }
            })
            .collect();
        let on = off.iter().filter(|d| **d <= tol).count();
        let score = on as f64 / placed.len().max(1) as f64;
        let rms = (off.iter().map(|d| d.min(1e12).powi(2)).sum::<f64>() / off.len().max(1) as f64).sqrt();
        let better = best.is_none_or(|(bs, bphi, ..)| score > bs + 1e-9 || ((score - bs).abs() <= 1e-9 && phi.abs() < bphi));
        if better {
            best = Some((score, phi.abs(), phi, s, t, rms));
        }
    }
    let Some((score, _, phi, s, t, rms)) = best else { return none("the building outline gave no fit".into()) };
    let (a, b) = (s * phi.cos(), s * phi.sin());
    let residual = rms.is_finite().then_some(rms);
    let reg = SheetRegistration { reference, method: String::new(), a, b, tx: t[0], ty: t[1], matched: poly.len(), residual };
    let outline: Vec<[f64; 2]> = poly.iter().map(|p| reg.to_project(*p)).collect();
    let ob = bbox_of(&outline);
    let ratio = if fp_area > 0.0 { ((ob[2] - ob[0]) * (ob[3] - ob[1])).abs() / fp_area } else { 0.0 };
    // The size agrees (at its printed scale, the scale too; on a paper-size sheet the scale was
    // solved to make the sizes equal, so that says nothing), and the walls agree: enough of its
    // corners on the model's walls. That is the measured test; the size alone never is.
    let sized_ok = ratio >= r.area_ratio_min && ratio <= r.area_ratio_max && (!sheet_real || (s - 1.0).abs() <= r.scale_tolerance);
    let walls_ok = score + 1e-9 >= r.on_wall_min;
    let turn = phi.to_degrees();
    let (method, why) = if sized_ok && walls_ok {
        (
            "building outline",
            format!(
                "laid on {slab} by the building outline it draws: turned {turn:.1} deg, its walls on the model's ({:.0}% of its corners, {:.1} ft off on average), {:.0}% of the footprint's size",
                score * 100.0,
                rms / upf,
                ratio * 100.0
            ),
        )
    } else if sized_ok {
        (
            "outline centre",
            format!(
                "the building outline it draws does not lie on {slab}'s walls ({:.0}% of its corners on them, {:.0}% needed; {:.1} ft off on average): placed by its centre, turned {turn:.1} deg (it may not be the building's footprint; verify where the site work stands)",
                score * 100.0,
                r.on_wall_min * 100.0,
                rms / upf
            ),
        )
    } else {
        (
            "outline centre",
            format!(
                "the building outline it draws is {:.0}% of {slab}'s footprint ({:.0} x {:.0} ft against {:.0} x {:.0} ft): placed by its centre, turned {turn:.1} deg (the model's plan may not be at its printed scale; verify where the site work stands)",
                ratio * 100.0,
                (ob[2] - ob[0]) / upf,
                (ob[3] - ob[1]) / upf,
                (fp[2] - fp[0]) / upf,
                (fp[3] - fp[1]) / upf
            ),
        )
    };
    Fit { reg: SheetRegistration { method: method.into(), ..reg }, method, why, outline, sheet_outline: poly.clone(), site: None }
}

/// How a sheet laid by its building-mounted luminaires is named (`Fit::method`).
pub(crate) const BY_LIGHTS: &str = "building luminaires";
/// The same, its luminaires too few on the model's walls to be sure.
pub(crate) const BY_LIGHTS_UNSURE: &str = "building luminaires, unsure";

/// The spots of the luminaires a site plan draws that their schedule rows mount on the building
/// (each head's, sheet units).
pub(crate) fn mounted_spots(read: &SiteRead, sp: &BuildingSpec) -> Vec<[f64; 2]> {
    read.lights
        .iter()
        .filter(|l| !l.existing && !l.mark.is_empty() && mounting(sp, &l.mark).row_building)
        .flat_map(|l| if l.heads_at.is_empty() { vec![l.at] } else { l.heads_at.clone() })
        .filter(|p| p.iter().all(|v| v.is_finite()))
        .take(MAX_ITEMS)
        .collect()
}

/// The model's wall faces of the slab level, sampled (the footprint's edges where no walls are
/// known).
fn wall_points(sp: &BuildingSpec, slab: &str, step: f64, upf: f64) -> Vec<[f64; 2]> {
    let Some(fp) = super::ugplan::slab_box(sp, slab) else { return Vec::new() };
    super::civilsvc::wall_samples(sp, slab, fp, step.max(0.1 * upf), 0.1 * upf).into_iter().map(|(p, _)| p).collect()
}

/// The share of `pts` within `tol` of `walls`, and their mean distance (each capped at 4 `tol`).
fn on_walls(pts: &[[f64; 2]], walls: &[[f64; 2]], tol: f64) -> (f64, f64) {
    if pts.is_empty() || walls.is_empty() {
        return (0.0, f64::INFINITY);
    }
    let d: Vec<f64> = pts.iter().map(|p| walls.iter().map(|w| dist(*w, *p)).fold(f64::INFINITY, f64::min)).collect();
    let n = d.len() as f64;
    (d.iter().filter(|x| **x <= tol).count() as f64 / n, d.iter().map(|x| x.min(4.0 * tol)).sum::<f64>() / n)
}

/// A site plan at its printed scale whose building outline is not on the model's walls, laid by
/// the luminaires it draws on the building instead: by the building's walls on its linework round
/// them, else by those luminaires on the model's walls (`building_lights_fit`). The fit that puts
/// more of them on the walls is taken; `prior` stays when neither puts more there than it does.
pub(crate) fn by_building_lights(read: &SiteRead, texts: &[TextItem], sp: &BuildingSpec, slab: &str, sheet_real: bool, prior: Fit) -> Fit {
    let br = &rules().building_lights_fit;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let spots = mounted_spots(read, sp);
    if !sheet_real || spots.len() < br.min_lights.max(2) {
        return prior;
    }
    let walls = wall_points(sp, slab, br.sample_ft.max(0.25) * upf, upf);
    let tol = br.on_wall_ft.max(0.5) * upf;
    let share_of = |f: &Fit| {
        let pts: Vec<[f64; 2]> = spots.iter().map(|p| f.to_model(*p)).collect();
        on_walls(&pts, &walls, tol)
    };
    let centre_at = centre(&bbox_of(&spots));
    let anchor = [(centre_at, format!("the {} luminaire(s) its schedule mounts on the building", spots.len()))];
    let mut best = (share_of(&prior), prior);
    let better = |a: (f64, f64), b: (f64, f64)| a.0 > b.0 + 1e-9 || ((a.0 - b.0).abs() <= 1e-9 && a.1 < b.1 - 0.1 * upf);
    if let Some(f) = super::civilsvc::register_by_linework_at(read, texts, sp, slab, sheet_real, &anchor) {
        let sc = share_of(&f);
        if better(sc, best.0) {
            best = (sc, f);
        }
    }
    // The luminaires' own fit over the walls' on the linework only when it puts more of them on
    // the walls.
    let by_linework = best.1.method == "building linework";
    if let Some(f) = register_by_lights(&spots, read, sp, slab, &walls, &best.1) {
        let sc = share_of(&f);
        if if by_linework { sc.0 > best.0.0 + 1e-9 } else { better(sc, best.0) } {
            best = (sc, f);
        }
    }
    best.1
}

/// The sheet laid by its building-mounted luminaires `spots` (sheet units, at its printed scale):
/// turned square to the model's walls by the sheet's lines round them, at the place where most of
/// them land on the model's walls.
fn register_by_lights(spots: &[[f64; 2]], read: &SiteRead, sp: &BuildingSpec, slab: &str, walls: &[[f64; 2]], prior: &Fit) -> Option<Fit> {
    let br = &rules().building_lights_fit;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let fp = super::ugplan::slab_box(sp, slab)?;
    if walls.len() < 8 || spots.len() < 2 {
        return None;
    }
    let every = walls.len().div_ceil(800).max(1);
    let walls: Vec<[f64; 2]> = walls.iter().step_by(every).copied().collect();
    let tol = br.on_wall_ft.max(0.5) * upf;
    let fc = centre(&fp);
    let sc = centre(&bbox_of(spots));
    let reach = (fp[2] - fp[0]).abs().max((fp[3] - fp[1]).abs());
    // The sheet's lines' direction round the luminaires, and the model's walls'.
    let near: Vec<([f64; 2], [f64; 2])> =
        read.segs.iter().chain(&read.edges).filter(|g| dist(g.a, sc) <= reach || dist(g.b, sc) <= reach).take(100_000).map(|g| (g.a, g.b)).collect();
    let sheet_angle = if near.is_empty() { 0.0 } else { super::civilsvc::main_angle(near.iter()) };
    let model_angle = {
        let edges: Vec<([f64; 2], [f64; 2])> = super::civilsvc::wall_samples(sp, slab, fp, br.sample_ft.max(0.25) * upf, 0.1 * upf)
            .into_iter()
            .take(20_000)
            .map(|(p, d)| (p, [p[0] + d[0], p[1] + d[1]]))
            .collect();
        if edges.is_empty() { 0.0 } else { super::civilsvc::main_angle(edges.iter()) }
    };
    let mut turns: Vec<f64> = (0..4)
        .map(|k| {
            let mut phi = model_angle - sheet_angle + f64::from(k) * std::f64::consts::FRAC_PI_2;
            while phi > std::f64::consts::PI {
                phi -= 2.0 * std::f64::consts::PI;
            }
            while phi <= -std::f64::consts::PI {
                phi += 2.0 * std::f64::consts::PI;
            }
            phi
        })
        .collect();
    // The least turn first: a symmetric set of luminaires keeps it.
    turns.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    let place = |phi: f64, t: [f64; 2]| -> Vec<[f64; 2]> {
        let (c, s) = (phi.cos(), phi.sin());
        spots
            .iter()
            .map(|p| {
                let (dx, dy) = (p[0] - sc[0], p[1] - sc[1]);
                [fc[0] + t[0] + c * dx - s * dy, fc[1] + t[1] + s * dx + c * dy]
            })
            .collect()
    };
    let better = |a: (f64, f64), b: (f64, f64)| a.0 > b.0 + 1e-9 || ((a.0 - b.0).abs() <= 1e-9 && a.1 < b.1 - 1e-9);
    let mut best: Option<((f64, f64), f64, [f64; 2])> = None;
    for phi in turns {
        let mut here = (on_walls(&place(phi, [0.0, 0.0]), &walls, tol), [0.0, 0.0]);
        let mut span = reach / 2.0;
        for step in br.step_ft.iter().map(|f| f.max(0.05) * upf) {
            let n = ((span / step).ceil() as i64).clamp(1, 60);
            let c0 = here.1;
            for i in -n..=n {
                for j in -n..=n {
                    let t = [c0[0] + i as f64 * step, c0[1] + j as f64 * step];
                    let v = on_walls(&place(phi, t), &walls, tol);
                    if better(v, here.0) {
                        here = (v, t);
                    }
                }
            }
            span = 2.0 * step;
        }
        // Another turn only when it puts more of them on the walls, or as many clearly nearer.
        let wins = best.as_ref().is_none_or(|(b, _, _)| here.0.0 > b.0 + 1e-9 || ((here.0.0 - b.0).abs() <= 1e-9 && here.0.1 < b.1 - 0.25 * upf));
        if wins {
            best = Some((here.0, phi, here.1));
        }
    }
    let ((share, mean), phi, t) = best?;
    let (a, b) = (phi.cos(), phi.sin());
    // p ↦ R(φ)(p − sc) + fc + t.
    let reg = SheetRegistration {
        reference: prior.reg.reference.clone(),
        method: String::new(),
        a,
        b,
        tx: fc[0] + t[0] - (a * sc[0] - b * sc[1]),
        ty: fc[1] + t[1] - (b * sc[0] + a * sc[1]),
        matched: spots.len(),
        residual: mean.is_finite().then_some(mean),
    };
    let outline: Vec<[f64; 2]> = vec![[fp[0], fp[1]], [fp[2], fp[1]], [fp[2], fp[3]], [fp[0], fp[3]]];
    let sheet_outline: Vec<[f64; 2]> = outline.iter().filter_map(|p| reg.to_sheet(*p)).collect();
    if sheet_outline.len() != 4 {
        return None;
    }
    let sure = share + 1e-9 >= br.min_share;
    let method = if sure { BY_LIGHTS } else { BY_LIGHTS_UNSURE };
    let why = format!(
        "laid on {slab} by the {} luminaire(s) its schedule mounts on the building, at its printed scale: {:.0}% of them within {} ft of the model's walls ({:.1} ft off on average), turned {:.1} deg{} ({}); its drawn outline put it elsewhere ({})",
        spots.len(),
        share * 100.0,
        ft(br.on_wall_ft),
        mean / upf,
        phi.to_degrees(),
        if sure { "" } else { ": too few on the walls to be sure, verify where the site work stands" },
        br.source,
        prior.method
    );
    Some(Fit { reg: SheetRegistration { method: method.into(), ..reg }, method, why, outline, sheet_outline, site: None })
}

// ---------------- the drawn lines ----------------

/// The drawn lines of a sheet: its pieces joined where they meet or a dashed line runs on.
pub(crate) struct Net {
    /// Each piece's line (a group of joined pieces).
    pub comp: Vec<usize>,
    /// The joins: piece end to piece end (`2i` = piece `i`'s start, `2i + 1` its end), and their
    /// lengths.
    pub joins: Vec<(usize, usize, f64)>,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while let Some(&p) = parent.get(i) {
        if p == i {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = gp;
        }
        i = p;
    }
    i
}

pub(crate) fn net(segs: &[Seg], h: f64) -> Net {
    let r = rules();
    let gap_max = r.line_gap_h * h;
    let break_max = r.line_break_h.max(r.line_gap_h) * h;
    let touch = r.line_touch_h * h;
    let cos_turn = r.line_turn_deg.to_radians().cos();
    let cos_straight = r.line_break_deg.to_radians().cos();
    let n = segs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let mut joins = Vec::new();
    let cell = break_max.max(1e-9);
    let key = |p: [f64; 2]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
    let end = |i: usize, e: usize| segs.get(i).map(|s| if e == 0 { (s.a, s.b) } else { (s.b, s.a) });
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for i in 0..n {
        for e in 0..2 {
            if let Some((p, _)) = end(i, e) {
                grid.entry(key(p)).or_default().push(2 * i + e);
            }
        }
    }
    let unit = |a: [f64; 2], b: [f64; 2]| {
        let l = dist(a, b);
        if l > 1e-12 { Some([(b[0] - a[0]) / l, (b[1] - a[1]) / l]) } else { None }
    };
    for i in 0..n {
        for e in 0..2 {
            let Some((p, other)) = end(i, e) else { continue };
            let (kx, ky) = key(p);
            let layer = segs.get(i).map_or(usize::MAX, |s| s.layer);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(list) = grid.get(&(kx + dx, ky + dy)) else { continue };
                    for &q in list {
                        let (j, f) = (q / 2, q % 2);
                        if j <= i || segs.get(j).is_none_or(|s| s.layer != layer) {
                            continue;
                        }
                        let Some((pq, other_q)) = end(j, f) else { continue };
                        let d = dist(p, pq);
                        if d > break_max {
                            continue;
                        }
                        // Pieces meeting join; across a gap, only where the line runs on (across a
                        // long one, where it runs on straight: a break for its label).
                        let limit = if d <= gap_max { cos_turn } else { cos_straight };
                        let runs_on = d <= touch
                            || match (unit(other, p), unit(p, pq), unit(pq, other_q)) {
                                (Some(out), Some(g), Some(into)) => {
                                    out[0] * g[0] + out[1] * g[1] >= limit && g[0] * into[0] + g[1] * into[1] >= limit
                                }
                                _ => false,
                            };
                        if runs_on {
                            joins.push((2 * i + e, 2 * j + f, d));
                            let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                            if ri != rj
                                && let Some(x) = parent.get_mut(ri)
                            {
                                *x = rj;
                            }
                        }
                    }
                }
            }
        }
    }
    let comp: Vec<usize> = (0..n).map(|i| find(&mut parent, i)).collect();
    Net { comp, joins }
}

/// A drawn line's longest path, as points: its pieces and joins walked end to end.
pub(crate) fn line_path(segs: &[Seg], members: &[usize], joins: &[(usize, usize, f64)]) -> Vec<[f64; 2]> {
    let set: BTreeSet<usize> = members.iter().copied().collect();
    let mut adj: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
    let point = |node: usize| segs.get(node / 2).map(|s| if node.is_multiple_of(2) { s.a } else { s.b });
    for &i in members {
        if let Some(s) = segs.get(i) {
            let l = dist(s.a, s.b);
            adj.entry(2 * i).or_default().push((2 * i + 1, l));
            adj.entry(2 * i + 1).or_default().push((2 * i, l));
        }
    }
    for &(a, b, d) in joins.iter().filter(|(a, b, _)| set.contains(&(a / 2)) && set.contains(&(b / 2))) {
        adj.entry(a).or_default().push((b, d));
        adj.entry(b).or_default().push((a, d));
    }
    let far = |from: usize| -> (usize, BTreeMap<usize, usize>) {
        let mut best: BTreeMap<usize, f64> = BTreeMap::new();
        let mut prev: BTreeMap<usize, usize> = BTreeMap::new();
        let mut heap = BinaryHeap::new();
        best.insert(from, 0.0);
        heap.push(Reverse((ordered(0.0), from)));
        while let Some(Reverse((d, u))) = heap.pop() {
            let d = d.0;
            if best.get(&u).is_some_and(|b| d > *b + 1e-12) {
                continue;
            }
            for &(v, w) in adj.get(&u).map(Vec::as_slice).unwrap_or_default() {
                let nd = d + w;
                if best.get(&v).is_none_or(|b| nd < *b - 1e-12) {
                    best.insert(v, nd);
                    prev.insert(v, u);
                    heap.push(Reverse((ordered(nd), v)));
                }
            }
        }
        let end = best.iter().max_by(|a, b| a.1.total_cmp(b.1)).map_or(from, |(k, _)| *k);
        (end, prev)
    };
    let Some(&start) = adj.keys().next() else { return Vec::new() };
    let (a, _) = far(start);
    let (b, prev) = far(a);
    let mut nodes = vec![b];
    let mut cur = b;
    while cur != a {
        match prev.get(&cur) {
            Some(&p) if nodes.len() <= 2 * MAX_COMPONENT + 2 => {
                nodes.push(p);
                cur = p;
            }
            _ => break,
        }
    }
    let mut pts: Vec<[f64; 2]> = nodes.into_iter().filter_map(point).collect();
    pts.dedup_by(|x, y| dist(*x, *y) < 1e-9);
    pts
}

/// An `f64` the heap orders.
#[derive(Clone, Copy, Debug)]
struct Ord64(f64);
impl PartialEq for Ord64 {
    fn eq(&self, o: &Self) -> bool {
        self.0.total_cmp(&o.0).is_eq()
    }
}
impl Eq for Ord64 {}
impl PartialOrd for Ord64 {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Ord64 {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}
fn ordered(v: f64) -> Ord64 {
    Ord64(v)
}

/// A path moved `d` to its left (each corner on both its sides' offsets).
fn offset_path(pts: &[[f64; 2]], d: f64) -> Vec<[f64; 2]> {
    if d.abs() < 1e-12 || pts.len() < 2 {
        return pts.to_vec();
    }
    let normal = |a: [f64; 2], b: [f64; 2]| {
        let l = dist(a, b);
        if l > 1e-12 { Some([-(b[1] - a[1]) / l, (b[0] - a[0]) / l]) } else { None }
    };
    let n = pts.len();
    (0..n)
        .map(|i| {
            let before = i.checked_sub(1).and_then(|j| pts.get(j).zip(pts.get(i))).and_then(|(a, b)| normal(*a, *b));
            let after = pts.get(i + 1).and_then(|b| normal(*pts.get(i)?, *b));
            let p = pts.get(i).copied().unwrap_or_default();
            let m = match (before, after) {
                (Some(a), Some(b)) => {
                    let s = [a[0] + b[0], a[1] + b[1]];
                    let dot = (1.0 + a[0] * b[0] + a[1] * b[1]) / 2.0;
                    // The corner's miter, kept short at a sharp turn.
                    let k = if dot > 0.1 { 1.0 / (2.0 * dot) } else { 5.0 };
                    [s[0] * k, s[1] * k]
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => [0.0, 0.0],
            };
            [p[0] + m[0] * d, p[1] + m[1] * d]
        })
        .collect()
}

/// Whether two runs lie in one trench: as many points, each within `tol` of the other's.
fn same_trench(a: &[[f64; 2]], b: &[[f64; 2]], tol: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| dist(*p, *q) <= tol)
}

pub(crate) fn path_len(pts: &[[f64; 2]]) -> f64 {
    pts.windows(2)
        .map(|w| match w {
            [a, b] => dist(*a, *b),
            _ => 0.0,
        })
        .sum()
}

// ---------------- what is built ----------------

/// What a drawn line ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Obj {
    Light(usize),
    Equip(usize),
    Tag(usize),
    Building,
}

/// A run's points and the objects at its two ends, from one ordered list of (point, what
/// stands there): the first end is the first point's, the last end the last point's, so a
/// stub-up comes up where its object is (Q6447).
fn path_and_ends(path: &[([f64; 2], Option<Obj>)]) -> (Vec<[f64; 2]>, [Option<Obj>; 2]) {
    let pts = path.iter().map(|(p, _)| *p).collect();
    let ends = [path.first().and_then(|(_, o)| *o), path.last().and_then(|(_, o)| *o)];
    (pts, ends)
}

/// Counters across a job's site sheets: ids stay unique.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seq {
    pub poles: usize,
    pub equipment: usize,
    /// Luminaires already built (model point, mark): a second site plan's same light is the same.
    pub lights: Vec<([f64; 2], String)>,
    /// The site plans' untyped pole lights the photometric plans label ([`assign_labels`],
    /// Q6787): (sheet, light index) → (label, its sheet, feet apart, spot).
    pub assigned: BTreeMap<(String, usize), (String, String, f64, usize)>,
    /// The photometric plans' poles a site plan draws (model points): built there, not again.
    pub claimed: Vec<[f64; 2]>,
    /// The photometric plans read.
    pub photometric: BTreeSet<String>,
}

/// The pole light a luminaire table gives for a mark (Q6787): its label (`SA 2@180`), else the
/// one pole light of that luminaire type.
pub(crate) fn pole_light<'a>(sp: &'a BuildingSpec, mark: &str) -> Option<&'a cadaddy_walk3d::PoleLightType> {
    let up = mark.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    let ty = super::lightsched::type_of(&up);
    if ty.is_empty() {
        return None;
    }
    let key = mark_key(&ty);
    sp.mep.pole_lights.iter().find(|p| p.label == ty || mark_key(&p.label) == key).or_else(|| {
        match sp.mep.pole_lights.iter().filter(|p| p.fixture == ty || mark_key(&p.fixture) == key).collect::<Vec<_>>().as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    })
}

/// What one site sheet builds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Built {
    pub tags: Vec<ElementTag>,
    pub equipment: Vec<MepEquipment>,
    /// Site gear already in the model (the gear step's, by rule) moved to where the site plan
    /// draws it: its tag, its new box, why.
    pub moved: Vec<(String, [f64; 2], [f64; 2], String)>,
    pub concrete: Vec<ConcreteElement>,
    pub pads: Vec<PadDecision>,
    pub runs: Vec<MepRun>,
    /// The circuits built (`LP-7`) and their luminaires.
    pub circuits: BTreeMap<String, usize>,
    /// What the job is told (each a finding line).
    pub findings: Vec<String>,
    pub lights_on_building: usize,
    /// Of those, the ones the schedule mounts on the building (a wall pack, a canopy light) or
    /// drawn against its wall with no pole in their row.
    pub lights_mounted_on_building: usize,
    /// Of those, the ones built here on the building (a type the building's plans place nowhere).
    pub lights_built_on_building: usize,
    pub equipment_on_building: usize,
    pub poles: usize,
    /// The luminaire heads on the poles (a twin pole's two).
    pub heads: usize,
    /// Luminaires and equipment labelled existing (or on an existing plan): left out.
    pub existing: usize,
    pub drawn_runs: usize,
    pub inferred_runs: usize,
    pub called_runs: usize,
}

pub(crate) fn ft(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 { format!("{r:.0}") } else { format!("{r:.1}") }
}

/// A pole height in feet a luminaire's words give (`MOUNTED ON 12' POLE`, `25 FT POLE`, `POLE
/// HEIGHT 20'-0"`).
pub(crate) fn pole_height_ft(up: &str) -> Option<f64> {
    let toks: Vec<&str> = up.split_whitespace().take(400).collect();
    let feet = feet_token;
    for (i, t) in toks.iter().enumerate() {
        if !t.starts_with("POLE") {
            continue;
        }
        let back = toks.get(i.saturating_sub(4)..i).unwrap_or_default();
        for (j, b) in back.iter().enumerate().rev() {
            if let Some(v) = feet(b) {
                return Some(v);
            }
            // `25 FT POLE`: the number before its unit.
            if matches!(*b, "FT" | "FT." | "FOOT" | "FEET")
                && let Some(v) = j.checked_sub(1).and_then(|k| back.get(k)).and_then(|n| n.parse::<f64>().ok()).filter(|v| *v > 3.0 && *v <= 120.0)
            {
                return Some(v);
            }
        }
        for f in toks.get(i + 1..(i + 4).min(toks.len())).unwrap_or_default() {
            if let Some(v) = feet(f) {
                return Some(v);
            }
        }
    }
    None
}

fn base_for(pole_ft: f64) -> [f64; 4] {
    let p = &rules().pole;
    p.bases.iter().find(|b| pole_ft <= b[0]).or(p.bases.last()).copied().unwrap_or([pole_ft, 24.0, 72.0, 30.0])
}

/// A buried run (`E-UG`) of the site work: `pts` model points at the cover for its size.
fn buried(slab: &str, sheet: &str, pts: Vec<[f64; 2]>, size: f64, made: Made, basis: String, size_from: &str) -> MepRun {
    let r = rules();
    let bottom = -(r.cover_in + size) / 12.0;
    let mut run = super::printcond::run(super::ugplan::E_UG, slab, &format!("{SOURCE_PREFIX}{sheet}"), pts, size, bottom);
    run.height_source = match made {
        Made::Drawn => format!("drawn: {sheet} (site plan), at {} in cover ({})", ft(r.cover_in), r.cover_source),
        // ugsheets shows proposed work dashed by this word.
        _ => "proposed".into(),
    };
    run.size_source = size_from.to_string();
    run.made = made;
    run.basis = basis;
    run
}

/// A stub-up out of the ground at `at` to `top_ft` above grade.
fn stub(slab: &str, sheet: &str, at: [f64; 2], size: f64, top_ft: f64, made: Made, basis: &str) -> MepRun {
    let r = rules();
    let mut run = buried(slab, sheet, vec![at], size, made, format!("{basis}; {}", r.stub_source), "as its run");
    run.top_ft = Some(top_ft);
    run
}

/// Everything one site sheet builds on the slab level `slab`: `fit` lays it onto the model.
/// The wall point nearest `drawn` that `ok` takes (the nearest when none does).
fn free_spot(walls: &[[f64; 2]], drawn: [f64; 2], ok: &dyn Fn([f64; 2]) -> bool) -> [f64; 2] {
    let mut order: Vec<(f64, [f64; 2])> = walls.iter().map(|w| (dist(*w, drawn), *w)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    order.iter().take(20_000).find(|(_, w)| ok(*w)).or(order.first()).map_or(drawn, |(_, w)| *w)
}

/// What a site luminaire's documents say of its mounting: its pole light (by its label), its
/// type's schedule row (by its mark, else its pole light's luminaire type) and whether they put it
/// on a pole or on the building.
pub(crate) struct Mounting<'a> {
    pub pl: Option<&'a cadaddy_walk3d::PoleLightType>,
    pub row: Option<&'a cadaddy_walk3d::FixtureType>,
    /// The row's words, upper case (description, installation, notes, model).
    pub words: String,
    pub row_cite: String,
    pub install_up: String,
    /// The row's mounting code (`PL`; `WS`, `CS`): what its mounting column says by it.
    pub coded: Option<bool>,
    pub row_pole: bool,
    pub pl_building: bool,
    /// A wall pack or a canopy light: the building's, never a pole's.
    pub row_building: bool,
}

pub(crate) fn mounting<'a>(sp: &'a BuildingSpec, mark: &str) -> Mounting<'a> {
    let r = rules();
    let pl = pole_light(sp, mark);
    let row = {
        let ty = mark_key(&super::lightsched::type_of(mark));
        let fixture = pl.map(|p| mark_key(&p.fixture)).unwrap_or_default();
        sp.mep
            .fixture_schedule
            .iter()
            .find(|x| !ty.is_empty() && mark_key(&x.tag) == ty)
            .or_else(|| sp.mep.fixture_schedule.iter().find(|x| !fixture.is_empty() && mark_key(&x.tag) == fixture))
    };
    let words = row.map(|x| format!("{} {} {} {}", x.description, x.installation, x.notes, x.model).to_ascii_uppercase()).unwrap_or_default();
    let row_cite = row.map(|x| format!("{} type {}", x.source, x.tag)).unwrap_or_else(|| format!("type {mark}"));
    let pl_building = pl.is_some_and(|p| mounts_on_building(&p.pole));
    let install_up = row.map(|x| x.installation.to_ascii_uppercase()).unwrap_or_default();
    let coded = mount_code(&install_up);
    let row_pole = (pl.is_some() && !pl_building) || coded == Some(true) || pole_height_ft(&words).is_some() || has_any(&words, &r.pole.words);
    let row_building = pl_building
        || (!row_pole
            && (coded == Some(false)
                || has_any(&words, &r.building_mount_words)
                || words_of(&words).iter().any(|w| r.building_only_words.iter().any(|x| x == w))
                || words_of(&install_up).iter().any(|w| r.building_mount_installs.iter().any(|x| x == w))));
    Mounting { pl, row, words, row_cite, install_up, coded, row_pole, pl_building, row_building }
}

pub(crate) fn plan(sp: &BuildingSpec, read: &SiteRead, fit: &Fit, slab: &str, seq: &mut Seq) -> Built {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let sheet = read.sheet.as_str();
    let h = read.h;
    let mut out = Built::default();
    if !(h.is_finite() && h > 0.0) {
        return out;
    }
    let to_model = |p: [f64; 2]| fit.to_model(p);
    let building: Vec<[f64; 2]> = if fit.outline.len() >= 3 {
        fit.outline.clone()
    } else {
        super::ugplan::slab_box(sp, slab).map(|b| vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]).unwrap_or_default()
    };
    let placed_by = if fit.fitted() { format!("{sheet} (site plan, {})", fit.why) } else { format!("{sheet} (site plan; {})", fit.why) };
    // (1) The luminaires: each on its pole and base, unless on the building or a ground light. A
    // symbol only its circuit tags is what that circuit's load is (a sign, a charger: equipment).
    let mut light_ids: Vec<Option<usize>> = vec![None; read.lights.len()];
    let mut light_equip: Vec<Option<usize>> = vec![None; read.lights.len()];
    // Circuits a symbol brings to the site equipment its label names beside it (a sign's other
    // circuits tagged at its other symbol): that equipment's, no second one.
    let mut extra_circuits: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut light_top: Vec<f64> = vec![0.0; read.lights.len()];
    // The fixture schedule's pole or site types: an untyped site light is the one there is.
    let site_types: Vec<&cadaddy_walk3d::FixtureType> = sp
        .mep
        .fixture_schedule
        .iter()
        .filter(|x| has_any(&format!("{} {}", x.description, x.installation).to_ascii_uppercase(), &r.site_type_words))
        .collect();
    // The poles: the first head's tag index, its heads, its pole's centre, the angle between its
    // heads and the first's aim (radians).
    let mut multi: Vec<(usize, usize, [f64; 2], f64, f64)> = Vec::new();
    let mut mounted: Vec<String> = Vec::new();
    // The luminaires put on the building here (where, and where drawn), its walls' faces, and
    // whether the sheet is laid on the building well enough to place them by it.
    let mut taken: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let walls = wall_points(sp, slab, 0.5 * upf, upf);
    let spacing = r.building_lights_fit.spacing_ft.max(0.0) * upf;
    let sure = fit.fitted() || fit.method == "building linework" || fit.method == BY_LIGHTS;
    let mut unsure = 0usize;
    out.existing = read.existing;
    for (i, l) in read.lights.iter().enumerate() {
        let m = to_model(l.at);
        if l.existing {
            out.existing += 1;
            continue;
        }
        // Drawn on the building: its plans' (a marked type no building plan places is built on
        // it below).
        let drawn_on = building.len() >= 3 && (inside(&building, m) || nearest_on(&building, m).is_some_and(|q| dist(q, m) <= upf));
        if drawn_on && l.mark.is_empty() {
            out.lights_on_building += 1;
            continue;
        }
        let load = l.circuit.as_deref().and_then(|c| circuit_load(sp, c));
        let load_up = load.as_ref().map(|(d, _)| d.to_ascii_uppercase()).unwrap_or_default();
        let equipment_kind = (l.mark.is_empty() && !has_any(&load_up, &r.site_light_words))
            .then(|| r.equipment.iter().find(|k| has_any(&load_up, &k.words)).map(|k| (k.kind.clone(), k.height_in)))
            .flatten();
        if let (Some((kind, height_in)), Some((desc, src))) = (equipment_kind, load.as_ref()) {
            if let Some(qi) = read.equipment.iter().position(|q| q.kind == kind && box_gap(&q.bbox, &l.bbox) <= r.equipment_reach_h * h) {
                extra_circuits.entry(qi).or_default().extend(l.circuit.iter().flat_map(|c| c.split_whitespace().map(str::to_string)));
                continue;
            }
            // Site equipment its circuit's load names, where its symbol is drawn.
            seq.equipment += 1;
            let half = ((l.bbox[2] - l.bbox[0]).max(l.bbox[3] - l.bbox[1]) / 2.0 * fit.reg.scale()).max(0.5 * upf);
            let mut props = BTreeMap::new();
            props.insert("NAME".into(), desc.clone());
            props.insert("CIRCUIT".into(), l.circuit.clone().unwrap_or_default());
            props.insert("PROVENANCE".into(), "drawn".into());
            props.insert("TRADE".into(), "electrical".into());
            props.insert("BASIS".into(), format!("drawn on {placed_by}: a symbol its circuit tags; what it is, the circuit's load on {src}"));
            let mut sources = BTreeMap::new();
            sources.insert(super::utilityxfmr::SITE_SOURCE.to_string(), "outside the building".to_string());
            sources.insert(MARK.to_string(), sheet.to_string());
            sources.insert("position".into(), format!("drawn: {placed_by}"));
            sources.insert("height".into(), format!("rule: {}", r.equipment_source));
            sources.insert(key::CIRCUIT.into(), format!("drawn: the circuit tag by its symbol on {sheet}"));
            if let Some(x) = light_equip.get_mut(i) {
                *x = Some(out.equipment.len());
            }
            out.equipment.push(MepEquipment {
                tag: format!("SITE-{}-{}", kind.to_ascii_uppercase().replace('_', "-"), seq.equipment),
                kind,
                level: slab.to_string(),
                min: [m[0] - half, m[1] - half],
                max: [m[0] + half, m[1] + half],
                height_ft: height_in / 12.0,
                title: desc.clone(),
                properties: props,
                sources,
                confidence: 0.6,
                ..MepEquipment::default()
            });
            continue;
        }
        // An untyped site light: the photometric plan's pole there (Q6787), else the schedule's one
        // site type, else the luminaire tables' one pole light, else asked.
        let labelled = seq.assigned.get(&(sheet.to_string(), i)).cloned();
        let on_poles: Vec<&cadaddy_walk3d::PoleLightType> = sp.mep.pole_lights.iter().filter(|p| !mounts_on_building(&p.pole)).collect();
        let (mark, mark_from) = if !l.mark.is_empty() {
            (l.mark.clone(), "plan".to_string())
        } else if let Some((label, from, d, _)) = labelled {
            (label.clone(), format!("derived: the photometric plan {from} labels a pole light {label} {} ft from it ({})", ft(d), r.same_pole_source))
        } else if let [only] = site_types.as_slice() {
            (only.tag.clone(), format!("derived: the fixture schedule's one pole or site type ({}; {})", only.source, r.site_type_source))
        } else if let [only] = on_poles.as_slice() {
            (only.label.clone(), format!("derived: the luminaire tables' one site pole light ({}; {})", only.source, r.site_type_source))
        } else {
            out.findings.push(format!(
                "{sheet}: a site luminaire on {} marks no type and the fixture schedule has {} pole or site types: built untyped (which type is it?)",
                l.circuit.as_deref().unwrap_or("no circuit"),
                site_types.len()
            ));
            (String::new(), String::new())
        };
        // The same light on another site plan (within a few feet), or a pole the photometric plan
        // places where a site plan draws that pole light.
        let same_ft = if read.photometric_view { r.same_pole_ft.max(3.0) } else { 3.0 };
        if seq.lights.iter().any(|(p, k)| *k == mark && dist(*p, m) <= same_ft * upf)
            || (seq.photometric.contains(sheet) && seq.claimed.iter().any(|p| dist(*p, m) <= 0.1 * upf))
        {
            continue;
        }
        seq.lights.push((m, mark.clone()));
        let l = &Light { mark: mark.clone(), ..l.clone() };
        // Its pole light by its label (an arrangement, a mounting height: Q6787), and its type's
        // schedule row (by its mark, else its pole light's luminaire type).
        let Mounting { pl, row, words, row_cite, install_up, coded, row_pole, pl_building, row_building } = mounting(sp, &l.mark);
        let at_ft = [m[0] / upf, m[1] / upf];
        let mut e = ElementTag {
            id: format!("device:{slab}:{:.1},{:.1}", at_ft[0], at_ft[1]),
            kind: "device".into(),
            level: slab.to_string(),
            at_ft,
            ..Default::default()
        };
        e.set("type", l.mark.clone(), if mark_from.starts_with("derived") { "schedule" } else { "plan" });
        if !mark_from.is_empty() && mark_from != "plan" {
            e.set("type_basis", mark_from.clone(), "schedule");
        }
        e.set(
            key::DEVICE_TYPE,
            if l.mark.is_empty() { "luminaire (site, type not marked)".to_string() } else { format!("luminaire {}", l.mark) },
            "schedule",
        );
        e.set(key::DEVICE_KIND, "luminaire", "schedule");
        e.set(key::IFC_CLASS, "IfcLightFixture", "schedule");
        e.set("sheet", sheet, "plan");
        e.set("symbol", l.symbol.map(|s| s.hex()).unwrap_or_default(), "plan");
        e.set(MARK, format!("drawn on {placed_by}"), "plan");
        if has_any(&words, &r.ground_words) {
            e.set("mount", "floor", "schedule");
            e.set(key::MOUNT_HEIGHT_IN, "0", "schedule");
            e.set(key::MOUNT_HEIGHT_NOTE, format!("at grade: {row_cite} ({})", words.trim().chars().take(80).collect::<String>()), "schedule");
            if let Some(x) = light_ids.get_mut(i) {
                *x = Some(out.tags.len());
            }
            out.tags.push(e);
            continue;
        }
        // A pole only where the schedule names one, or a light no row mounts stands clear of the
        // building in the lot: a wall pack or a canopy light is the building's ([`mounting`]).
        let clear_ft = if building.len() >= 3 { nearest_on(&building, m).map_or(f64::INFINITY, |q| dist(q, m) / upf) } else { f64::INFINITY };
        if drawn_on || row_building || (!row_pole && clear_ft < r.pole_clear_ft) {
            out.lights_on_building += 1;
            if !drawn_on {
                out.lights_mounted_on_building += 1;
            }
            mounted.push(if drawn_on {
                format!("{} (drawn on the building)", l.mark)
            } else if let Some(p) = pl.filter(|_| pl_building) {
                format!("{} ({} mounts it {})", l.mark, p.source, p.pole.to_ascii_lowercase())
            } else if coded == Some(false) {
                format!("{} ({row_cite} mounting {}: on the building; {})", l.mark, install_up.trim(), r.mount_codes.source)
            } else if row_building {
                format!("{} ({row_cite} mounts it on the building)", l.mark)
            } else {
                format!("{} ({:.0} ft from the building, no pole in its row)", l.mark, clear_ft)
            });
            // A type the building's plans place nowhere is built here, on the building: each tag a
            // luminaire on the wall (or under the canopy) nearest where the site plan draws it.
            let key = mark_key(&l.mark);
            let placed = sp.tags.iter().any(|t| {
                t.kind == "device"
                    && !t.fields.contains_key(MARK)
                    && t.fields.get("type").is_some_and(|f| !key.is_empty() && mark_key(&f.value) == key)
            });
            if !placed && !key.is_empty() && building.len() >= 3 {
                // On its wall: its row's words or code say so, or no row mounts it and it is drawn
                // by the wall (`pole_clear_source`).
                // A luminaire table's mounting (`ON BUILDING`) and height govern (Q6787's table).
                let pl_words = pl.filter(|_| pl_building).map(|p| format!("{} {}", p.pole, p.description).to_ascii_uppercase()).unwrap_or_default();
                let pl_height = pl.filter(|_| pl_building).and_then(|p| p.mounting_height_ft).filter(|m| m.is_finite() && *m > 0.0);
                let on_wall = (!drawn_on && !row_building)
                    || words_of(&format!("{words} {pl_words}")).iter().any(|w| r.building_light.wall_words.iter().any(|x| x == w))
                    || words_of(&install_up).iter().any(|w| w.len() <= 3 && r.building_light.wall_letters.iter().any(|x| w.contains(x.as_str())));
                let spots: Vec<[f64; 2]> = if l.heads_at.is_empty() { vec![l.at] } else { l.heads_at.clone() };
                for at in spots.into_iter().take(r.max_heads.max(1)) {
                    let drawn = to_model(at);
                    // A wall light on the exterior wall face nearest where it is drawn; under the
                    // canopy where it is drawn on the building, else on its outline's nearest point.
                    // Never two on one spot the plan draws apart (`building_lights_fit`).
                    let apart = |q: [f64; 2]| taken.iter().all(|(t, td)| dist(*t, q) >= spacing || dist(*td, drawn) < spacing);
                    let (q, on_face) = if on_wall && !walls.is_empty() {
                        (free_spot(&walls, drawn, &apart), true)
                    } else {
                        match if drawn_on { Some(drawn) } else { nearest_on(&building, drawn) } {
                            Some(q) if apart(q) || walls.is_empty() => (q, false),
                            Some(_) => (free_spot(&walls, drawn, &apart), true),
                            None => continue,
                        }
                    };
                    taken.push((q, drawn));
                    let q_ft = [q[0] / upf, q[1] / upf];
                    let mut b = ElementTag { id: format!("device:{slab}:{:.1},{:.1}", q_ft[0], q_ft[1]), at_ft: q_ft, ..e.clone() };
                    if let (true, Some(m), Some(p)) = (on_wall, pl_height, pl) {
                        b.set("mount", "wall", "schedule");
                        b.set(key::MOUNT_HEIGHT_IN, ft(m * 12.0), "schedule");
                        b.set(
                            key::MOUNT_HEIGHT_NOTE,
                            format!("schedule: {} ft above grade, {} {} ({})", ft(m), p.source, p.label, p.pole),
                            "schedule",
                        );
                    } else if on_wall {
                        b.set("mount", "wall", "rule");
                        b.set(key::MOUNT_HEIGHT_IN, ft(r.building_light.wall_height_in), "rule");
                        b.set(key::MOUNT_HEIGHT_NOTE, format!("rule: {}", r.building_light.height_source), "rule");
                    } else {
                        b.set("mount", "ceiling", "schedule");
                        b.set(key::MOUNT_HEIGHT_NOTE, format!("under the building's canopy or soffit: its height the canopy's ({row_cite})"), "rule");
                    }
                    b.set(
                        "position_basis",
                        format!(
                            "derived: drawn on {placed_by} {} ({})",
                            if on_face {
                                format!("{} ft from the building's exterior wall face, put on it at the nearest free point", ft(dist(drawn, q) / upf))
                            } else if drawn_on {
                                "on the building, where it is drawn".to_string()
                            } else {
                                format!("{} ft from the building, put on its outline at the nearest point", ft(dist(drawn, q) / upf))
                            },
                            r.building_light.source
                        ),
                        "rule",
                    );
                    if !sure {
                        b.set(
                            "position_unsure",
                            format!(
                                "where on the building is it? {sheet} is not laid on the building ({}): put on the wall nearest the side it is drawn on, unsure",
                                fit.method
                            ),
                            "rule",
                        );
                        b.issues.push("position_unsure".into());
                        unsure += 1;
                    }
                    out.tags.push(b);
                    out.lights_built_on_building += 1;
                }
            }
            continue;
        }
        // Its pole light's heights (Q6787): the heads at the table's mounting height above grade,
        // the pole that less its base (the documents' pole and base, else the base rule's).
        let from_table = pl.and_then(|p| match (p.pole_ft, p.base_ft, p.mounting_height_ft) {
            (Some(pf), Some(bf), m) => Some((
                pf,
                bf * 12.0,
                format!(
                    "schedule: {} ft pole on a {} ft base ({}{})",
                    ft(pf),
                    ft(bf),
                    p.pole_source,
                    m.map(|m| format!("; heads {} ft above grade, {}", ft(m), p.source)).unwrap_or_default()
                ),
            )),
            (_, _, Some(m)) => {
                let base_in = base_for((m - base_for(m)[3] / 12.0).max(1.0))[3];
                let pf = (m - base_in / 12.0).max(1.0);
                Some((
                    pf,
                    base_in,
                    format!("schedule: heads {} ft above grade ({}) less its base {} in ({})", ft(m), p.source, ft(base_in), r.mounting_source),
                ))
            }
            (Some(pf), None, None) => Some((pf, base_for(pf)[3], format!("schedule: {} ft pole ({})", ft(pf), p.source))),
            _ => None,
        });
        // Else the heads' mounting height its tag prints (`S1 @ 25'`): the pole that less its base.
        let from_table = from_table.or_else(|| {
            l.mount_ft.map(|m| {
                let base_in = base_for((m - base_for(m)[3] / 12.0).max(1.0))[3];
                let pf = (m - base_in / 12.0).max(1.0);
                let printed = l.mount_from.clone().unwrap_or_else(|| "its tag".to_string());
                (
                    pf,
                    base_in,
                    format!("plan: {printed} prints its heads {} ft above grade, less its base {} in ({})", ft(m), ft(base_in), r.tag_mount_source),
                )
            })
        });
        let (pole_ft, height_from) =
            match from_table.as_ref().map(|(pf, _, why)| (*pf, why.clone())).or_else(|| pole_height_ft(&words).map(|v| (v, String::new()))) {
                Some((v, why)) if !why.is_empty() => (v, why),
                Some((v, _)) => (v, format!("schedule: {row_cite}")),
                None if row_pole => (r.pole.default_height_ft, format!("rule: {}", r.pole.height_source)),
                None => (
                    r.pole.default_height_ft,
                    format!(
                        "rule: a luminaire no schedule row mounts, standing {} ft clear of the building, is on a pole ({}); {}",
                        ft(clear_ft.min(9_999.0)),
                        r.pole_clear_source,
                        r.pole.height_source
                    ),
                ),
            };
        // Its heads: its pole light's arrangement, else the schedule's, else the symbol's, else
        // the tags at it.
        // Its heads: its pole light's arrangement, else the count its tag prints (`(2)S1`), else
        // the schedule row's words (`SINGLE HEAD`, `TWIN`) with the tags at it, else the heads its
        // symbol draws or the tags at it.
        let heads = match (pl, l.tagged_heads, row_heads(&words)) {
            (Some(p), ..) => p.heads as usize,
            (None, Some(n), _) => n,
            (None, None, Some(n)) => n.max(l.tags),
            // Each head tagged (a photometric plan's): its tags; else what its symbol draws.
            (None, None, None) if l.tags > 1 => l.tags,
            (None, None, None) => l.heads_drawn,
        }
        .clamp(1, r.max_heads.max(1));
        let spread = pl
            .and_then(|p| p.spread_deg)
            .or_else(|| r.heads.iter().find(|x| x.heads == heads).and_then(|x| x.spread_deg))
            .unwrap_or(360.0 / heads as f64);
        let mut base = base_for(pole_ft);
        if let Some((_, base_in, _)) = &from_table {
            base[3] = *base_in;
        }
        let above_ft = base[3] / 12.0;
        let top_in = base[3] + pole_ft * 12.0;
        if let Some(t) = light_top.get_mut(i) {
            *t = above_ft;
        }
        let height_src = ["schedule", "plan"].into_iter().find(|w| height_from.starts_with(w)).unwrap_or("rule");
        e.set("mount", "pole", "schedule");
        e.set(key::MOUNT_HEIGHT_IN, ft(top_in), height_src);
        e.set(key::MOUNT_HEIGHT_NOTE, format!("on its {} ft pole ({height_from}) on its base {} in above grade", ft(pole_ft), ft(base[3])), "rule");
        e.set("above_grade_in", ft(top_in), height_src);
        e.set("grade", r.grade_unread.clone(), "rule");
        seq.poles += 1;
        out.poles += 1;
        let n = seq.poles;
        let pole_tag = format!("POLE-{n}");
        e.set("pole", pole_tag.clone(), "rule");
        // Each head's product and watts: its pole light's, else its type's row.
        if let Some(w) = pl
            .and_then(|p| p.watts)
            .map(|w| (w, pl.map(|p| p.source.clone()).unwrap_or_default()))
            .or_else(|| row.and_then(|x| x.va.map(|v| (v, row_cite.clone()))))
        {
            e.set("watts", ft(w.0), "schedule");
            e.set("watts_source", w.1, "schedule");
        }
        if let Some(p) = pl {
            e.set("pole_light", p.label.clone(), "schedule");
            if !p.description.is_empty() {
                e.set("product", p.description.clone(), "schedule");
            }
            e.set(
                "arrangement",
                format!(
                    "{} head(s){} ({}; {})",
                    p.heads,
                    if p.arrangement.is_empty() { String::new() } else { format!(", {}", p.arrangement) },
                    p.source,
                    r.arrangement_source
                ),
                "schedule",
            );
        }
        // The heads' aim: the first away from the building, the others round the pole.
        let away = nearest_on(&building, m).filter(|q| dist(*q, m) > 1e-9).map_or(0.0, |q| (m[1] - q[1]).atan2(m[0] - q[0]));
        let half = r.pole.size_in / 24.0 * upf;
        let mut props = BTreeMap::new();
        props.insert("POLE HEIGHT".into(), format!("{} ft", ft(pole_ft)));
        props.insert("HEADS".into(), heads.to_string());
        props.insert("BASE ABOVE GRADE".into(), format!("{} in", ft(base[3])));
        props.insert("MOUNTING HEIGHT".into(), format!("{} ft above grade", ft(top_in / 12.0)));
        props.insert("GRADE".into(), r.grade_unread.clone());
        if let Some(p) = pl {
            props.insert("TYPE".into(), p.label.clone());
            if !p.pole.is_empty() {
                props.insert("POLE TYPE".into(), p.pole.clone());
            }
        }
        props.insert("FOR".into(), format!("luminaire {} at {:.1}, {:.1} ft", l.mark, at_ft[0], at_ft[1]));
        props.insert("PROVENANCE".into(), "derived".into());
        props.insert("TRADE".into(), "electrical".into());
        props.insert("BASIS".into(), format!("the luminaire's pole: {height_from}; {}", r.pole.size_source));
        let mut sources = BTreeMap::new();
        sources.insert(super::utilityxfmr::SITE_SOURCE.to_string(), "outside the building".to_string());
        sources.insert(MARK.to_string(), sheet.to_string());
        sources.insert("position".into(), format!("drawn: its luminaire on {placed_by}"));
        sources.insert("height".into(), height_from.clone());
        sources.insert("size".into(), format!("rule: {}", r.pole.size_source));
        out.equipment.push(MepEquipment {
            tag: pole_tag.clone(),
            kind: "pole".into(),
            level: slab.to_string(),
            min: [m[0] - half, m[1] - half],
            max: [m[0] + half, m[1] + half],
            bottom_ft: above_ft,
            height_ft: pole_ft,
            title: format!("light pole for {}", l.mark),
            properties: props,
            sources,
            confidence: 0.6,
            ..MepEquipment::default()
        });
        let rad = base[1] / 24.0 * upf;
        out.concrete.push(ConcreteElement {
            id: format!("{CONCRETE_PREFIX}{n}"),
            kind: "pole_base".into(),
            level: slab.to_string(),
            min: [m[0] - rad, m[1] - rad],
            max: [m[0] + rad, m[1] + rad],
            depth_in: base[2] + base[3],
            top_ft: above_ft,
            round: true,
            earth_formed: true,
            owner: "electrical".into(),
            source: format!(
                "inferred: {sheet} pole light {} ({} ft pole): {} in round, {} in deep, {} in above grade; {}",
                l.mark,
                ft(pole_ft),
                ft(base[1]),
                ft(base[2]),
                ft(base[3]),
                r.pole.base_source
            ),
            equipment: pole_tag,
            ..ConcreteElement::default()
        });
        if let Some(x) = light_ids.get_mut(i) {
            *x = Some(out.tags.len());
        }
        out.heads += heads;
        multi.push((out.tags.len(), heads, m, spread.to_radians(), away));
        out.tags.push(e);
    }
    if unsure > 0 {
        out.findings.push(format!(
            "{sheet}: {unsure} luminaire(s) on the building put on the wall nearest the side each is drawn on, unsure: the sheet is not laid on the building ({}; where on the building is each?)",
            fit.method
        ));
    }
    if !mounted.is_empty() {
        out.findings.push(format!(
            "{sheet}: {} luminaire(s) on the building, not on poles ({} built on it here: types no building plan places), else left to the building's plans: {} ({})",
            mounted.len(),
            out.lights_built_on_building,
            mounted.iter().take(12).cloned().collect::<Vec<_>>().join(", "),
            r.building_mount_source
        ));
    }
    if out.existing > 0 {
        out.findings.push(format!("{sheet}: {} item(s) labelled existing left out ({})", out.existing, r.existing_source));
    }
    if read.unmarked > 0 {
        out.findings.push(format!("{sheet}: {} type mark(s) with no symbol by them read as no luminaire ({})", read.unmarked, r.legend_source));
    }
    // (2) The site equipment: where the site plan draws it.
    let mut equip_at: Vec<Option<([f64; 2], [f64; 2], String)>> = vec![None; read.equipment.len()];
    for (i, q) in read.equipment.iter().enumerate() {
        let corners = [[q.bbox[0], q.bbox[1]], [q.bbox[2], q.bbox[1]], [q.bbox[2], q.bbox[3]], [q.bbox[0], q.bbox[3]]];
        let mb = bbox_of(&corners.iter().map(|p| to_model(*p)).collect::<Vec<_>>());
        let mc = centre(&mb);
        // In the building: its floor plan's (a box by the switchboard), not site work.
        if building.len() >= 3 && inside(&building, mc) {
            out.equipment_on_building += 1;
            continue;
        }
        // The gear step's transformer (proposed by rule outside the slab edge) is this one: moved
        // to where the site plan draws it, its size kept.
        let existing = sp.mep.equipment.iter().find(|e| {
            super::utilityxfmr::is_site(e)
                && !e.sources.contains_key(MARK)
                && e.kind.eq_ignore_ascii_case(&q.kind)
                && !out.moved.iter().any(|(t, ..)| t.eq_ignore_ascii_case(&e.tag))
        });
        if let Some(x) = existing {
            let (w, d) = ((x.max[0] - x.min[0]).abs() / 2.0, (x.max[1] - x.min[1]).abs() / 2.0);
            let why = format!("drawn on {placed_by} ({}); was placed by rule: {}", q.label, x.sources.get("position").cloned().unwrap_or_default());
            out.moved.push((x.tag.clone(), [mc[0] - w, mc[1] - d], [mc[0] + w, mc[1] + d], why));
            if let Some(v) = equip_at.get_mut(i) {
                *v = Some((mc, [mc[0] - w, mc[1] - d], x.tag.clone()));
            }
            continue;
        }
        seq.equipment += 1;
        let tag =
            if q.kind == "transformer" && q.utility && !sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&super::utilityxfmr::rules().tag))
            {
                super::utilityxfmr::rules().tag.clone()
            } else {
                format!("SITE-{}-{}", q.kind.to_ascii_uppercase().replace('_', "-"), seq.equipment)
            };
        let in_grade = q.kind == "pull_box";
        // A box (Q6901): where its symbol is drawn, its size its note's or its kind's default,
        // never the extent of what is drawn round it.
        let box_size = r.boxes.size_of(&q.kind);
        let (mb, size_from) = match box_size {
            Some(bs) => {
                let [w, d] = q.noted_in.unwrap_or(bs.size_in);
                let (hw, hd) = (w / 24.0 * upf, d / 24.0 * upf);
                let from = match (&q.noted_in, &q.told_by) {
                    (Some(_), Some(by)) => format!("noted: {by} ({})", r.boxes.size_source),
                    _ => format!("rule: {}", bs.source),
                };
                ([mc[0] - hw, mc[1] - hd, mc[0] + hw, mc[1] + hd], from)
            }
            None => (mb, format!("drawn: its symbol on {sheet}")),
        };
        let mut props = BTreeMap::new();
        props.insert("NAME".into(), q.label.clone());
        props.insert("PROVENANCE".into(), "drawn".into());
        props.insert("TRADE".into(), "electrical".into());
        let basis = match (box_size, &q.told_by) {
            (Some(_), Some(by)) => format!("drawn on {placed_by} (its mark at its symbol); told by {by}; {}", r.boxes.tie_source),
            (Some(_), None) => format!("drawn on {placed_by} (its mark at its symbol); {}", r.boxes.marks_source),
            _ => format!("drawn on {placed_by}; its height the kind's usual: {}", r.equipment_source),
        };
        props.insert("BASIS".into(), basis);
        let mounting = match (box_size, &q.serves) {
            (Some(bs), Some(on)) if !in_grade => format!("{} ({on})", bs.mounting),
            (Some(bs), _) => bs.mounting.clone(),
            _ if in_grade => "in grade".into(),
            _ => "on a concrete pad".into(),
        };
        props.insert("MOUNTING".into(), mounting);
        if let Some(on) = &q.serves {
            props.insert("SERVES".into(), on.chars().take(r.label_max_chars).collect());
        }
        if q.utility {
            props.insert("FURNISHED BY".into(), super::utilityxfmr::rules().furnished_by.clone());
        }
        let mut sources = BTreeMap::new();
        sources.insert(super::utilityxfmr::SITE_SOURCE.to_string(), "outside the building".to_string());
        sources.insert(MARK.to_string(), sheet.to_string());
        sources.insert("position".into(), format!("drawn: {placed_by}"));
        sources.insert("size".into(), size_from);
        sources.insert("symbol".into(), q.symbol.hex());
        sources.insert("height".into(), format!("rule: {}", r.equipment_source));
        let height_ft = q.height_in / 12.0;
        out.equipment.push(MepEquipment {
            tag: tag.clone(),
            kind: q.kind.clone(),
            level: slab.to_string(),
            min: [mb[0], mb[1]],
            max: [mb[2], mb[3]],
            bottom_ft: if in_grade { -height_ft } else { 0.0 },
            height_ft,
            title: q.label.clone(),
            properties: props,
            sources,
            confidence: 0.7,
            ..MepEquipment::default()
        });
        if !in_grade && box_size.is_none() {
            let x = super::utilityxfmr::rules();
            out.pads.push(PadDecision {
                equipment: tag.clone(),
                required: Some(true),
                basis: format!("{} stands on the site: on a concrete pad ({})", q.label, x.pad_source),
                owner: if q.utility { x.pad_owner.clone() } else { "electrical".into() },
                margin_in: Some(x.pad_margin_in),
                height_in: Some(x.pad_height_in),
                ..PadDecision::default()
            });
        }
        if let Some(v) = equip_at.get_mut(i) {
            *v = Some((mc, [mb[0], mb[1]], tag));
        }
    }
    for l in &read.unplaced_labels {
        out.findings.push(format!(
            "{sheet}: \"{}\" names site equipment with no symbol by it: not built (locate it)",
            l.chars().take(80).collect::<String>()
        ));
    }
    // (3) The drawn lines and what each ends at.
    let reach = r.line_end_reach_h * h;
    let at_end = |p: [f64; 2]| -> Option<Obj> {
        let mut best: Option<(f64, Obj)> = None;
        let mut consider = |d: f64, o: Obj| {
            if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, o));
            }
        };
        for (i, l) in read.lights.iter().enumerate() {
            consider(gap(&l.bbox, p), Obj::Light(i));
        }
        for (i, q) in read.equipment.iter().enumerate() {
            consider(gap(&q.bbox, p), Obj::Equip(i));
        }
        for (i, t) in read.tags.iter().enumerate() {
            consider(gap(&t.bbox, p) + 0.5 * reach, Obj::Tag(i));
        }
        // The outline the fit chose, as it carries it (another may have as many corners).
        let sheet_outline = Some(fit.sheet_outline.as_slice()).filter(|o| o.len() >= 3);
        if let Some(q) = sheet_outline.filter(|_| fit.method != "view centre").and_then(|o| nearest_on(o, p)) {
            consider(dist(q, p) + 0.25 * reach, Obj::Building);
        }
        best.map(|(_, o)| o)
    };
    let nt = net(&read.segs, h);
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, c) in nt.comp.iter().enumerate() {
        let g = groups.entry(*c).or_default();
        if g.len() <= MAX_COMPONENT {
            g.push(i);
        }
    }
    struct Line {
        pts: Vec<[f64; 2]>,
        ends: (Option<Obj>, Option<Obj>),
    }
    let mut lines: Vec<Line> = Vec::new();
    for members in groups.values().filter(|m| m.len() <= MAX_COMPONENT) {
        // Only a line ending at one of the site's objects can be a run.
        let near_any = members.iter().filter_map(|i| read.segs.get(*i)).any(|s| at_end(s.a).is_some() || at_end(s.b).is_some());
        if !near_any {
            continue;
        }
        let pts = line_path(&read.segs, members, &nt.joins);
        let (Some(a), Some(z)) = (pts.first().copied(), pts.last().copied()) else { continue };
        let ends = (at_end(a), at_end(z));
        // A line run through a pole on its way (a circuit drawn pole to pole in one stroke): a
        // run between each two objects along it.
        let mut cum = vec![0.0];
        for w in pts.windows(2) {
            if let [p, q] = w {
                cum.push(cum.last().copied().unwrap_or(0.0) + dist(*p, *q));
            }
        }
        let total = cum.last().copied().unwrap_or(0.0);
        let mut stops: Vec<(f64, Obj)> = Vec::new();
        // Only a line that ends at one of the site's objects (a curb passing two poles is none).
        let ends_at_one = ends.0.is_some() || ends.1.is_some();
        for (i, l) in read.lights.iter().enumerate().filter(|_| ends_at_one) {
            let o = Some(Obj::Light(i));
            if o == ends.0 || o == ends.1 {
                continue;
            }
            let best = pts
                .windows(2)
                .zip(&cum)
                .filter_map(|(w, c0)| match w {
                    [p, q] => {
                        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                        let l2 = dx * dx + dy * dy;
                        let t = if l2 > 1e-18 { (((l.at[0] - p[0]) * dx + (l.at[1] - p[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                        let foot = [p[0] + t * dx, p[1] + t * dy];
                        Some((gap(&l.bbox, foot), c0 + t * l2.sqrt()))
                    }
                    _ => None,
                })
                .min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, at)) = best.filter(|(g, at)| *g <= reach && *at > reach && *at < total - reach) {
                stops.push((at, Obj::Light(i)));
            }
        }
        if stops.is_empty() {
            lines.push(Line { pts, ends });
            continue;
        }
        stops.sort_by(|x, y| x.0.total_cmp(&y.0));
        let point_at = |s: f64| -> [f64; 2] {
            let k = cum.iter().rposition(|c| *c <= s).unwrap_or(0);
            match (pts.get(k), pts.get(k + 1), cum.get(k), cum.get(k + 1)) {
                (Some(p), Some(q), Some(c0), Some(c1)) if c1 - c0 > 1e-12 => {
                    let t = (s - c0) / (c1 - c0);
                    [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]
                }
                (Some(p), ..) => *p,
                _ => a,
            }
        };
        let piece = |s0: f64, s1: f64| -> Vec<[f64; 2]> {
            let mut v = vec![point_at(s0)];
            v.extend(pts.iter().zip(&cum).filter(|(_, c)| **c > s0 && **c < s1).map(|(p, _)| *p));
            v.push(point_at(s1));
            v
        };
        let mut from = (0.0, ends.0);
        for (at, o) in stops {
            lines.push(Line { pts: piece(from.0, at), ends: (from.1, Some(o)) });
            from = (at, Some(o));
        }
        lines.push(Line { pts: piece(from.0, total), ends: (from.1, ends.1) });
    }
    // Two objects one drawn run: the shortest line between them (a dashed circuit beside a curb
    // that reaches both is the circuit).
    {
        let key = |l: &Line| match l.ends {
            (Some(a), Some(b)) if a != b => Some(if a < b { (a, b) } else { (b, a) }),
            _ => None,
        };
        let mut best: BTreeMap<(Obj, Obj), (usize, f64)> = BTreeMap::new();
        for (i, l) in lines.iter().enumerate() {
            if let Some(k) = key(l) {
                let len = path_len(&l.pts);
                if best.get(&k).is_none_or(|(_, b)| len < *b) {
                    best.insert(k, (i, len));
                }
            }
        }
        let keep: BTreeSet<usize> = best.values().map(|(i, _)| *i).collect();
        let mut i = 0usize;
        lines.retain(|l| {
            let ok = key(l).is_none() || keep.contains(&i);
            i += 1;
            ok
        });
    }
    // A note's leader: the line from the note to the run it names.
    let called: Vec<Option<usize>> = read
        .notes
        .iter()
        .map(|n| {
            let near_note = |p: [f64; 2]| gap(&n.bbox, p) <= 1.5 * h;
            let leader_end = groups
                .values()
                .filter(|m| m.len() <= 64)
                .filter_map(|m| {
                    let ends: Vec<[f64; 2]> = m.iter().filter_map(|i| read.segs.get(*i)).flat_map(|s| [s.a, s.b]).collect();
                    ends.iter().any(|p| near_note(*p)).then(|| ends.iter().copied().max_by(|a, b| gap(&n.bbox, *a).total_cmp(&gap(&n.bbox, *b))))?
                })
                .find(|p| gap(&n.bbox, *p) > 1.5 * h);
            let target = leader_end.unwrap_or_else(|| centre(&n.bbox));
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let d = l.pts.windows(2).filter_map(|w| match w {
                        [a, b] => Some(seg_dist(target, *a, *b)),
                        _ => None,
                    });
                    (i, d.fold(f64::INFINITY, f64::min))
                })
                .filter(|(_, d)| *d <= if leader_end.is_some() { reach } else { 2.0 * h })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        })
        .collect();
    let note_of = |line: usize| read.notes.iter().zip(&called).find(|(_, c)| **c == Some(line)).map(|(n, _)| n);
    // (4) The circuits: those tagged by a symbol; each other tag's luminaire, and those its drawn
    // lines reach.
    let built_light = |i: usize| light_ids.get(i).copied().flatten().is_some() || light_equip.get(i).copied().flatten().is_some();
    let mut light_circuit: Vec<Option<String>> = read.lights.iter().enumerate().map(|(i, l)| l.circuit.clone().filter(|_| built_light(i))).collect();
    let mut links: Vec<(usize, usize)> = Vec::new();
    for l in &lines {
        if let (Some(Obj::Light(a)), Some(Obj::Light(b))) = l.ends
            && a != b
        {
            links.push((a, b));
        }
    }
    let spread = |light_circuit: &mut Vec<Option<String>>, home: usize, label: &str| {
        let mut stack = vec![home];
        let mut steps = 0usize;
        while let Some(i) = stack.pop() {
            steps += 1;
            if steps > 10 * MAX_ITEMS || light_circuit.get(i).is_some_and(|c| c.as_deref().is_some_and(|x| x != label)) {
                continue;
            }
            if light_circuit.get(i).is_some_and(Option::is_some) && i != home {
                continue;
            }
            if let Some(c) = light_circuit.get_mut(i) {
                *c = Some(label.to_string());
            }
            for (a, b) in &links {
                let other = if *a == i {
                    *b
                } else if *b == i {
                    *a
                } else {
                    continue;
                };
                if light_circuit.get(other).is_some_and(Option::is_none) && built_light(other) {
                    stack.push(other);
                }
            }
        }
    };
    for (ti, t) in read.tags.iter().enumerate() {
        let drawn = lines.iter().find_map(|l| match l.ends {
            (Some(Obj::Tag(x)), Some(Obj::Light(y))) | (Some(Obj::Light(y)), Some(Obj::Tag(x))) if x == ti => Some(y),
            _ => None,
        });
        let home = drawn.or_else(|| {
            read.lights
                .iter()
                .enumerate()
                .filter(|(i, _)| built_light(*i))
                .map(|(i, l)| (i, box_gap(&t.bbox, &l.bbox)))
                .filter(|(_, g)| *g <= r.symbol_reach_h * h)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        if let Some(home) = home {
            spread(&mut light_circuit, home, &t.label);
        }
    }
    // Those a circuit's drawn lines reach from its tagged symbols.
    for i in 0..read.lights.len() {
        if let Some(label) = read.lights.get(i).and_then(|l| l.circuit.clone()).filter(|_| built_light(i)) {
            spread(&mut light_circuit, i, &label);
        }
    }
    // A sheet of one circuit: its luminaires no line or tag puts on another are on it too.
    let mut inferred_links: Vec<(usize, usize)> = Vec::new();
    let labels: BTreeSet<&str> = read.tags.iter().map(|t| t.label.as_str()).collect();
    if let (1, Some(only)) = (labels.len(), labels.first()) {
        for (i, c) in light_circuit.iter_mut().enumerate() {
            if c.is_none() && built_light(i) {
                *c = Some((*only).to_string());
            }
        }
    }
    // Each circuit's objects no drawn line joins: joined to the nearest of the circuit's others,
    // straight (inferred), nearest first, the drawn links kept.
    let by_label: BTreeMap<String, Vec<usize>> = light_circuit.iter().enumerate().fold(BTreeMap::new(), |mut m, (i, c)| {
        if let Some(c) = c.as_ref().filter(|_| built_light(i)) {
            m.entry(c.clone()).or_insert_with(Vec::new).push(i);
        }
        m
    });
    for members in by_label.values() {
        let mut part: BTreeMap<usize, usize> = members.iter().map(|i| (*i, *i)).collect();
        let root = |part: &BTreeMap<usize, usize>, mut i: usize| {
            for _ in 0..members.len() + 1 {
                match part.get(&i) {
                    Some(p) if *p != i => i = *p,
                    _ => break,
                }
            }
            i
        };
        for (a, b) in &links {
            if part.contains_key(a) && part.contains_key(b) {
                let (ra, rb) = (root(&part, *a), root(&part, *b));
                part.insert(ra, rb);
            }
        }
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (x, i) in members.iter().enumerate() {
            for j in members.iter().skip(x + 1) {
                if let (Some(li), Some(lj)) = (read.lights.get(*i), read.lights.get(*j)) {
                    pairs.push((dist(li.at, lj.at), *i, *j));
                }
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        for (_, i, j) in pairs.into_iter().take(10 * MAX_ITEMS) {
            let (ri, rj) = (root(&part, i), root(&part, j));
            if ri != rj {
                part.insert(ri, rj);
                inferred_links.push((i, j));
            }
        }
    }
    for (i, c) in light_circuit.iter().enumerate() {
        let Some(label) = c else { continue };
        if let Some(Some(ix)) = light_ids.get(i)
            && let Some(e) = out.tags.get_mut(*ix)
        {
            e.set(key::CIRCUIT, label.clone(), "plan");
        }
        if let Some(Some(ix)) = light_equip.get(i)
            && let Some(e) = out.equipment.get_mut(*ix)
        {
            e.properties.insert("CIRCUIT".into(), label.clone());
        }
        for one in label.split_whitespace() {
            *out.circuits.entry(one.to_string()).or_default() += 1;
        }
    }
    let unassigned = (0..read.lights.len())
        .filter(|i| light_ids.get(*i).copied().flatten().is_some() && light_circuit.get(*i).is_some_and(Option::is_none))
        .count();
    if unassigned > 0 {
        out.findings.push(format!(
            "{sheet}: {unassigned} site luminaire(s) on no circuit the plan tags: built without their circuit (which circuit feeds them?)"
        ));
    }
    // The site equipment its labels name (a monument sign) on the panel schedules' circuits for
    // that load (their descriptions' site-load words): fed from them.
    let mut equip_circuits: Vec<(usize, Vec<String>)> = Vec::new();
    for (qi, q) in read.equipment.iter().enumerate() {
        if equip_at.get(qi).is_none_or(Option::is_none) {
            continue;
        }
        let up = q.label.to_ascii_uppercase();
        let words: Vec<&String> = r.site_load_words.iter().filter(|w| up.contains(w.as_str())).collect();
        // The circuits printed by it (and by its other symbols), else those its name's load is on.
        let mut found: Vec<String> = q.circuits.clone();
        for c in extra_circuits.get(&qi).into_iter().flatten() {
            if !found.contains(c) && found.len() < 12 {
                found.push(c.clone());
            }
        }
        let by_name = found.is_empty() && !words.is_empty();
        for ps in sp.mep.panel_schedules.iter().take(2_000).filter(|_| by_name) {
            for c in ps.circuits.iter().take(500) {
                let d = c.description.to_ascii_uppercase();
                if words.iter().any(|w| d.contains(w.as_str())) && found.len() < 12 {
                    found.push(format!("{}-{}", ps.panel.trim(), c.number.trim()));
                }
            }
        }
        if found.is_empty() {
            continue;
        }
        for f in &found {
            *out.circuits.entry(f.clone()).or_default() += 1;
        }
        if let Some(Some((_, _, tag))) = equip_at.get(qi)
            && let Some(e) = out.equipment.iter_mut().find(|e| e.tag.eq_ignore_ascii_case(tag))
        {
            e.properties.insert("CIRCUIT".into(), found.join(", "));
            // Where its circuits come from (Q6321): the element's circuit property cites it.
            let from = if by_name {
                format!("schedule: the panel schedules' circuits for its load ({})", q.label.chars().take(60).collect::<String>())
            } else {
                format!("drawn: the circuit tags by its symbol on {sheet}")
            };
            e.sources.insert(key::CIRCUIT.into(), from);
        }
        equip_circuits.push((qi, found));
    }
    // (5) The runs.
    let model_end = |o: Obj, fallback: [f64; 2]| -> [f64; 2] {
        match o {
            Obj::Light(i) => read.lights.get(i).map_or(to_model(fallback), |l| to_model(l.at)),
            Obj::Equip(i) => equip_at.get(i).cloned().flatten().map_or(to_model(fallback), |(c, ..)| c),
            Obj::Tag(_) => to_model(fallback),
            Obj::Building => nearest_on(&building, to_model(fallback)).unwrap_or(to_model(fallback)),
        }
    };
    let top_at = |o: Obj| -> f64 {
        match o {
            Obj::Light(i) => light_top.get(i).copied().unwrap_or(0.0) + r.stub_top_ft,
            _ => r.stub_top_ft,
        }
    };
    let feeder_from = |o: Obj| match o {
        Obj::Equip(i) => {
            equip_at.get(i).cloned().flatten().and_then(|(_, _, tag)| sp.mep.feeders.iter().find(|f| f.from.eq_ignore_ascii_case(&tag)).cloned())
        }
        _ => None,
    };
    // The circuits a run carries (Q6348): its luminaires' and its equipment's, so its conductors
    // are pulled and its raceway sized by them.
    let carried = |o: Option<Obj>| -> Vec<String> {
        match o {
            Some(Obj::Light(i)) => light_circuit.get(i).cloned().flatten().into_iter().collect(),
            Some(Obj::Equip(i)) => equip_circuits.iter().find(|(q, _)| *q == i).map(|(_, f)| f.clone()).unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    let label_of = |ends: [Option<Obj>; 2]| -> Option<String> {
        let mut all: Vec<String> = Vec::new();
        for c in ends.into_iter().flat_map(carried) {
            if !all.contains(&c) && all.len() < 12 {
                all.push(c);
            }
        }
        (!all.is_empty()).then(|| all.join(","))
    };
    // Each run of a circuit carries it in its id (its sheet and number).
    let circuit_id = |out: &Built, label: Option<&str>| label.map(|l| super::ugcircuit::run_id(slab, l, format!("{sheet}.{}", out.runs.len())));
    let add_run = |out: &mut Built, pts: Vec<[f64; 2]>, ends: [Option<Obj>; 2], made: Made, note: Option<&Note>, why: &str, branch: bool| {
        let label = if note.is_none() { label_of(ends) } else { None };
        let (count, size, size_from) = match note {
            Some(n) => (
                n.callout.count.clamp(1, MAX_CONDUITS),
                n.callout.size_in.unwrap_or(if branch { r.branch_conduit_in } else { super::keynotes::BURIED_MIN_IN }),
                if n.callout.size_in.is_some() {
                    format!("note: {}", n.callout.cite())
                } else {
                    format!("rule: the note gives no size ({})", r.branch_conduit_source)
                },
            ),
            None if branch => (1, r.branch_conduit_in, format!("rule: {}", r.branch_conduit_source)),
            None => (1, super::keynotes::BURIED_MIN_IN, "rule: smallest trade size (no note or schedule gives it)".to_string()),
        };
        let mut basis = match note {
            Some(n) => format!("{why}; called by {}: {}", n.callout.cite(), n.callout.text.chars().take(160).collect::<String>()),
            None => why.to_string(),
        };
        if count > 1 {
            basis = format!("{basis}; {} conduits, {}", count, r.parallel_source);
        }
        // A note's run is the work it calls (as the underground plan marks its own: Validate
        // counts it called), at the note's cover, with its steel elbows; its route drawn or
        // inferred.
        let called = note.map(|n| {
            format!(
                "{}{} ({}{})",
                super::ugplan::CALLED_PREFIX,
                n.callout.cite(),
                n.callout.what,
                if n.callout.steel_ells { format!(", {}", super::ugplan::STEEL_ELLS) } else { String::new() }
            )
        });
        let cover = note.and_then(|n| n.callout.cover_in).filter(|c| c.is_finite() && *c > 0.0).unwrap_or(r.cover_in);
        let bottom = -(cover + size) / 12.0;
        let mark = |mut run: MepRun| {
            if let Some(c) = &called {
                run.height_source.clone_from(c);
            }
            run.bottoms_ft.iter_mut().for_each(|b| *b = bottom);
            run
        };
        // Parallel conduits side by side in their trench, each its own run.
        let pitch = (size + r.parallel_spacing_in.max(0.0)) / 12.0 * upf;
        for k in 0..count {
            let pts = offset_path(&pts, (f64::from(k) - f64::from(count - 1) / 2.0) * pitch);
            if pts.len() >= 2 {
                let mut run = mark(buried(slab, sheet, pts.clone(), size, made, basis.clone(), &size_from));
                run.id = circuit_id(out, label.as_deref()).unwrap_or_default();
                out.runs.push(run);
            }
            for (o, p) in ends.iter().zip([pts.first(), pts.last()]) {
                if let (Some(o), Some(p)) = (o, p)
                    && !matches!(o, Obj::Tag(_))
                {
                    let mut run = mark(stub(slab, sheet, *p, size, top_at(*o), made, &basis));
                    run.id = circuit_id(out, label.as_deref()).unwrap_or_default();
                    out.runs.push(run);
                }
            }
        }
        match made {
            _ if note.is_some() => out.called_runs += 1,
            Made::Drawn => out.drawn_runs += 1,
            _ => out.inferred_runs += 1,
        }
    };
    let mut home_drawn: BTreeSet<usize> = BTreeSet::new();
    for (li, l) in lines.iter().enumerate() {
        let note = note_of(li);
        let (a, z) = l.ends;
        // A line from a tag (a home run's arrow) to its luminaire is the tag's, not a run.
        if matches!((a, z), (Some(Obj::Tag(_)), _) | (_, Some(Obj::Tag(_)))) {
            continue;
        }
        let both = a.is_some() && z.is_some() && a != z;
        if !both && note.is_none() {
            continue;
        }
        let (Some(first), Some(last)) = (l.pts.first().copied(), l.pts.last().copied()) else { continue };
        let straight = dist(first, last);
        if both && path_len(&l.pts) > 3.0 * straight + 2.0 * reach {
            continue;
        }
        if let Some(f) = a.and_then(feeder_from).or_else(|| z.and_then(feeder_from)) {
            out.findings.push(format!(
                "{sheet}: the line drawn from site gear is its feeder {} ({}->{}): built by the feeder routes from where the site plan draws the gear",
                f.tag, f.from, f.to
            ));
            continue;
        }
        let mut pts: Vec<[f64; 2]> = l.pts.iter().map(|p| to_model(*p)).collect();
        if let (Some(o), Some(p)) = (a, pts.first_mut()) {
            *p = model_end(o, first);
        }
        if let (Some(o), Some(p)) = (z, pts.last_mut()) {
            *p = model_end(o, last);
        }
        let branch = matches!(a, Some(Obj::Light(_))) || matches!(z, Some(Obj::Light(_)));
        if matches!((a, z), (Some(Obj::Light(_)), Some(Obj::Building)) | (Some(Obj::Building), Some(Obj::Light(_))))
            && let Some(Obj::Light(i)) = [a, z].into_iter().flatten().find(|o| matches!(o, Obj::Light(_)))
        {
            home_drawn.insert(i);
        }
        let why = format!("drawn on {placed_by}; {}", r.line_source);
        add_run(&mut out, pts, [a, z], Made::Drawn, note, &why, branch);
    }
    // A circuit's luminaires no line joins: the nearest of its others, straight (inferred).
    for (a, b) in &inferred_links {
        let (Some(la), Some(lb)) = (read.lights.get(*a), read.lights.get(*b)) else { continue };
        let why =
            format!("inferred: {sheet} shows no line between these luminaires of one circuit; trenched straight from the nearest (trade practice)");
        let (pts, ends) = path_and_ends(&[(to_model(la.at), Some(Obj::Light(*a))), (to_model(lb.at), Some(Obj::Light(*b)))]);
        add_run(&mut out, pts, ends, Made::Inferred, None, &why, true);
    }
    // Each circuit's home run: from the circuit's object nearest the building to the building,
    // then under the slab to its panel when the model has it (inferred).
    let mut homes: BTreeMap<String, Vec<(Obj, [f64; 2])>> = BTreeMap::new();
    for (i, c) in light_circuit.iter().enumerate() {
        if let (Some(label), Some(l)) = (c, read.lights.get(i))
            && !home_drawn.contains(&i)
        {
            homes.entry(label.clone()).or_default().push((Obj::Light(i), to_model(l.at)));
        }
    }
    let drawn_home: BTreeSet<String> =
        light_circuit.iter().enumerate().filter(|(i, _)| home_drawn.contains(i)).filter_map(|(_, c)| c.clone()).collect();
    for (qi, found) in &equip_circuits {
        if let Some(Some((c, ..))) = equip_at.get(*qi) {
            homes.entry(found.join(",")).or_default().push((Obj::Equip(*qi), *c));
        }
    }
    for (label, members) in homes.iter().filter(|(k, _)| !drawn_home.contains(*k)).take(MAX_ITEMS) {
        let panel_name = label.split_once('-').map_or(label.as_str(), |(p, _)| p).trim();
        let panel = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(panel_name) && e.level.eq_ignore_ascii_case(slab));
        let pc = panel.map(|p| [(p.min[0] + p.max[0]) / 2.0, (p.min[1] + p.max[1]) / 2.0]);
        let start = members.iter().min_by(|a, b| {
            let d = |p: [f64; 2]| nearest_on(&building, p).map_or(f64::INFINITY, |q| dist(p, q));
            d(a.1).total_cmp(&d(b.1))
        });
        let Some((obj, from)) = start.copied() else { continue };
        let entry = match pc {
            Some(p) => nearest_on(&building, p),
            None => nearest_on(&building, from),
        }
        .unwrap_or(from);
        let size = r.branch_conduit_in;
        let out_bottom = -(r.cover_in + size) / 12.0;
        let under = -super::ugplan::rules().depths.conduit_under_slab_ft;
        let mut pts = vec![from, entry];
        let mut bottoms = vec![out_bottom];
        if let Some(p) = pc {
            pts.push([p[0], entry[1]]);
            pts.push(p);
            bottoms.push(under);
            bottoms.push(under);
            pts.dedup_by(|a, b| dist(*a, *b) < 1e-6);
            bottoms.truncate(pts.len().saturating_sub(1).max(1));
        }
        let why = match panel {
            Some(p) => format!(
                "inferred: home run of {label} to panel {} (its site plan's circuit; routed by trade practice: straight to the nearest wall, under the slab to the panel)",
                p.tag
            ),
            None => {
                out.findings.push(format!(
                    "{sheet}: circuit {label}'s panel {panel_name} is not in the model: its home run ends at the building wall (continue it to the panel)"
                ));
                format!("inferred: home run of {label} to the building wall nearest it; panel {panel_name} is not in the model")
            }
        };
        let mut run = buried(slab, sheet, pts.clone(), size, Made::Inferred, why.clone(), &format!("rule: {}", r.branch_conduit_source));
        if bottoms.len() == run.points.len().saturating_sub(1) {
            run.bottoms_ft = bottoms;
        }
        run.id = circuit_id(&out, Some(label)).unwrap_or_default();
        out.runs.push(run);
        let mut up = stub(slab, sheet, from, size, top_at(obj), Made::Inferred, &why);
        up.id = circuit_id(&out, Some(label)).unwrap_or_default();
        out.runs.push(up);
        if let Some(last) = pts.last() {
            let mut up = stub(slab, sheet, *last, size, r.stub_top_ft, Made::Inferred, &why);
            up.id = circuit_id(&out, Some(label)).unwrap_or_default();
            out.runs.push(up);
        }
        out.inferred_runs += 1;
    }
    // (6) The conduit notes no line carries: a run between what they name (inferred).
    for (n, c) in read.notes.iter().zip(&called) {
        if c.is_some() {
            continue;
        }
        let up = n.callout.text.to_ascii_uppercase();
        let named: Vec<usize> = read
            .equipment
            .iter()
            .enumerate()
            .filter(|(_, q)| has_any(&up, &r.equipment.iter().filter(|k| k.kind == q.kind).flat_map(|k| k.words.clone()).collect::<Vec<_>>()))
            .map(|(i, _)| i)
            .collect();
        let xfmr = read.equipment.iter().position(|q| q.kind == "transformer");
        let target = if n.callout.what == "service_primary" { xfmr.or(named.first().copied()) } else { named.first().copied() };
        let Some(qi) = target else {
            out.findings.push(format!(
                "{sheet}: the note \"{}\" calls conduits but no line or named object on the site plan locates them (left to the underground plan)",
                n.callout.text.chars().take(80).collect::<String>()
            ));
            continue;
        };
        let Some((qc, ..)) = equip_at.get(qi).cloned().flatten() else { continue };
        let bc = if building.len() >= 3 { centre(&bbox_of(&building)) } else { qc };
        // The run's points with what stands at each, in one order (Q6447): its stub-up comes up
        // at the equipment whichever end the equipment is.
        let at_equipment = (qc, Some(Obj::Equip(qi)));
        let path = if n.callout.what == "service_primary" {
            let (dx, dy) = (qc[0] - bc[0], qc[1] - bc[1]);
            let l = dx.hypot(dy).max(1e-9);
            [([qc[0] + dx / l * r.primary_out_ft * upf, qc[1] + dy / l * r.primary_out_ft * upf], None), at_equipment]
        } else {
            [at_equipment, (nearest_on(&building, qc).unwrap_or(bc), None)]
        };
        let (pts, ends) = path_and_ends(&path);
        let why = if n.callout.what == "service_primary" {
            format!("inferred: {}", r.primary_source)
        } else {
            "inferred: the note names it and draws no line: trenched straight to the nearest building wall".to_string()
        };
        add_run(&mut out, pts, ends, Made::Inferred, Some(n), &why, false);
    }
    // A pole's heads: one luminaire each round its top, on its arms, its circuit theirs, each
    // aimed out along its arm (Q6787: a lone head too).
    let arm = r.head_arm_ft.max(0.0) * upf;
    for (ix, k, m, spread, away) in multi {
        let Some(first) = out.tags.get(ix).cloned() else { continue };
        let circuit = first.fields.get(key::CIRCUIT).map(|f| f.value.clone());
        for j in 0..k {
            let a = away + spread * j as f64;
            let aim = a.to_degrees().rem_euclid(360.0);
            if k == 1 {
                if let Some(t) = out.tags.get_mut(ix) {
                    t.set("aim_deg", format!("{aim:.0}"), "rule");
                    t.set("aim", r.aim_source.clone(), "rule");
                }
                continue;
            }
            let p = [m[0] + arm * a.cos(), m[1] + arm * a.sin()];
            let at_ft = [p[0] / upf, p[1] / upf];
            let mut e = first.clone();
            e.id = format!("device:{slab}:{:.1},{:.1}", at_ft[0], at_ft[1]);
            e.at_ft = at_ft;
            e.set("heads", format!("head {} of {k} on its pole ({})", j + 1, r.heads_source), "rule");
            e.set("head_arm", format!("{} ft arm ({})", ft(r.head_arm_ft), r.head_arm_source), "rule");
            e.set("aim_deg", format!("{aim:.0}"), "rule");
            e.set("aim", r.aim_source.clone(), "rule");
            if j == 0 {
                if let Some(t) = out.tags.get_mut(ix) {
                    *t = e;
                }
                continue;
            }
            for one in circuit.iter().flat_map(|c| c.split_whitespace()) {
                *out.circuits.entry(one.to_string()).or_default() += 1;
            }
            out.tags.push(e);
        }
    }
    // How the sheet was laid, on everything it placed: the residual, and where its building
    // outline alone would have put each thing when the site's features laid it (Q6785).
    let note = |m: [f64; 2]| super::sitereg::note(fit, fit.reg.to_sheet(m), upf);
    for t in &mut out.tags {
        let v = note([t.at_ft[0] * upf, t.at_ft[1] * upf]);
        t.set("registration", v, "plan");
    }
    for e in &mut out.equipment {
        let v = note([(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]);
        e.properties.insert("REGISTRATION".into(), v);
    }
    for m in &mut out.moved {
        let v = note([(m.1[0] + m.2[0]) / 2.0, (m.1[1] + m.2[1]) / 2.0]);
        m.3 = format!("{}; registration: {v}", m.3);
    }
    out
}

/// The trench site work's buried runs need, feet by level: one trench for the runs on one path
/// (a note's parallel conduits share it), its stub-ups none.
pub(crate) fn trench_ft(sp: &BuildingSpec) -> BTreeMap<String, (f64, Vec<String>)> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let tol = 2.0 * upf;
    let mut seen: Vec<(&str, &[[f64; 2]])> = Vec::new();
    let mut out: BTreeMap<String, (f64, Vec<String>)> = BTreeMap::new();
    for (i, r) in sp.mep.runs.iter().enumerate().take(20_000) {
        // The civil plan's pipe services have their own trench by their trade (Q6597).
        if !r.source_sheet.starts_with(SOURCE_PREFIX) || r.points.len() < 2 || r.top_ft.is_some() || super::civilsvc::is_service_system(&r.system) {
            continue;
        }
        if seen.iter().any(|(l, p)| *l == r.level.as_str() && same_trench(p, &r.points, tol)) {
            continue;
        }
        seen.push((r.level.as_str(), &r.points));
        let e = out.entry(r.level.clone()).or_default();
        e.0 += path_len(&r.points) / upf;
        if e.1.len() < 200 {
            e.1.push(format!("run:{i}"));
        }
    }
    out
}

/// What a circuit tag's circuit feeds as its panel schedule prints it (`LP-7` → `SITE LIGHTING`)
/// and the schedule's sheet; none when no schedule lists it.
fn circuit_load(sp: &BuildingSpec, label: &str) -> Option<(String, String)> {
    let (panel, rest) = label.split_whitespace().next()?.split_once('-')?;
    let number = rest.split(',').next()?.trim();
    sp.mep
        .panel_schedules
        .iter()
        .filter(|p| p.panel.trim().eq_ignore_ascii_case(panel.trim()))
        .find_map(|p| p.circuits.iter().find(|c| c.number.trim() == number).map(|c| (c.description.trim().to_string(), c.source.clone())))
}

/// A note this step built from (its runs' basis quotes it): the underground plan leaves it.
pub(crate) fn built_callout(sp: &BuildingSpec, c: &Callout) -> bool {
    let head: String = c.text.chars().take(160).collect();
    !head.is_empty() && sp.mep.runs.iter().any(|r| r.source_sheet.starts_with(SOURCE_PREFIX) && r.basis.contains(&head))
}

/// Everything an earlier pass of this step put in the spec taken out (a rerun builds it again).
/// The site gear it moved stays (the gear step places it again). How many went.
pub(crate) fn forget(sp: &mut BuildingSpec) -> usize {
    let before = sp.tags.len() + sp.mep.equipment.len() + sp.concrete.elements.len() + sp.concrete.pads.len() + sp.mep.runs.len();
    let mine: BTreeSet<String> = sp.mep.equipment.iter().filter(|e| e.sources.contains_key(MARK)).map(|e| e.tag.to_ascii_uppercase()).collect();
    sp.tags.retain(|t| !t.fields.contains_key(MARK));
    sp.mep.equipment.retain(|e| !e.sources.contains_key(MARK));
    sp.concrete.elements.retain(|e| !e.id.starts_with(CONCRETE_PREFIX));
    sp.concrete.pads.retain(|p| !mine.contains(&p.equipment.trim().to_ascii_uppercase()));
    sp.mep.runs.retain(|r| !r.source_sheet.starts_with(SOURCE_PREFIX));
    before - (sp.tags.len() + sp.mep.equipment.len() + sp.concrete.elements.len() + sp.concrete.pads.len() + sp.mep.runs.len())
}

/// Whether a panel schedule circuit's load is on the site (its description's words).
pub(crate) fn is_site_load(description: &str) -> bool {
    has_any(&description.to_ascii_uppercase(), &rules().site_load_words)
}

/// A panel schedule circuit whose load is on the site.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SiteLoad {
    pub panel: String,
    pub number: String,
    pub description: String,
    pub source: String,
}

/// The panel schedules' circuits whose load is on the site (their descriptions' words) and that
/// no site work carries (`built`: the circuit tags the site plans built, `LP-7`).
pub(crate) fn site_loads(sp: &BuildingSpec, built: &BTreeSet<String>) -> Vec<SiteLoad> {
    let mut out = Vec::new();
    for ps in sp.mep.panel_schedules.iter().take(2_000) {
        for c in ps.circuits.iter().take(500) {
            if !is_site_load(&c.description) {
                continue;
            }
            let label = format!("{}-{}", ps.panel.trim(), c.number.trim()).to_ascii_uppercase();
            let carried = built.iter().any(|b| {
                let (bp, bc) = b.split_once('-').unwrap_or((b.as_str(), ""));
                bp.eq_ignore_ascii_case(ps.panel.trim()) && bc.split(',').any(|n| n.trim() == c.number.trim())
            });
            if carried || built.contains(&label) {
                continue;
            }
            out.push(SiteLoad { panel: ps.panel.clone(), number: c.number.clone(), description: c.description.clone(), source: c.source.clone() });
        }
    }
    out
}

/// The runs for site loads no site plan draws (Q6348): each out of its panel (on the slab level)
/// under the slab to the slab edge nearest it and on into the earth past it, stubbed up at both
/// ends, proposed (generated; where the load stands is still asked). Its circuit in its runs' ids,
/// so its conductors are pulled and its raceway sized by them. A load whose panel isn't on the
/// slab level in the model gets none (asked only). The runs and a line for each load.
pub(crate) fn proposed_site_loads(sp: &BuildingSpec, slab: &str, loads: &[SiteLoad]) -> (Vec<MepRun>, Vec<String>) {
    let r = rules();
    let ug = super::ugplan::rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut runs = Vec::new();
    let mut lines = Vec::new();
    let Some(b) = super::ugplan::slab_box(sp, slab) else { return (runs, lines) };
    for l in loads.iter().take(MAX_ITEMS) {
        let Some(pn) = sp.mep.equipment.iter().find(|e| e.tag.trim().eq_ignore_ascii_case(l.panel.trim()) && e.level.eq_ignore_ascii_case(slab))
        else {
            continue;
        };
        let pc = [(pn.min[0] + pn.max[0]) / 2.0, (pn.min[1] + pn.max[1]) / 2.0];
        if !pc.iter().all(|v| v.is_finite()) {
            continue;
        }
        let (edge, n) = super::ugplan::nearest_edge(b, pc);
        let out = [edge[0] + n[0] * ug.site.stub_ft.max(1.0) * upf, edge[1] + n[1] * ug.site.stub_ft.max(1.0) * upf];
        let corner = if n[0].abs() > 0.5 { [edge[0], pc[1]] } else { [pc[0], edge[1]] };
        let mut pts = vec![pc, corner, edge, out];
        pts.dedup_by(|a, c| dist(*a, *c) < 1e-6);
        if pts.len() < 2 {
            continue;
        }
        let size = r.branch_conduit_in;
        let label = format!("{}-{}", l.panel.trim(), l.number.trim());
        let why = format!(
            "proposed: panel {} circuit {} ({}) feeds a load on the site that no site plan draws: run underground out of its panel past the slab edge nearest it ({}; {}); where the load stands is asked",
            l.panel.trim(),
            l.number.trim(),
            l.description.trim(),
            r.site_load_source,
            ug.site.source
        );
        let sheet = if l.source.trim().is_empty() { "panel schedule" } else { l.source.trim() };
        let mut run = buried(slab, sheet, pts.clone(), size, Made::Inferred, why.clone(), &format!("rule: {}", r.branch_conduit_source));
        // Under the slab inside the building, at its cover outside it.
        let under = -(ug.depths.conduit_under_slab_ft + size / 12.0);
        let segs = run.points.len().saturating_sub(1);
        run.bottoms_ft = (0..segs).map(|i| if i + 1 == segs { -(r.cover_in + size) / 12.0 } else { under }).collect();
        let mut made = vec![run];
        let mut up = stub(slab, sheet, pc, size, ug.stubup.conduit_top_ft.max(pn.bottom_ft), Made::Inferred, &why);
        up.bottoms_ft = vec![under];
        made.push(up);
        made.push(stub(slab, sheet, out, size, r.stub_top_ft, Made::Inferred, &why));
        for (k, m) in made.iter_mut().enumerate() {
            m.id = super::ugcircuit::run_id(slab, &label, format!("{sheet}.{}.{k}", runs.len()));
        }
        runs.extend(made);
        lines.push(format!(
            "{label} {}: proposed {:.0} ft out of panel {} to the site (locate the load)",
            l.description.trim(),
            path_len(&pts) / upf,
            pn.tag
        ));
    }
    (runs, lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, HAlign, Line, LwPolyline, Space, Text, VAlign};
    use cadaddy_geom::{PolyVertex, Vec2, Vec3};

    fn add(d: &mut Drawing, layer: &str, kind: EntityKind) -> Handle {
        d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind).unwrap_or(Handle(0))
    }
    fn text(d: &mut Drawing, s: &str, x: f64, y: f64, h: f64) {
        let t = Text {
            insert: Vec3::new(x, y, 0.0),
            align_pt: None,
            height: h,
            value: s.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        add(d, "E-TEXT", EntityKind::Text(t));
    }
    fn pline(d: &mut Drawing, layer: &str, pts: &[[f64; 2]], closed: bool) -> Handle {
        let vertices = pts.iter().map(|p| PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
        add(d, layer, EntityKind::LwPolyline(LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false }))
    }
    fn line(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2]) {
        add(d, layer, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
    }
    /// A dashed line from `a` to `b`: dashes `dash` long, `gap` apart.
    fn dashed(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2], dash: f64, gap: f64) {
        let l = dist(a, b);
        let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        let mut s = 0.0;
        while s < l {
            let e = (s + dash).min(l);
            line(d, layer, [a[0] + u[0] * s, a[1] + u[1] * s], [a[0] + u[0] * e, a[1] + u[1] * e]);
            s = e + gap;
        }
    }
    fn square(c: [f64; 2], half: f64) -> Vec<[f64; 2]> {
        vec![[c[0] - half, c[1] - half], [c[0] + half, c[1] - half], [c[0] + half, c[1] + half], [c[0] - half, c[1] + half]]
    }

    #[test]
    fn a_site_plan_is_a_trades_by_its_discipline_or_title() {
        assert!(trade_site_sheet("E", "SITE PLAN"));
        assert!(trade_site_sheet("MEP", "SITE PLAN - MEP"));
        assert!(trade_site_sheet("C", "SITE ELECTRICAL PLAN"));
        assert!(trade_site_sheet("A", "M/E/P SITE PLAN"));
        assert!(!trade_site_sheet("C", "SITE PLAN"));
        assert!(!trade_site_sheet("L", "PLANTING PLAN"));
        assert!(!trade_site_sheet("A", "ARCHITECTURAL SITE PLAN"));
    }

    #[test]
    fn a_site_sheets_trade_content_is_its_tags_and_power_notes() {
        let t = |v: &str| TextItem { value: v.into(), at: Vec2::ZERO, height: 1.0, rotation: 0.0 };
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        assert!(trade_content(&[t("PARKING"), t("SL1")], &types).is_some());
        assert!(trade_content(&[t("LP-3\u{2260}")], &types).is_some_and(|w| w.contains("LP-3")));
        assert!(trade_content(&[t("PROVIDE (2) 4\" CONDUITS TO PAD")], &types).is_some());
        assert!(trade_content(&[t("6\" CURB"), t("ASPHALT PAVING"), t("EX. 8\" WATER")], &types).is_none());
    }

    #[test]
    fn a_pole_height_is_read_from_the_fixture_words() {
        assert_eq!(pole_height_ft("LED AREA LIGHT MOUNTED ON 14' POLE WITH TYPE 3"), Some(14.0));
        assert_eq!(pole_height_ft("AREA LIGHT, 25 FT POLE, BLACK"), Some(25.0));
        assert_eq!(pole_height_ft("SQUARE POLE HEIGHT 30'-0\""), Some(30.0));
        assert_eq!(pole_height_ft("WALL PACK"), None);
        assert_eq!(base_for(12.0), [15.0, 18.0, 48.0, 24.0]);
        assert_eq!(base_for(60.0)[1], 30.0);
    }

    #[test]
    fn circuit_tags_lose_the_home_run_arrow() {
        assert_eq!(circuit_label("SP-5\u{2260}"), Some(("SP-5".into(), "SP".into(), "5".into())));
        assert_eq!(circuit_label("L-1,3"), Some(("L-1,3".into(), "L".into(), "1,3".into())));
        assert!(circuit_label("C-POLE").is_none());
    }

    #[test]
    fn dashes_of_one_line_join_and_a_crossing_line_does_not() {
        let mut d = Drawing::default();
        dashed(&mut d, "E-CIRC", [0.0, 0.0], [100.0, 0.0], 6.0, 3.0);
        // A dashed line crossing it square: its dashes are its own.
        dashed(&mut d, "E-CIRC", [50.0, -40.0], [50.0, -4.0], 6.0, 3.0);
        let mut segs = Vec::new();
        for e in d.model.iter() {
            if let EntityKind::Line(l) = &e.kind {
                segs.push(Seg { a: [l.a.x, l.a.y], b: [l.b.x, l.b.y], layer: 0 });
            }
        }
        let n = net(&segs, 2.0);
        let first = n.comp.first().copied();
        let along = segs.iter().zip(&n.comp).filter(|(s, _)| s.a[1].abs() < 1e-9 && s.b[1].abs() < 1e-9).all(|(_, c)| Some(*c) == first);
        assert!(along, "{:?}", n.comp);
        let across: BTreeSet<usize> = segs.iter().zip(&n.comp).filter(|(s, _)| (s.a[0] - 50.0).abs() < 1e-9).map(|(_, c)| *c).collect();
        assert_eq!(across.len(), 1);
        assert!(!across.contains(&first.unwrap_or(usize::MAX)));
        let members: Vec<usize> = n.comp.iter().enumerate().filter(|(_, c)| Some(**c) == first).map(|(i, _)| i).collect();
        let pts = line_path(&segs, &members, &n.joins);
        let len = path_len(&pts);
        assert!((len - 100.0).abs() < 1e-6, "{len} {pts:?}");

        // A line broken for its label runs on straight across the break; one that turns there
        // is another line.
        let seg = |a: [f64; 2], b: [f64; 2]| Seg { a, b, layer: 0 };
        let broken = [seg([0.0, 0.0], [20.0, 0.0]), seg([35.0, 0.0], [60.0, 0.0]), seg([75.0, 5.5], [95.0, 13.0])];
        let n = net(&broken, 2.0);
        assert_eq!(n.comp.first(), n.comp.get(1), "joined across the label's break");
        assert_ne!(n.comp.get(1), n.comp.get(2), "a turn across a long gap is no run-on");
    }

    /// A trade's site plan at 1" = 20' (drawing units inches): a building outline turned 20
    /// degrees, two pole lights a dashed circuit joins, the circuit's tag by one, a utility pad
    /// transformer with a dashed secondary to the building and a primary its note calls.
    fn site_sheet() -> (Drawing, [f64; 4]) {
        let mut d = Drawing::default();
        let h = 18.0;
        let (c, s) = (20f64.to_radians().cos(), 20f64.to_radians().sin());
        let turn = |p: [f64; 2]| [10_000.0 + c * p[0] - s * p[1], 2_000.0 + s * p[0] + c * p[1]];
        let outline: Vec<[f64; 2]> = [[0.0, 0.0], [960.0, 0.0], [960.0, 600.0], [0.0, 600.0]].iter().map(|p| turn(*p)).collect();
        pline(&mut d, "-BASEC-BUILD", &outline, true);
        // Parking lot linework (a civil layer): long curbs.
        line(&mut d, "-BASEC-CURB", [9_000.0, 3_000.0], [13_000.0, 3_000.0]);
        // Two pole lights north of the building, their dashed circuit, the home run's tag.
        let l1 = [10_200.0, 3_400.0];
        let l2 = [11_100.0, 3_400.0];
        for (p, mark_at) in [(l1, [l1[0] + 40.0, l1[1] - 10.0]), (l2, [l2[0] + 40.0, l2[1] - 10.0])] {
            pline(&mut d, "E-LGHT", &square(p, 25.0), true);
            text(&mut d, "SL1", mark_at[0], mark_at[1], h);
        }
        dashed(&mut d, "E-LGHT-CIRC", [l1[0] + 30.0, l1[1]], [l2[0] - 30.0, l2[1]], 30.0, 15.0);
        text(&mut d, "LP-7\u{2260}", l1[0] - 20.0, l1[1] + 40.0, h);
        // The utility's transformer east of the building, its label beside it.
        let x = [11_400.0, 2_200.0];
        pline(&mut d, "E-POWR", &square(x, 50.0), true);
        text(&mut d, "UTILITY COMPANY PAD", x[0] + 80.0, x[1] + 10.0, h);
        text(&mut d, "MOUNTED TRANSFORMER", x[0] + 80.0, x[1] - 20.0, h);
        // The secondary: dashed from the transformer to the building's east wall.
        let east = turn([960.0, 300.0]);
        dashed(&mut d, "E-CNDT", [x[0] - 50.0, x[1]], east, 30.0, 15.0);
        // The primary: dashed north from the transformer, its note's leader on it.
        dashed(&mut d, "E-CNDT", [x[0], x[1] + 50.0], [x[0], x[1] + 600.0], 30.0, 15.0);
        text(&mut d, "PRIMARY FEEDER. PROVIDE (2)4\" CONDUITS WITH", x[0] + 200.0, x[1] + 300.0, h);
        text(&mut d, "PULL-STRINGS. COORDINATE WITH UTILITY COMPANY.", x[0] + 200.0, x[1] + 270.0, h);
        pline(&mut d, "E-TEXT", &[[x[0] + 195.0, x[1] + 305.0], [x[0] + 5.0, x[1] + 305.0]], false);
        (d, [9_000.0, 1_000.0, 14_000.0, 5_000.0])
    }

    fn spec_with_slab() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        let level: cadaddy_walk3d::Level = serde_json::from_value(
            serde_json::json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "region": [0.0, 0.0, 2_000.0, 1_500.0]}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        sp.levels.push(level);
        // The building's walls: 80 x 50 ft, square to the model.
        sp.shells.insert(
            "Level 1".into(),
            vec![[100.0, 100.0, 1_060.0, 106.0], [100.0, 694.0, 1_060.0, 700.0], [100.0, 100.0, 106.0, 700.0], [1_054.0, 100.0, 1_060.0, 700.0]],
        );
        sp.mep.fixture_schedule.push(cadaddy_walk3d::FixtureType {
            tag: "SL1".into(),
            description: "LED AREA LIGHT MOUNTED ON 12' POLE".into(),
            source: "E-501 LIGHT FIXTURE SCHEDULE".into(),
            ..cadaddy_walk3d::FixtureType::default()
        });
        sp
    }

    #[test]
    fn a_trade_site_plan_is_read_laid_on_the_building_and_built() {
        let (d, area) = site_sheet();
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let read = read("E-001", &d, area, &types, 12.0);
        assert_eq!(read.lights.len(), 2, "{:?}", read.lights);
        assert_eq!(read.tags.len(), 1);
        assert_eq!(read.equipment.len(), 1, "{:?} {:?}", read.equipment, read.unplaced_labels);
        assert!(read.equipment.first().is_some_and(|q| q.kind == "transformer" && q.utility));
        assert_eq!(read.notes.len(), 1, "{:?}", read.notes);
        assert!(read.notes.first().is_some_and(|n| n.callout.count == 2 && n.callout.size_in == Some(4.0)), "{:?}", read.notes);
        assert!(read.outlines.first().is_some_and(|(_, named)| *named));

        let sp = spec_with_slab();
        let fit = register(&read, &sp, "Level 1", true);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        // Turned back 20 degrees, the outline lies on the walls.
        let turned = fit.reg.b.atan2(fit.reg.a).to_degrees();
        assert!((turned + 20.0).abs() < 0.5, "{turned}");
        let corner = fit.to_model([10_000.0, 2_000.0]);
        assert!(dist(corner, [100.0, 100.0]) < 6.0, "{corner:?}");

        let mut seq = Seq::default();
        let built = plan(&sp, &read, &fit, "Level 1", &mut seq);
        // Two luminaires on 12 ft poles on their bases.
        let lights: Vec<&ElementTag> = built.tags.iter().filter(|t| t.fields.get("device_kind").is_some_and(|f| f.value == "luminaire")).collect();
        assert_eq!(lights.len(), 2);
        assert!(lights.iter().all(|t| t.fields.get("circuit").is_some_and(|f| f.value == "LP-7")), "{lights:?}");
        assert!(lights.iter().all(|t| t.fields.get("mount_height_in").is_some_and(|f| f.value == "168")), "{lights:?}");
        assert_eq!(built.equipment.iter().filter(|e| e.kind == "pole").count(), 2);
        assert!(
            built.equipment.iter().filter(|e| e.kind == "pole").all(|e| (e.height_ft - 12.0).abs() < 1e-9 && super::super::utilityxfmr::is_site(e))
        );
        assert_eq!(built.concrete.iter().filter(|c| c.kind == "pole_base").count(), 2);
        // The transformer, where the site plan draws it, on its pad.
        let x = built.equipment.iter().find(|e| e.kind == "transformer");
        assert!(x.is_some_and(|e| e.properties.get("PROVENANCE").is_some_and(|p| p == "drawn")), "{x:?}");
        assert!(built.pads.iter().any(|p| x.is_some_and(|e| e.tag == p.equipment)));
        // The runs: the circuit between the poles (drawn), its home run (inferred), the secondary
        // (drawn) and the primary its note calls: two 4" conduits.
        let ug: Vec<&MepRun> = built.runs.iter().filter(|r| r.points.len() >= 2).collect();
        assert!(ug.iter().all(|r| r.system == super::super::ugplan::E_UG && r.bottoms_ft.iter().all(|b| *b < 0.0)));
        let between = ug.iter().filter(|r| r.made == Made::Drawn && (r.size_in[0] - 1.0).abs() < 1e-9).count();
        assert!(between >= 1, "{ug:?}");
        assert!(ug.iter().any(|r| r.made == Made::Inferred && r.basis.contains("home run of LP-7")), "{ug:?}");
        let primary: Vec<&&MepRun> = ug.iter().filter(|r| (r.size_in[0] - 4.0).abs() < 1e-9).collect();
        assert_eq!(primary.len(), 2, "{ug:?}");
        assert!(primary.iter().all(|r| r.made == Made::Drawn && r.basis.contains("PROVIDE (2)4")), "{primary:?}");
        // The work the note calls, as the underground plan marks it (drawn route, called work).
        assert!(primary.iter().all(|r| r.height_source.starts_with(super::super::ugplan::CALLED_PREFIX)), "{primary:?}");
        assert!(!primary.iter().any(|r| super::super::ugplan::made_here(r)), "the underground step leaves them");
        assert!(built.runs.iter().any(|r| r.top_ft.is_some()), "stub-ups");
        // Everything says where it came from, and forgetting takes it all out again.
        let mut sp2 = sp.clone();
        sp2.tags.extend(built.tags.clone());
        sp2.mep.equipment.extend(built.equipment.clone());
        sp2.concrete.elements.extend(built.concrete.clone());
        sp2.concrete.pads.extend(built.pads.clone());
        sp2.mep.runs.extend(built.runs.clone());
        // One trench for the note's two conduits.
        let conduit_ft: f64 = built.runs.iter().filter(|r| r.top_ft.is_none()).map(|r| path_len(&r.points) / 12.0).sum();
        let primary_ft = primary.first().map_or(0.0, |r| path_len(&r.points) / 12.0);
        let trench: f64 = trench_ft(&sp2).values().map(|(f, _)| *f).sum();
        assert!(primary_ft > 0.0 && (trench - (conduit_ft - primary_ft)).abs() < 0.1, "{trench} {conduit_ft} {primary_ft}");
        // Side by side, 6 in apart centre to centre (4 in conduits, 2 in between).
        let gap_in = match (primary.first(), primary.get(1)) {
            (Some(a), Some(b)) => a.points.first().zip(b.points.first()).map(|(p, q)| dist(*p, *q)),
            _ => None,
        };
        assert!(gap_in.is_some_and(|g| (g - 6.0).abs() < 1e-6), "{gap_in:?}");
        assert!(forget(&mut sp2) > 0);
        assert_eq!(sp2, sp);
    }

    /// A one-page PDF `w` x `h` points around a content stream, with Helvetica as /F1.
    fn pdf_page(content: &str, w: u32, h: u32) -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            pdf.extend(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        pdf
    }

    /// Q6673: a one-building set's site plan, printed (PDF) at 1" = 20': the building, two pole
    /// lights tagged with their type mark (each head drawn its own way, so the import's symbol step
    /// finds no drawing they share), a buried run from the building's east wall to the first pole
    /// and one on from it to the second. Each run's last piece lies inside its pole's symbol
    /// cluster. The import kept that piece in the pole's symbol block, so the run lost its end and
    /// the site step its run (a site plan's run gone, its poles fed by nothing). Read from the
    /// import, the site plan keeps both runs and both poles with their bases.
    #[test]
    fn a_printed_site_plans_runs_and_poles_survive_the_imports_symbol_step() {
        let mut c = String::from("q 0 0 0 RG 0.5 w ");
        let seg = |c: &mut String, a: (i32, i32), b: (i32, i32)| c.push_str(&format!("{} {} m {} {} l S ", a.0, a.1, b.0, b.1));
        // The building: 80 x 50 ft.
        c.push_str("600 600 m 888 600 l 888 780 l 600 780 l h S ");
        // The pole lights' heads: a square, a diamond.
        c.push_str("1196 696 m 1204 696 l 1204 704 l 1196 704 l h S ");
        c.push_str("1500 694 m 1506 700 l 1500 706 l 1494 700 l h S ");
        for (x, y) in [(1206, 704), (1504, 686)] {
            c.push_str(&format!("BT /F1 10 Tf {x} {y} Td (SL1) Tj ET "));
        }
        // The sheet's number, in its title block.
        c.push_str("BT /F1 18 Tf 2450 60 Td (E-101) Tj ET ");
        // The run from the east wall to the first pole, drawn in pieces a point apart (an
        // underground line; touching, the import would join them into one).
        seg(&mut c, (888, 700), (1169, 700));
        seg(&mut c, (1170, 700), (1196, 700));
        // The run on to the second pole: down, across, up.
        seg(&mut c, (1200, 696), (1200, 670));
        seg(&mut c, (1200, 669), (1200, 600));
        seg(&mut c, (1200, 600), (1500, 600));
        seg(&mut c, (1500, 600), (1500, 667));
        seg(&mut c, (1500, 668), (1500, 694));
        c.push('Q');
        let opts = cadaddy_io::pdf_read::PdfOptions { scale: Some(240.0), images: false, ..Default::default() };
        let page = cadaddy_io::pdf_read::read(&pdf_page(&c, 2592, 1728), &opts).unwrap_or_else(|e| panic!("{e}")).drawing;
        let tagged = page
            .model
            .iter()
            .filter(
                |e| matches!(&e.kind, EntityKind::Insert(i) if i.block.starts_with("PDF-SYM-") && i.attribs.iter().any(|a| a.text.value == "SL1")),
            )
            .count();
        assert_eq!(tagged, 2, "both poles are the import's symbols");
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let read = read("E-001", &page, [-1.0e7, -1.0e7, 1.0e7, 1.0e7], &types, 12.0);
        assert_eq!(read.lights.len(), 2, "{:?}", read.lights);
        let sp = spec_with_slab();
        let fit = register(&read, &sp, "Level 1", true);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        assert_eq!(built.poles, 2);
        assert_eq!(built.concrete.iter().filter(|c| c.kind == "pole_base").count(), 2);
        let lens: Vec<f64> = built.runs.iter().filter(|r| r.made == Made::Drawn && r.top_ft.is_none()).map(|r| path_len(&r.points) / 12.0).collect();
        assert_eq!(built.drawn_runs, 2, "{lens:?}");
        // Each whole: the wall to the first pole is 86 ft as printed, the first pole to the second
        // 136 ft.
        let mut lens = lens;
        lens.sort_by(f64::total_cmp);
        assert!(lens.len() == 2 && lens.iter().zip([86.0, 136.0]).all(|(l, want)| (l - want).abs() < 5.0), "{lens:?}");
    }

    #[test]
    fn a_site_plan_whose_building_is_another_size_is_placed_by_its_centre_and_said_so() {
        let (d, area) = site_sheet();
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let read = read("E-001", &d, area, &types, 12.0);
        let mut sp = spec_with_slab();
        sp.shells.insert("Level 1".into(), vec![[100.0, 100.0, 110.0, 106.0], [100.0, 100.0, 106.0, 110.0]]);
        let fit = register(&read, &sp, "Level 1", true);
        assert_eq!(fit.method, "outline centre", "{}", fit.why);
        assert!(fit.why.contains("printed scale"));
    }

    /// A layerless site plan at its printed scale drawing two closed 4-point outlines: the
    /// property line (300 x 200 ft) and the building (100 x 60 ft) inside it. One pole light's
    /// dashed circuit runs to the building's north wall; another's stops at the property line.
    #[test]
    fn line_ends_snap_to_the_outline_the_fit_chose_not_another_with_as_many_corners() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "0", &[[9_000.0, 1_000.0], [12_600.0, 1_000.0], [12_600.0, 3_400.0], [9_000.0, 3_400.0]], true);
        pline(&mut d, "0", &[[10_000.0, 2_000.0], [11_200.0, 2_000.0], [11_200.0, 2_720.0], [10_000.0, 2_720.0]], true);
        let (l1, l2) = ([10_600.0, 3_100.0], [12_200.0, 2_400.0]);
        for p in [l1, l2] {
            pline(&mut d, "0", &square(p, 25.0), true);
            text(&mut d, "SL1", p[0] + 40.0, p[1] + 40.0, h);
        }
        dashed(&mut d, "0", [l1[0], l1[1] - 25.0], [l1[0], 2_720.0], 30.0, 15.0);
        dashed(&mut d, "0", [l2[0] + 25.0, l2[1]], [12_600.0, l2[1]], 30.0, 15.0);
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let read = read("E-001", &d, [8_000.0, 0.0, 14_000.0, 5_000.0], &types, 12.0);
        assert_eq!(read.lights.len(), 2, "{:?}", read.lights);
        assert!(read.outlines.len() >= 2 && read.outlines.iter().all(|(o, named)| o.len() == 4 && !named), "{:?}", read.outlines);
        // The model's building: 100 x 60 ft, square to the model.
        let mut sp = spec_with_slab();
        sp.shells.insert(
            "Level 1".into(),
            vec![[100.0, 100.0, 1_300.0, 106.0], [100.0, 814.0, 1_300.0, 820.0], [100.0, 100.0, 106.0, 820.0], [1_294.0, 100.0, 1_300.0, 820.0]],
        );
        let fit = register(&read, &sp, "Level 1", true);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        let mut seq = Seq::default();
        let built = plan(&sp, &read, &fit, "Level 1", &mut seq);
        let drawn: Vec<&MepRun> = built.runs.iter().filter(|r| r.made == Made::Drawn && r.top_ft.is_none() && r.points.len() >= 2).collect();
        // The run from the first pole ends on the building's north wall (model y 820).
        let wall = [700.0, 820.0];
        let to_wall = drawn.iter().filter(|r| r.points.iter().any(|p| dist(*p, wall) < 12.0)).count();
        assert_eq!(to_wall, 1, "{drawn:?}");
        // The line stopping at the property line enters no building: no run.
        let to_property = drawn.iter().filter(|r| r.points.iter().any(|p| p[0] > 1_300.0 + 12.0 * 20.0)).count();
        assert_eq!(to_property, 0, "{drawn:?}");
    }

    /// Q6446: a paper-size site sheet (no printed scale) drawing one closed line on a layer named
    /// for the building, two pole lights beside it (drawing units: the sheet's own).
    fn paper_site_sheet(outline: &[[f64; 2]], layer: &str) -> (Drawing, [f64; 4]) {
        let mut d = Drawing::default();
        let h = 9.0;
        pline(&mut d, layer, outline, true);
        for p in [[1_400.0, 200.0], [1_400.0, 700.0]] {
            pline(&mut d, "E-LGHT", &square(p, 12.0), true);
            text(&mut d, "SL1", p[0] + 20.0, p[1] - 5.0, h);
        }
        (d, [-200.0, -200.0, 1_800.0, 1_200.0])
    }

    /// The slab level's walls: a 100 x 60 ft rectangle, square to the model.
    fn spec_100_by_60() -> BuildingSpec {
        let mut sp = spec_with_slab();
        sp.shells.insert(
            "Level 1".into(),
            vec![[100.0, 100.0, 1_300.0, 106.0], [100.0, 814.0, 1_300.0, 820.0], [100.0, 100.0, 106.0, 820.0], [1_294.0, 100.0, 1_300.0, 820.0]],
        );
        sp
    }

    /// The L-shaped setback line of [`paper_site_sheet`]: no corner of it is the building's.
    const SETBACK_L: [[f64; 2]; 6] = [[0.0, 0.0], [900.0, 0.0], [900.0, 300.0], [300.0, 300.0], [300.0, 900.0], [0.0, 900.0]];

    #[test]
    fn a_paper_size_outline_off_the_walls_is_not_laid_on_the_building() {
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let sp = spec_100_by_60();
        // The setback: its scale solved to the footprint's size, but none of its corners on the
        // walls. Not laid on the building, and said why.
        let (d, area) = paper_site_sheet(&SETBACK_L, "BUILDING SETBACK");
        let read = read("E-001", &d, area, &types, 12.0);
        assert!(read.outlines.first().is_some_and(|(p, named)| *named && p.len() == 6), "{:?}", read.outlines);
        let fit = register(&read, &sp, "Level 1", false);
        assert!(!fit.fitted(), "{}: {}", fit.method, fit.why);
        assert_eq!(fit.method, "outline centre", "{}", fit.why);
        assert!(fit.why.contains("does not lie on Level 1's walls") && fit.why.contains("0% of its corners"), "{}", fit.why);
        assert_eq!(fit.reg.method, "outline centre");
        assert!(fit.reg.residual.is_some_and(|r| r > 3.0 * 12.0), "{:?}", fit.reg.residual);
        // The building drawn at half size on the same paper: its corners on the walls, laid on it.
        let (d, area) = paper_site_sheet(&[[0.0, 0.0], [600.0, 0.0], [600.0, 360.0], [0.0, 360.0]], "A-BLDG");
        let drawn = super::read("E-001", &d, area, &types, 12.0);
        let fit = register(&drawn, &sp, "Level 1", false);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        assert!((fit.reg.a.hypot(fit.reg.b) - 2.0).abs() < 1e-6, "{:?}", fit.reg);
        assert!(fit.reg.residual.is_some_and(|r| r <= 3.0 * 12.0), "{:?}", fit.reg.residual);
        let corner = fit.to_model([0.0, 0.0]);
        assert!(dist(corner, [100.0, 100.0]) < 1e-6, "{corner:?}");
    }

    #[test]
    fn the_job_says_a_paper_size_site_plan_off_the_walls_is_not_laid_on_the_building() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = paper_site_sheet(&SETBACK_L, "BUILDING SETBACK");
        let sp = spec_100_by_60();
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter() {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(sp.to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        // No printed scale for the sheet: a paper-size sheet.
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        let mut result = serde_json::json!({});
        site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
        let said = job.findings.iter().find(|f| f.description.contains("not laid on the building by its outline"));
        assert!(said.is_some_and(|f| f.why.contains("E-001") && f.why.contains("does not lie on")), "{:#?} {:#}", job.findings, result["site_work"]);
    }

    /// Q6443: a trade's site plan still at paper size (drawing units sheet inches), printed at
    /// 1" = 30': the building outline (80 x 50 ft), a pad-mount transformer's 8 ft pad by its
    /// label, a pole light's 2 ft head by its type mark, and a second type mark by a 24 ft planter
    /// with no head drawn. `note`: the sheet prints its scale; `named`: the outline's layer names
    /// the building.
    fn paper_site_sheet_at_30(note: bool, named: bool) -> (Drawing, [f64; 4]) {
        let mut d = Drawing::default();
        let h = 0.1;
        let ft = 1.0 / 30.0;
        let o = [10.0, 5.0];
        let outline = [[o[0], o[1]], [o[0] + 80.0 * ft, o[1]], [o[0] + 80.0 * ft, o[1] + 50.0 * ft], [o[0], o[1] + 50.0 * ft]];
        pline(&mut d, if named { "-BASEC-BUILD" } else { "-BASEC-HATCH" }, &outline, true);
        let x = [14.0, 4.0];
        pline(&mut d, "E-POWR", &square(x, 4.0 * ft), true);
        text(&mut d, "PAD MOUNTED TRANSFORMER", x[0] + 4.0 * ft + 0.1, x[1] - 0.03, h);
        let l1 = [16.0, 8.0];
        pline(&mut d, "E-LGHT", &square(l1, 1.0 * ft), true);
        text(&mut d, "SL1", l1[0] + 0.1, l1[1] - 0.03, h);
        let planter = [16.5, 5.5];
        pline(&mut d, "L-PLNT", &square(planter, 12.0 * ft), true);
        text(&mut d, "SL1", planter[0] + 12.0 * ft + 0.1, planter[1] - 0.03, h);
        if note {
            text(&mut d, "SCALE: 1\" = 30'-0\"", 9.0, 3.2, h);
        }
        (d, [8.0, 3.0, 18.0, 10.0])
    }

    fn paper_size() -> super::super::guided::SheetScale {
        super::super::guided::SheetScale {
            sheet: "E-001".into(),
            kind: "plan".into(),
            scale: 1.0,
            source: "none".into(),
            plan_scale: None,
            paper: Some([36.0, 24.0]),
        }
    }

    #[test]
    fn a_paper_size_site_sheet_measures_its_limits_in_its_own_feet() {
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let sp = spec_with_slab();
        let (d, area) = paper_site_sheet_at_30(true, true);
        // The model's feet on the sheet's inches: no pad is ever big enough, and the planter is
        // taken for a luminaire head (the fault).
        let model = read("E-001", &d, area, &types, 12.0);
        assert!(model.equipment.is_empty(), "{:?}", model.equipment);
        assert_eq!(model.unplaced_labels.len(), 1, "{:?}", model.unplaced_labels);
        assert!(model.lights.iter().all(|l| l.symbol.is_some()), "{:?}", model.lights);
        // The sheet's own feet: its scale note.
        let paper = paper_size();
        let (sheet, fit) = read_laid("E-001", &d, area, &types, &sp, "Level 1", Some(&paper), &[]);
        assert!((sheet.upf - 1.0 / 30.0).abs() < 1e-9, "{} {}", sheet.upf, sheet.feet);
        assert!(sheet.feet.contains("scale note") && !sheet.feet.contains("verify"), "{}", sheet.feet);
        assert_eq!(sheet.equipment.len(), 1, "{:?} {:?}", sheet.equipment, sheet.unplaced_labels);
        assert!(sheet.equipment.first().is_some_and(|q| q.kind == "transformer"), "{:?}", sheet.equipment);
        assert!(sheet.unplaced_labels.is_empty(), "{:?}", sheet.unplaced_labels);
        // The planter is no luminaire head, and a mark with no symbol by it is no luminaire
        // (Q6710: no pole where no symbol is drawn).
        assert_eq!(sheet.lights.len(), 1, "{:?}", sheet.lights);
        assert!(sheet.lights.iter().all(|l| l.symbol.is_some()), "the planter is no luminaire head: {:?}", sheet.lights);
        assert_eq!(sheet.unmarked, 1);
        // Laid on the building at its size, and the transformer's pad 8 ft on the model.
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        let pad = sheet.equipment.first().map_or(0.0, |q| (q.bbox[2] - q.bbox[0]) * fit.reg.scale() / 12.0);
        assert!((pad - 8.0).abs() < 0.1, "{pad}");
        let mut seq = Seq::default();
        let built = plan(&sp, &sheet, &fit, "Level 1", &mut seq);
        assert!(built.equipment.iter().any(|e| e.kind == "transformer"), "{:?}", built.equipment);
    }

    #[test]
    fn a_paper_size_site_sheet_with_no_scale_note_is_measured_by_its_laid_outline() {
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let sp = spec_with_slab();
        let paper = paper_size();
        let (d, area) = paper_site_sheet_at_30(false, true);
        let (sheet, fit) = read_laid("E-001", &d, area, &types, &sp, "Level 1", Some(&paper), &[]);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        assert!((sheet.upf - 1.0 / 30.0).abs() < 1e-3, "{} {}", sheet.upf, sheet.feet);
        assert!(sheet.feet.contains("building outline"), "{}", sheet.feet);
        assert_eq!(sheet.equipment.len(), 1, "{:?} {:?}", sheet.equipment, sheet.unplaced_labels);
        assert_eq!(sheet.lights.iter().filter(|l| l.symbol.is_some()).count(), 1, "{:?}", sheet.lights);
        // Nothing to measure it by: the model's feet, and said so.
        let (d, area) = paper_site_sheet_at_30(false, false);
        let (sheet, fit) = read_laid("E-001", &d, area, &types, &sp, "Level 1", Some(&paper), &[]);
        assert!(!fit.fitted(), "{}", fit.why);
        assert!((sheet.upf - 12.0).abs() < 1e-9 && sheet.feet.contains("verify"), "{} {}", sheet.upf, sheet.feet);
        // A scale note alone never says a sheet of unknown import is at paper size.
        let (d, area) = paper_site_sheet_at_30(true, false);
        let (sheet, _) = read_laid("E-001", &d, area, &types, &sp, "Level 1", None, &[]);
        assert!((sheet.upf - 12.0).abs() < 1e-9 && sheet.feet.contains("not known"), "{} {}", sheet.upf, sheet.feet);
    }

    #[test]
    fn a_site_sheet_at_its_printed_scale_keeps_the_models_feet() {
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let sp = spec_with_slab();
        let (d, area) = site_sheet();
        let real = super::super::guided::SheetScale { scale: 240.0, source: "scale note 1\" = 20'-0\"".into(), ..paper_size() };
        let (sheet, fit) = read_laid("E-001", &d, area, &types, &sp, "Level 1", Some(&real), &[]);
        assert!((sheet.upf - 12.0).abs() < 1e-9 && sheet.feet.contains("printed scale"), "{}", sheet.feet);
        assert_eq!(fit.method, "building outline", "{}", fit.why);
        assert_eq!((sheet.lights.len(), sheet.equipment.len()), (2, 1), "{:?} {:?}", sheet.lights, sheet.equipment);
        // A drawing file is drawn full size whatever its plot scale (here none read: 1x).
        let drawing = super::super::guided::SheetScale {
            scale: 1.0,
            source: format!("{}, drawn full size: no plot scale read", cadaddy_mepfix::printset::DRAWING_SHEET_SOURCE),
            ..paper_size()
        };
        let mut noted = d.clone();
        text(&mut noted, "SCALE: 1\" = 20'-0\"", 9_100.0, 1_100.0, 18.0);
        let (sheet, _) = read_laid("E-001", &noted, area, &types, &sp, "Level 1", Some(&drawing), &[]);
        assert!((sheet.upf - 12.0).abs() < 1e-9 && sheet.feet.contains("full size"), "{}", sheet.feet);
        assert_eq!((sheet.lights.len(), sheet.equipment.len()), (2, 1), "{:?} {:?}", sheet.lights, sheet.equipment);
        // Unknown to the import (a checkpoint's), the laid outline gives the same feet.
        let (sheet, _) = read_laid("E-001", &d, area, &types, &sp, "Level 1", None, &[]);
        assert!((sheet.upf - 12.0).abs() < 0.2 && sheet.feet.contains("building outline"), "{} {}", sheet.upf, sheet.feet);
        assert_eq!((sheet.lights.len(), sheet.equipment.len()), (2, 1), "{:?} {:?}", sheet.lights, sheet.equipment);
    }

    #[test]
    fn the_job_reads_a_paper_size_site_plan_in_its_own_feet() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = paper_site_sheet_at_30(true, true);
        let sp = spec_with_slab();
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter() {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(sp.to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        job.sheet_scales = vec![paper_size()];
        let mut result = serde_json::json!({});
        site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
        let w = &result["site_work"];
        assert_eq!(w["equipment"], serde_json::json!(1), "{w:#}");
        // The pole light its head is drawn for; the mark by the planter is none (Q6710).
        assert_eq!(w["luminaires"], serde_json::json!(1), "{w:#}");
        assert!(w["sheets"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str().is_some_and(|t| t.contains("scale note")))), "{w:#}");
    }

    #[test]
    fn the_job_builds_the_trade_site_plan_and_skips_the_civil_one() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = site_sheet();
        // A civil site plan beside it: curbs, paving and a water line, no trade content.
        let mut civil = Drawing::default();
        line(&mut civil, "C-CURB", [20_000.0, 2_000.0], [24_000.0, 2_000.0]);
        text(&mut civil, "ASPHALT PAVING", 21_000.0, 2_500.0, 18.0);
        text(&mut civil, "EX. 8\" WATER", 22_000.0, 3_000.0, 18.0);
        let mut sp = spec_with_slab();
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "LP".into(),
            source: "E-601".into(),
            circuits: vec![
                cadaddy_walk3d::PanelCircuit {
                    number: "7".into(),
                    description: "SITE LIGHTING".into(),
                    source: "E-601".into(),
                    ..Default::default()
                },
                cadaddy_walk3d::PanelCircuit {
                    number: "9".into(),
                    description: "MONUMENT SIGN".into(),
                    source: "E-601".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter().chain(civil.model.iter()) {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(sp.to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let region = |number: &str, discipline: &str, rect: [f64; 4], why: &str| SheetRegion {
            number: number.into(),
            level: SITE_LEVEL.into(),
            discipline: discipline.into(),
            kind: "plan".into(),
            rect,
            area: Some(rect),
            title_block: None,
            not_built: why.into(),
            levels: Vec::new(),
            view: None,
        };
        // As a checkpoint made before site work marks them: the electrical site plan still
        // `site/civil`, its discipline making it a trade's.
        job.sheet_regions =
            vec![region("E-001", "E", area, "site/civil"), region("C-101", "C", [19_000.0, 1_000.0, 25_000.0, 5_000.0], "site/civil")];
        let mut counts = Vec::new();
        for _ in 0..2 {
            let mut result = serde_json::json!({});
            site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
            let w = &result["site_work"];
            assert_eq!(w["luminaires"], serde_json::json!(2), "{w:#}");
            assert_eq!(w["poles"], serde_json::json!(2), "{w:#}");
            assert_eq!(w["equipment"], serde_json::json!(1), "{w:#}");
            assert_eq!(w["circuits"]["LP-7"], serde_json::json!(2), "{w:#}");
            // The sign the schedule names has no place on any site plan: asked about.
            assert!(
                w["site_loads_asked"].as_array().is_some_and(|a| a.len() == 1 && a.iter().any(|x| x.as_str().is_some_and(|t| t.contains("LP-9")))),
                "{w:#}"
            );
            let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
            let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
            let marked = d.model.iter().filter(|e| cadaddy_doc::props::read(&e.common.xdata).get(MARK).is_some()).count();
            counts.push((
                sp.tags.iter().filter(|t| t.fields.contains_key(MARK)).count(),
                sp.mep.equipment.iter().filter(|e| e.sources.contains_key(MARK)).count(),
                sp.concrete.elements.iter().filter(|e| e.id.starts_with(CONCRETE_PREFIX)).count(),
                sp.mep.runs.iter().filter(|r| r.source_sheet.starts_with(SOURCE_PREFIX)).count(),
                sp.rfis.len(),
                marked,
            ));
            assert!(marked > 0, "the built site work is marked");
            // The civil sheet stays out.
            assert_eq!(job.sheet_regions.get(1).map(|r| r.not_built.as_str()), Some("site/civil"));
            assert_eq!(job.sheet_regions.first().map(|r| r.not_built.as_str()), Some(SITE_WORK));
        }
        // A rerun builds the same again, never twice.
        assert_eq!(counts.first(), counts.get(1), "{counts:?}");
        // No review item of its own: the breakers' check asks about the sign's row.
        assert!(counts.first().is_some_and(|c| c.0 == 2 && c.1 == 3 && c.2 == 2 && c.3 > 4 && c.4 == 0), "{counts:?}");
    }

    /// Q6348: a site circuit's buried runs carry it: its conductors pulled by its breaker, load and
    /// buried length, its PVC sized by their fill (the specification's minimum, else NEC 352.20),
    /// not one size for every run; a site load the schedule names that no site plan draws is
    /// built proposed out of its panel to the site (and still asked where it stands).
    #[test]
    fn buried_site_circuits_pull_their_conductors_and_an_undrawn_site_load_is_proposed() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = site_sheet();
        let mut sp = spec_with_slab();
        let row = |n: &str, brk: &str, va: f64, what: &str| cadaddy_walk3d::PanelCircuit {
            number: n.into(),
            breaker: brk.into(),
            poles: 1,
            load_va: Some(va),
            description: what.into(),
            source: "E-601".into(),
            ..Default::default()
        };
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "LP".into(),
            source: "E-601".into(),
            header: [("volts/phase".to_string(), "208Y/120V 3PH 4W".to_string())].into_iter().collect(),
            circuits: vec![row("7", "20/1", 300.0, "SITE LIGHTING"), row("11", "20/1", 600.0, "GATE OPERATOR")],
            ..Default::default()
        });
        // The panel, inside the building's east wall.
        sp.mep.equipment.push(MepEquipment {
            tag: "LP".into(),
            kind: "panelboard".into(),
            level: "Level 1".into(),
            min: [1_030.0, 380.0],
            max: [1_050.0, 386.0],
            bottom_ft: 3.0,
            height_ft: 3.5,
            ..MepEquipment::default()
        });
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter() {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(sp.to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        for pass in 0..2 {
            let mut result = serde_json::json!({});
            site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
            let w = &result["site_work"];
            let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
            let of = |label: &str| -> Vec<&MepRun> {
                let id = super::super::ugcircuit::tag_id("Level 1", label);
                sp.mep.runs.iter().filter(|r| r.id.split('#').next() == Some(id.as_str())).collect()
            };
            // The pole lights' circuit: its links, home run and stub-ups carry it, sized by its
            // conductors (3 #12 fill 1/2" PVC), not the one rule size.
            let lights = of("LP-7");
            assert!(lights.len() >= 4, "pass {pass}: {:#?}", sp.mep.runs.iter().map(|r| (&r.id, &r.source_sheet)).collect::<Vec<_>>());
            assert!(lights.iter().all(|r| r.size_in[0] == 0.5 && r.size_source.starts_with("fill: 2#12 + 1#12G")), "{lights:#?}");
            let tag = sp.tags.iter().find(|t| t.id == super::super::ugcircuit::tag_id("Level 1", "LP-7")).expect("the circuit's tag");
            assert_eq!(tag.fields.get("conductors").map(|f| f.value.as_str()), Some("2#12 + 1#12G"), "{tag:?}");
            assert_eq!(tag.fields.get("load").map(|f| f.value.as_str()), Some("SITE LIGHTING"));
            // The gate operator no site plan draws: out of its panel to the site, proposed.
            let gate = of("LP-11");
            assert_eq!(gate.len(), 3, "a run and two stub-ups: {gate:#?}");
            assert!(gate.iter().all(|r| r.source_sheet.starts_with(SOURCE_PREFIX) && r.made == Made::Inferred), "{gate:#?}");
            assert!(gate.iter().any(|r| r.points.len() >= 2 && r.points.first() == Some(&[1_040.0, 383.0])), "{gate:#?}");
            assert!(
                w["site_loads_proposed"]
                    .as_array()
                    .is_some_and(|a| a.len() == 1 && a.iter().any(|x| x.as_str().is_some_and(|t| t.contains("LP-11")))),
                "{w:#}"
            );
            assert!(w["site_loads_asked"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str().is_some_and(|t| t.contains("LP-11")))), "{w:#}");
            // One tag per buried circuit, on every rerun.
            assert_eq!(sp.tags.iter().filter(|t| super::super::ugcircuit::is_buried(&t.id)).count(), 2, "pass {pass}");
            // The atoms pull the circuit's conductors in its buried PVC.
            let mut d = Drawing::default();
            let _ = super::super::mepatoms::build::build(&mut d, &sp);
            let atoms: Vec<cadaddy_doc::props::Props> = d.model.iter().map(|e| cadaddy_doc::props::read(&e.common.xdata)).collect();
            let kind =
                |p: &cadaddy_doc::props::Props| p.get(super::super::mepatoms::ATOM_KEY).map(cadaddy_doc::props::Prop::text).unwrap_or_default();
            let on = |p: &cadaddy_doc::props::Props, c: &str| p.get("circuit").map(cadaddy_doc::props::Prop::text).as_deref() == Some(c);
            assert!(atoms.iter().any(|p| kind(p) == "wire" && on(p, "LP-7")), "wires of LP-7");
            assert!(atoms.iter().any(|p| kind(p) == "wire" && on(p, "LP-11")), "wires of LP-11");
        }
    }

    /// Q6439: the site step builds its own luminaires only. A building's device corrected on the
    /// model just before it (moved to its reflected ceiling plan spot, raised, a keynote's
    /// property: the RCP, ceiling and keynote steps) stays as corrected, on every rerun.
    #[test]
    fn the_site_step_keeps_the_building_devices_corrected_before_it() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = site_sheet();
        let mut sp = spec_with_slab();
        let symbol = {
            let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
            for e in site.model.iter() {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            // A downlight on the building's electrical plan, inside its walls.
            pline(d, "E-LGHT", &square([500.0, 400.0], 6.0), true)
        };
        let mut t = ElementTag {
            id: "device:Level 1:41.7,33.3".into(),
            kind: "device".into(),
            level: "Level 1".into(),
            at_ft: [500.0 / 12.0, 400.0 / 12.0],
            ..Default::default()
        };
        t.set("symbol", symbol.hex(), "plan");
        t.set("type", "A", "plan");
        t.set("device_kind", "luminaire", "schedule");
        t.set("mount", "ceiling", "plan");
        sp.tags.push(t);
        s.doc_mut().unwrap_or_else(|e| panic!("{e}")).building_spec = Some(sp.to_json()).into();
        super::super::propfill::rebuild_devices(&mut s, "test").unwrap_or_else(|e| panic!("{e}"));
        let devices = |s: &crate::Session| -> Vec<(cadaddy_doc::Handle, bool)> {
            let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
            d.model
                .iter()
                .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device"))
                .map(|e| (e.handle, cadaddy_doc::props::read(&e.common.xdata).get(MARK).is_some()))
                .collect()
        };
        let built = devices(&s);
        assert_eq!(built.len(), 1, "{built:?}");
        let Some(&(light, _)) = built.first() else { panic!("no device built") };
        // Corrected on the model only: 2 ft over to where the RCP dimensions it, a keynote's word.
        let snapshot = {
            let d = s.doc_mut().unwrap_or_else(|e| panic!("{e}"));
            d.modify_entity(light, |e| {
                e.kind.transform(&cadaddy_geom::Mat3::translate(Vec2::new(24.0, 0.0)));
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                store.set("keynote", cadaddy_doc::props::Prop::new("CEILING-MOUNTED JUNCTION BOX", cadaddy_doc::props::Source::computed()));
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            })
            .unwrap_or_else(|e| panic!("{e}"));
            d.model.get(light).map(|e| format!("{:?} {:?}", e.kind, e.common.xdata))
        };
        assert!(snapshot.is_some());
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        for pass in 0..2 {
            let mut result = serde_json::json!({});
            site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(result["site_work"]["luminaires"], serde_json::json!(2), "{:#}", result["site_work"]);
            let now = devices(&s);
            // The two pole lights built, once; the corrected downlight the same element as before.
            assert_eq!(now.iter().filter(|(_, site)| *site).count(), 2, "pass {pass}: {now:?}");
            assert_eq!(now.iter().filter(|(_, site)| !*site).map(|(h, _)| *h).collect::<Vec<_>>(), vec![light], "pass {pass}: {now:?}");
            let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(d.model.get(light).map(|e| format!("{:?} {:?}", e.kind, e.common.xdata)), snapshot, "pass {pass}: the correction kept");
        }
    }

    /// A site plan tagging its pole lights by their circuit only (no type mark), a monument sign
    /// its label names, a box in grade its mark names; a transformer label a note runs on from.
    #[test]
    fn symbols_tagged_by_their_circuit_are_what_the_circuit_feeds() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        for (x, c) in [(10_200.0, "SP-5"), (10_700.0, "SP-5"), (11_200.0, "SP-9")] {
            pline(&mut d, "E-SITE", &square([x, 3_400.0], 25.0), true);
            text(&mut d, c, x + 35.0, 3_390.0, h);
        }
        pline(&mut d, "E-SITE", &square([11_600.0, 3_000.0], 40.0), true);
        text(&mut d, "MONUMENT", 11_660.0, 3_010.0, h);
        text(&mut d, "SIGN", 11_660.0, 2_980.0, h);
        // The sign's circuit printed by it: the sign's, no device of its own.
        text(&mut d, "SP-11", 11_520.0, 3_060.0, h);
        // Another of its circuits tagged at a symbol of its own further off: still the sign's.
        pline(&mut d, "E-SITE", &square([11_600.0, 3_250.0], 12.0), true);
        text(&mut d, "SP-13", 11_640.0, 3_245.0, h);
        pline(&mut d, "E-SITE", &square([10_500.0, 3_200.0], 12.0), true);
        text(&mut d, "PB", 10_520.0, 3_195.0, h);
        pline(&mut d, "E-POWR", &square([11_400.0, 2_200.0], 50.0), true);
        text(&mut d, "UTILITY CO. PAD MOUNTED", 11_480.0, 2_210.0, h);
        text(&mut d, "TRANSFORMER.", 11_480.0, 2_180.0, h);
        text(&mut d, "COORDINATE WITH UTILITY", 11_480.0, 2_150.0, h);
        text(&mut d, "FOR ALL REQUIREMENTS.", 11_480.0, 2_120.0, h);
        // A note calling the primary's conduits with no line drawn for them.
        text(&mut d, "PRIMARY FEEDER. PROVIDE (2) 3\" CONDUITS", 12_600.0, 4_600.0, h);
        text(&mut d, "FROM THE UTILITY COMPANY.", 12_600.0, 4_570.0, h);
        let read = read("E-001", &d, [9_000.0, 1_000.0, 14_000.0, 5_000.0], &BTreeSet::new(), 12.0);
        assert_eq!(read.lights.iter().filter(|l| l.circuit.is_some()).count(), 4, "{:?}", read.lights);
        assert!(read.equipment.iter().any(|q| q.kind == "sign" && q.circuits == ["SP-11"]), "{:?}", read.equipment);
        let kinds: Vec<&str> = read.equipment.iter().map(|q| q.kind.as_str()).collect();
        assert!(kinds.contains(&"sign") && kinds.contains(&"pull_box") && kinds.contains(&"transformer"), "{kinds:?} {:?}", read.unplaced_labels);

        let mut sp = spec_with_slab();
        let circuit =
            |n: &str, d: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: d.into(), source: "E-601".into(), ..Default::default() };
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "SP".into(),
            circuits: vec![circuit("5", "SITE LIGHTING"), circuit("9", "EV CHARGER"), circuit("11", "MONUMENT SIGN"), circuit("13", "MONUMENT SIGN")],
            ..Default::default()
        });
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let signs: Vec<&MepEquipment> = built.equipment.iter().filter(|e| e.kind == "sign").collect();
        assert_eq!(signs.len(), 1, "{signs:?}");
        assert!(signs.iter().all(|e| e.properties.get("CIRCUIT").is_some_and(|c| c == "SP-11, SP-13")), "{signs:?}");
        // SP-5's two symbols: the schedule's one pole type on poles, on their circuit.
        let lights: Vec<&ElementTag> = built.tags.iter().filter(|t| t.fields.get("device_kind").is_some_and(|f| f.value == "luminaire")).collect();
        assert_eq!(lights.len(), 2, "{lights:?}");
        assert!(
            lights
                .iter()
                .all(|t| t.fields.get("type").is_some_and(|f| f.value == "SL1") && t.fields.get("circuit").is_some_and(|f| f.value == "SP-5"))
        );
        assert!(lights.iter().all(|t| t.fields.get("type_basis").is_some_and(|f| f.value.starts_with("derived"))));
        assert_eq!(built.equipment.iter().filter(|e| e.kind == "pole").count(), 2);
        // SP-9 feeds a charger: equipment, not a light; the sign takes the sign's circuit.
        assert!(
            built.equipment.iter().any(|e| e.kind == "ev_charger" && e.properties.get("CIRCUIT").is_some_and(|c| c == "SP-9")),
            "{:?}",
            built.equipment
        );
        assert!(
            built.equipment.iter().any(|e| e.kind == "sign" && e.properties.get("CIRCUIT").is_some_and(|c| c == "SP-11, SP-13")),
            "{:?}",
            built.equipment
        );
        assert!(built.equipment.iter().any(|e| e.kind == "pull_box" && e.bottom_ft < 0.0));
        assert!(built.equipment.iter().any(|e| e.kind == "transformer"));
        // The note no line carries: its two 3" conduits from the transformer away from the
        // building, inferred, the work it calls.
        let primary: Vec<&MepRun> = built.runs.iter().filter(|r| r.points.len() >= 2 && (r.size_in[0] - 3.0).abs() < 1e-9).collect();
        assert_eq!(primary.len(), 2, "{:?}", built.runs);
        assert!(primary.iter().all(|r| r.made == Made::Inferred && r.height_source.starts_with(super::super::ugplan::CALLED_PREFIX)), "{primary:?}");
        // Each circuit's home run, inferred; none of the three asked about.
        for c in ["SP-5", "SP-9", "SP-11,SP-13"] {
            assert!(built.runs.iter().any(|r| r.made == Made::Inferred && r.basis.contains(&format!("home run of {c}"))), "{c}: {:?}", built.runs);
        }
        let carried: BTreeSet<String> = built.circuits.keys().cloned().collect();
        assert!(site_loads(&sp, &carried).is_empty(), "{carried:?}");
    }

    /// Q6321: the site equipment a site plan's circuit tags feed (a monument sign on two circuits,
    /// an EV charger on one) carries them on its element once built: a find by each circuit and the
    /// equipment schedule see it, its panel and feed beside, cited to the plan.
    #[test]
    fn built_site_equipment_carries_its_circuits_on_its_element() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        pline(&mut d, "E-SITE", &square([11_200.0, 3_400.0], 25.0), true);
        text(&mut d, "SP-9", 11_235.0, 3_390.0, h);
        pline(&mut d, "E-SITE", &square([11_600.0, 3_000.0], 40.0), true);
        text(&mut d, "MONUMENT", 11_660.0, 3_010.0, h);
        text(&mut d, "SIGN", 11_660.0, 2_980.0, h);
        text(&mut d, "SP-11", 11_520.0, 3_060.0, h);
        pline(&mut d, "E-SITE", &square([11_600.0, 3_250.0], 12.0), true);
        text(&mut d, "SP-13", 11_640.0, 3_245.0, h);
        let mut sp = spec_with_slab();
        let circuit =
            |n: &str, d: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: d.into(), source: "E-601".into(), ..Default::default() };
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "SP".into(),
            source: "E-601".into(),
            circuits: vec![circuit("9", "EV CHARGER"), circuit("11", "MONUMENT SIGN"), circuit("13", "MONUMENT SIGN")],
            ..Default::default()
        });
        let mut s = crate::Session::new();
        if let Ok(doc) = s.doc_mut() {
            for e in d.model.iter() {
                let _ = doc.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            doc.building_spec = Some(sp.to_json()).into();
        }
        let area = [9_000.0, 1_000.0, 14_000.0, 5_000.0];
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        }];
        let mut result = serde_json::json!({});
        site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
        s.execute("bim.props.fill", &serde_json::json!({})).unwrap_or_else(|e| panic!("{e}"));
        let tags_on = |s: &mut crate::Session, c: &str| -> Vec<String> {
            let found =
                s.execute("bim.props.find", &serde_json::json!({"kind": "equipment", "where": {"circuit": c}})).unwrap_or_else(|e| panic!("{e}"));
            let hs: Vec<String> = found["handles"].as_array().into_iter().flatten().filter_map(|h| h.as_str().map(str::to_string)).collect();
            let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
            hs.iter()
                .filter_map(|h| Handle::parse_hex(h))
                .filter_map(|h| d.model.get(h))
                .filter_map(|e| super::super::bimlook::made_tag(e, "tag").map(str::to_string))
                .collect()
        };
        for c in ["SP-11", "SP-13"] {
            let on = tags_on(&mut s, c);
            assert!(on.len() == 1 && on.iter().all(|t| t.starts_with("SITE-SIGN-")), "{c}: {on:?} {:#}", result["site_work"]);
        }
        let on = tags_on(&mut s, "SP-9");
        assert!(on.len() == 1 && on.iter().all(|t| t.starts_with("SITE-EV-CHARGER-")), "SP-9: {on:?}");
        let sched = s.execute("bim.schedule", &serde_json::json!({"kind": "equipment"})).unwrap_or_else(|e| panic!("{e}"));
        let sign = sched["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["tag"].as_str().is_some_and(|t| t.starts_with("SITE-SIGN-")))
            .cloned()
            .unwrap_or_else(|| panic!("{sched:#}"));
        assert_eq!(sign["circuit"], serde_json::json!("SP-11,13"), "{sign:#}");
        assert_eq!(sign["fed_from"], serde_json::json!("panel SP, circuit SP-11,13"), "{sign:#}");
        // Cited to the plan's tags, not made up.
        let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
        let el = d
            .model
            .iter()
            .find(|e| super::super::bimlook::made_tag(e, "tag").is_some_and(|t| t.starts_with("SITE-SIGN-")))
            .unwrap_or_else(|| panic!("no sign built"));
        let ps = cadaddy_doc::props::read(&el.common.xdata);
        let c = ps.get("circuit").unwrap_or_else(|| panic!("no circuit"));
        assert_eq!(c.source.kind, cadaddy_doc::props::SourceKind::Print, "{c:?}");
        assert!(c.source.doc.as_deref().is_some_and(|x| x.contains("E-001")), "{c:?}");
        assert_eq!(ps.get("circuits").map(cadaddy_doc::props::Prop::text).as_deref(), Some("SP-11, SP-13"));
    }

    /// A note calling conduits from site equipment with no line drawn: each conduit runs from the
    /// equipment to the building's nearest wall and comes up out of the ground at the equipment,
    /// not at the wall (the run's ends follow its points).
    #[test]
    fn a_note_only_run_stubs_up_at_its_equipment_not_at_the_wall() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        // A generator on its pad 40 ft east of the building, its label beside it.
        let g = [11_440.0, 2_300.0];
        pline(&mut d, "E-POWR", &square(g, 40.0), true);
        text(&mut d, "EMERGENCY GENERATOR", g[0] + 60.0, g[1] + 10.0, h);
        // The note, far off, calling two conduits from it; no line drawn for them.
        text(&mut d, "PROVIDE (2) 2\" UNDERGROUND CONDUITS FROM", 12_600.0, 4_600.0, h);
        text(&mut d, "GENERATOR TO TRANSFER SWITCH IN BUILDING.", 12_600.0, 4_570.0, h);
        let read = read("E-001", &d, [9_000.0, 1_000.0, 14_000.0, 5_000.0], &BTreeSet::new(), 12.0);
        assert!(read.equipment.iter().any(|q| q.kind == "generator"), "{:?} {:?}", read.equipment, read.unplaced_labels);
        assert_eq!(read.notes.len(), 1, "{:?}", read.notes);

        let sp = spec_with_slab();
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let gen_at = built
            .equipment
            .iter()
            .find(|e| e.kind == "generator")
            .map(|e| [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0])
            .unwrap_or_else(|| panic!("no generator: {:?}", built.equipment));
        let size = |r: &&MepRun| (r.size_in[0] - 2.0).abs() < 1e-9;
        let runs: Vec<&MepRun> = built.runs.iter().filter(|r| r.top_ft.is_none() && r.points.len() >= 2).filter(size).collect();
        assert_eq!(runs.len(), 2, "{:?}", built.runs);
        // Each run from the generator to the wall: about 40 ft long.
        for r in &runs {
            let (Some(a), Some(z)) = (r.points.first(), r.points.last()) else { panic!("{r:?}") };
            assert!(dist(*a, gen_at) < 12.0, "starts at the generator: {a:?} {gen_at:?}");
            assert!(dist(*z, gen_at) > 30.0 * 12.0, "ends at the wall: {z:?}");
        }
        // Two stub-ups, both at the generator; none at the wall.
        let stubs: Vec<&MepRun> = built.runs.iter().filter(|r| r.top_ft.is_some()).filter(size).collect();
        assert_eq!(stubs.len(), 2, "{stubs:?}");
        for s in &stubs {
            let p = s.points.first().copied().unwrap_or([f64::NAN; 2]);
            assert!(dist(p, gen_at) < 12.0, "stub-up at the generator, not the wall: {p:?} {gen_at:?}");
        }
    }

    /// One line drawn through three poles, a second circuit's poles no line joins, a column of
    /// tags by a sign, a line of two tags over two boxes, a label whose leader reaches its pad.
    #[test]
    fn lines_through_poles_tag_columns_and_rows_and_leaders() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        // SP-5: three poles on one straight line through them.
        for x in [10_100.0, 10_500.0, 10_900.0] {
            pline(&mut d, "E-SITE", &square([x, 3_400.0], 25.0), true);
            text(&mut d, "SP-5", x + 35.0, 3_440.0, h);
        }
        line(&mut d, "E-CIRC", [10_125.0, 3_400.0], [10_875.0, 3_400.0]);
        // A curb passing the poles (its ends at none) and a stripe from one to the next beside
        // the circuit: neither another run.
        line(&mut d, "C-CURB", [10_000.0, 3_410.0], [11_000.0, 3_410.0]);
        line(&mut d, "C-STRIPE", [10_125.0, 3_385.0], [10_475.0, 3_385.0]);
        // SP-7: three poles, no line.
        for (x, y) in [(10_100.0, 4_000.0), (10_700.0, 4_100.0), (11_200.0, 3_900.0)] {
            pline(&mut d, "E-SITE", &square([x, y], 25.0), true);
            text(&mut d, "SP-7", x + 35.0, y - 10.0, h);
        }
        // A sign with its three circuits in a column beside it.
        pline(&mut d, "E-SITE", &square([11_600.0, 3_000.0], 40.0), true);
        text(&mut d, "MONUMENT SIGN", 11_660.0, 2_990.0, h);
        for (k, c) in ["SP-11", "SP-13", "SP-15"].iter().enumerate() {
            text(&mut d, c, 11_480.0, 3_090.0 - 30.0 * k as f64, h);
        }
        // Two boxes in grade, a line of two tags over them.
        for x in [11_000.0, 11_080.0] {
            pline(&mut d, "E-SITE", &square([x, 2_800.0], 12.0), true);
            text(&mut d, "PB", x - 4.0, 2_780.0, h);
        }
        text(&mut d, "SP-17,19 SP-21,23", 10_975.0, 2_830.0, h);
        // A transformer pad far from its label, its leader reaching it.
        pline(&mut d, "E-POWR", &square([12_400.0, 2_200.0], 50.0), true);
        text(&mut d, "PAD MOUNTED TRANSFORMER", 12_900.0, 2_700.0, h);
        pline(&mut d, "E-TEXT", &[[12_895.0, 2_705.0], [12_600.0, 2_705.0], [12_455.0, 2_255.0]], false);
        let read = read("E-001", &d, [9_000.0, 1_000.0, 14_000.0, 5_000.0], &BTreeSet::new(), 12.0);
        let sign = read.equipment.iter().find(|q| q.kind == "sign");
        assert!(sign.is_some_and(|q| q.circuits == ["SP-11", "SP-13", "SP-15"]), "{:?}", read.equipment);
        let boxes: Vec<&Equip> = read.equipment.iter().filter(|q| q.kind == "pull_box").collect();
        assert_eq!(boxes.iter().map(|q| q.circuits.clone()).collect::<Vec<_>>(), [vec!["SP-17,19".to_string()], vec!["SP-21,23".to_string()]]);
        let xfmr = read.equipment.iter().find(|q| q.kind == "transformer");
        assert!(xfmr.is_some_and(|q| (centre(&q.bbox)[0] - 12_400.0).abs() < 1.0), "{:?} {:?}", read.equipment, read.unplaced_labels);

        let mut sp = spec_with_slab();
        let circuit =
            |n: &str, d: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: d.into(), source: "E-601".into(), ..Default::default() };
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "SP".into(),
            circuits: vec![circuit("5", "SITE LIGHTING"), circuit("7", "SITE LIGHTING"), circuit("11", "MONUMENT SIGN")],
            ..Default::default()
        });
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let long = |r: &&MepRun| r.points.len() >= 2 && !r.basis.contains("home run");
        // SP-5: the line split at its middle pole, two drawn runs; SP-7: two inferred links.
        let drawn = built.runs.iter().filter(long).filter(|r| r.made == Made::Drawn).count();
        let inferred = built.runs.iter().filter(long).filter(|r| r.made == Made::Inferred).count();
        assert_eq!((drawn, inferred), (2, 2), "{:?}", built.runs);
        assert_eq!(built.circuits.get("SP-5"), Some(&3));
        assert_eq!(built.circuits.get("SP-7"), Some(&3));
    }

    #[test]
    fn a_site_load_no_plan_carries_is_asked_where_it_is() {
        let row = |d: &str| super::super::breakers::Mismatch {
            kind: "row_no_plan".into(),
            panel: "LP".into(),
            circuit: "LP-9".into(),
            description: d.into(),
            sheet: "E-601".into(),
            ..Default::default()
        };
        let sign = row("MONUMENT SIGN").title();
        assert!(sign.contains("on the site") && sign.contains("where is it?") && sign.contains("underground"), "{sign}");
        assert!(!row("RECEPTACLES").title().contains("on the site"));
    }

    #[test]
    fn site_loads_no_site_plan_carries_are_listed() {
        let mut sp = BuildingSpec::default();
        let circuit =
            |n: &str, d: &str| cadaddy_walk3d::PanelCircuit { number: n.into(), description: d.into(), source: "E-601".into(), ..Default::default() };
        sp.mep.panel_schedules.push(cadaddy_walk3d::PanelSchedule {
            panel: "LP".into(),
            circuits: vec![
                circuit("7", "SITE LIGHTING"),
                circuit("9", "MONUMENT SIGN"),
                circuit("11", "EXTERIOR LIGHTING"),
                circuit("3", "RECEPTACLES"),
            ],
            ..Default::default()
        });
        let built: BTreeSet<String> = ["LP-7".to_string()].into_iter().collect();
        let left = site_loads(&sp, &built);
        assert_eq!(left.iter().map(|l| l.number.as_str()).collect::<Vec<_>>(), ["9"]);
    }

    /// Q6710: a site light's pole comes from its schedule row (or, a row naming no mounting, from
    /// standing clear of the building in the lot): a wall pack, a canopy light, a light drawn
    /// against the wall stay the building's. One pole carries the heads its row, its symbol or
    /// its tags give. A legend's row, a mark with no symbol and a light labelled existing build
    /// nothing.
    fn poles_sheet() -> (Drawing, [f64; 4]) {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        let lamp = |d: &mut Drawing, c: [f64; 2], half: f64, mark: &str| {
            pline(d, "E-SITE", &square(c, half), true);
            text(d, mark, c[0] + half + 15.0, c[1] - 10.0, h);
        };
        // A pole light (its row names the pole).
        lamp(&mut d, [10_200.0, 3_400.0], 25.0, "SL1");
        // One pole drawn with two heads: its square between two same-size head boxes.
        pline(&mut d, "E-SITE", &square([10_700.0, 3_400.0], 5.0), true);
        for dx in [-25.0, 25.0] {
            pline(&mut d, "E-SITE", &[[10_685.0 + dx, 3_392.0], [10_715.0 + dx, 3_392.0], [10_715.0 + dx, 3_408.0], [10_685.0 + dx, 3_408.0]], true);
        }
        text(&mut d, "SL1", 10_760.0, 3_390.0, h);
        // One pole tagged twice (a head each).
        lamp(&mut d, [11_200.0, 3_400.0], 25.0, "SL1");
        text(&mut d, "SL1", 11_180.0, 3_435.0, h);
        // A wall pack drawn just off the wall, a canopy light out on the lot.
        lamp(&mut d, [10_500.0, 2_640.0], 15.0, "WP1");
        lamp(&mut d, [12_000.0, 3_000.0], 15.0, "CN1");
        // A type whose row names no mounting: on a pole out in the lot, on the wall by it.
        lamp(&mut d, [11_800.0, 3_800.0], 25.0, "AL1");
        lamp(&mut d, [10_900.0, 2_660.0], 15.0, "AL1");
        // A twin-head type on one symbol.
        lamp(&mut d, [12_400.0, 3_400.0], 25.0, "SL2");
        // The legend's row: its symbol, its mark, its description.
        lamp(&mut d, [13_000.0, 4_600.0], 25.0, "SL1");
        text(&mut d, "LED AREA LIGHT ON 20' POLE", 13_120.0, 4_590.0, h);
        // A mark with no symbol by it (a note's mention).
        text(&mut d, "SL1", 13_000.0, 1_500.0, h);
        // An existing pole light.
        lamp(&mut d, [12_800.0, 3_000.0], 25.0, "SL1");
        text(&mut d, "(E)", 12_840.0, 2_960.0, h);
        (d, [9_000.0, 1_000.0, 14_000.0, 5_000.0])
    }

    fn poles_spec() -> BuildingSpec {
        let mut sp = spec_with_slab();
        let row = |tag: &str, description: &str, installation: &str| cadaddy_walk3d::FixtureType {
            tag: tag.into(),
            description: description.into(),
            installation: installation.into(),
            source: "E-501 LIGHT FIXTURE SCHEDULE".into(),
            ..cadaddy_walk3d::FixtureType::default()
        };
        sp.mep.fixture_schedule.push(row("WP1", "LED WALL PACK", "WALL"));
        sp.mep.fixture_schedule.push(row("CN1", "LED CANOPY DOWNLIGHT", "RECESSED"));
        sp.mep.fixture_schedule.push(row("AL1", "LED AREA LIGHT, TYPE IV DISTRIBUTION", ""));
        sp.mep.fixture_schedule.push(row("SL2", "TWIN HEAD LED AREA LIGHT ON 25' POLE", "POLE"));
        sp
    }

    #[test]
    fn site_lights_get_poles_only_where_the_schedule_or_the_lot_says() {
        let (d, area) = poles_sheet();
        let types: BTreeSet<String> = ["SL1", "SL2", "WP1", "CN1", "AL1"].iter().map(|t| t.to_string()).collect();
        let read = read("E-001", &d, area, &types, 12.0);
        let sp = poles_spec();
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let poles: Vec<&MepEquipment> = built.equipment.iter().filter(|e| e.kind == "pole").collect();
        let heads: Vec<&ElementTag> = built
            .tags
            .iter()
            .filter(|t| {
                t.fields.get("device_kind").is_some_and(|f| f.value == "luminaire") && t.fields.get("mount").is_some_and(|f| f.value == "pole")
            })
            .collect();
        let marks = |m: &str| heads.iter().filter(|t| t.fields.get("type").is_some_and(|f| f.value == m)).count();
        // SL1 x3 poles (one head, two drawn, two tagged), AL1 in the lot, SL2's twin: 5 poles.
        assert_eq!(poles.len(), 5, "{poles:#?}\n{:#?}", read.lights);
        assert_eq!(built.concrete.iter().filter(|c| c.kind == "pole_base").count(), 5);
        assert_eq!(heads.len(), 8, "{heads:#?}");
        assert_eq!((marks("SL1"), marks("SL2"), marks("AL1"), marks("WP1"), marks("CN1")), (5, 2, 1, 0, 0));
        // Each head its own spot; the wall pack, the canopy light and the light by the wall are
        // the building's.
        let ids: BTreeSet<&str> = heads.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), heads.len());
        assert_eq!(built.lights_on_building, 3);
        // No building plan places them: the wall pack and the light by the wall built on the wall,
        // the canopy light under the canopy (fix-site-poles-followup).
        let on_building: BTreeSet<(String, String)> = built
            .tags
            .iter()
            .filter(|t| !t.fields.contains_key("pole") && t.fields.get("device_kind").is_some_and(|f| f.value == "luminaire"))
            .map(|t| {
                (
                    t.fields.get("type").map(|f| f.value.clone()).unwrap_or_default(),
                    t.fields.get("mount").map(|f| f.value.clone()).unwrap_or_default(),
                )
            })
            .collect();
        let want: BTreeSet<(String, String)> =
            [("AL1", "wall"), ("CN1", "ceiling"), ("WP1", "wall")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(on_building, want);
    }

    /// fix-site-poles-followup: a plan prints its tags in brackets or quotes (`(Z1)`, `"Z2"`) and
    /// the schedule keys them either way; its mounting column gives codes only (`PL` pole, `WS`
    /// wall surface, `CS` ceiling surface), no words. Only the `PL` types get poles; the wall and
    /// canopy types, no building plan placing them, are built on the building.
    #[test]
    fn bracketed_tags_and_mounting_codes_put_only_the_pole_types_on_poles() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        let lamp = |d: &mut Drawing, c: [f64; 2], half: f64, mark: &str| {
            pline(d, "E-SITE", &square(c, half), true);
            text(d, mark, c[0] + half + 15.0, c[1] - 10.0, h);
        };
        lamp(&mut d, [10_200.0, 3_400.0], 25.0, "(Z1)");
        lamp(&mut d, [11_200.0, 3_400.0], 25.0, "(Z1)");
        lamp(&mut d, [12_400.0, 3_400.0], 25.0, "\"Z2\"");
        // A wall light and a canopy light drawn out in the lot (the sheet laid by its centre).
        lamp(&mut d, [11_800.0, 3_800.0], 15.0, "(W1)");
        lamp(&mut d, [12_000.0, 3_000.0], 15.0, "(C1)");
        let area = [9_000.0, 1_000.0, 14_000.0, 5_000.0];
        let mut sp = spec_with_slab();
        for (tag, install) in [("(Z1)", "PL"), ("Z2", "PL"), ("(W1)", "WS"), ("(C1)", "CS")] {
            sp.mep.fixture_schedule.push(cadaddy_walk3d::FixtureType {
                tag: tag.into(),
                installation: install.into(),
                source: "E-601 LIGHT FIXTURE SCHEDULE".into(),
                ..cadaddy_walk3d::FixtureType::default()
            });
        }
        let types: BTreeSet<String> = sp.mep.fixture_schedule.iter().map(|f| f.tag.clone()).collect();
        let read = read("E-101", &d, area, &types, 12.0);
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let poles: Vec<&MepEquipment> = built.equipment.iter().filter(|e| e.kind == "pole").collect();
        let titles: BTreeSet<&str> = poles.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(poles.len(), 3, "{poles:#?}\n{:#?}", read.lights);
        assert_eq!(titles, ["light pole for (Z1)", "light pole for Z2"].into_iter().collect());
        let on = |mark: &str| -> Vec<&ElementTag> {
            built.tags.iter().filter(|t| t.fields.get("type").is_some_and(|f| f.value == mark) && !t.fields.contains_key("pole")).collect()
        };
        let mount = |t: &ElementTag| t.fields.get("mount").map(|f| f.value.clone()).unwrap_or_default();
        assert_eq!(on("(W1)").iter().map(|t| mount(t)).collect::<Vec<_>>(), ["wall"]);
        assert_eq!(on("(C1)").iter().map(|t| mount(t)).collect::<Vec<_>>(), ["ceiling"]);
        assert_eq!((built.lights_mounted_on_building, built.lights_built_on_building), (2, 2));
        // Each put on the building's outline, its basis said.
        for t in on("(W1)").into_iter().chain(on("(C1)")) {
            let at = [t.at_ft[0] * 12.0, t.at_ft[1] * 12.0];
            assert!(nearest_on(&fit.outline, at).is_some_and(|q| dist(q, at) < 1.0), "{t:#?}");
            assert!(t.fields.get("position_basis").is_some_and(|f| f.value.starts_with("derived:")), "{t:#?}");
        }
        // A type the building's plans place already is left to them.
        let mut placed = sp.clone();
        let mut e = ElementTag { id: "device:Level 1:5,5".into(), kind: "device".into(), level: "Level 1".into(), ..Default::default() };
        e.set("type", "W1", "plan");
        placed.tags.push(e);
        let built = plan(&placed, &read, &fit, "Level 1", &mut Seq::default());
        assert_eq!(built.lights_built_on_building, 1);
        // A luminaire table mounting a type on the building at a height: on the wall at it.
        let mut tabled = sp.clone();
        tabled.mep.pole_lights.push(cadaddy_walk3d::PoleLightType {
            label: "C1".into(),
            fixture: "C1".into(),
            pole: "ON BUILDING".into(),
            mounting_height_ft: Some(18.0),
            heads: 1,
            source: "E-601 LUMINAIRE TABLE".into(),
            ..cadaddy_walk3d::PoleLightType::default()
        });
        let built = plan(&tabled, &read, &fit, "Level 1", &mut Seq::default());
        let c1: Vec<(String, String)> = built
            .tags
            .iter()
            .filter(|t| t.fields.get("type").is_some_and(|f| f.value == "(C1)"))
            .map(|t| (mount(t), t.fields.get("mount_height_in").map(|f| f.value.clone()).unwrap_or_default()))
            .collect();
        assert_eq!(c1, [("wall".to_string(), "216".to_string())]);
    }

    /// fix-site-wall-lights-stacked-one-spot: a site plan at its printed scale drawing no outline
    /// of its building, and a closed box elsewhere on the sheet
    /// about the footprint's size. Its wall lights ring the building: 3 south, 2 east, 2 north,
    /// 1 west, and a canopy light north; one pole light in the lot.
    fn stray_outline_sheet() -> (Drawing, [f64; 4], BuildingSpec) {
        let mut d = Drawing::default();
        let h = 18.0;
        // The box elsewhere (a detail's frame): 1100 x 520, nearly the footprint's area.
        pline(&mut d, "0", &[[30_000.0, 9_000.0], [31_100.0, 9_000.0], [31_100.0, 9_520.0], [30_000.0, 9_520.0]], true);
        // The building stands at [20000, 5000] to [20960, 5600]; none of its walls is drawn.
        let lamp = |d: &mut Drawing, c: [f64; 2], half: f64, mark: &str| {
            pline(d, "E-SITE", &square(c, half), true);
            text(d, mark, c[0] + half + 15.0, c[1] - 10.0, h);
        };
        for c in [
            [20_200.0, 4_988.0],
            [20_500.0, 4_988.0],
            [20_800.0, 4_988.0],
            [20_972.0, 5_150.0],
            [20_972.0, 5_450.0],
            [20_300.0, 5_612.0],
            [20_700.0, 5_612.0],
            [19_988.0, 5_300.0],
        ] {
            lamp(&mut d, c, 10.0, "W1");
        }
        lamp(&mut d, [20_480.0, 5_700.0], 10.0, "C1");
        lamp(&mut d, [21_600.0, 4_400.0], 25.0, "SL1");
        let area = [19_000.0, 4_000.0, 32_000.0, 10_000.0];
        let mut sp = spec_with_slab();
        for (tag, install, words) in [("W1", "WS", "LED WALL PACK"), ("C1", "CS", "LED CANOPY DOWNLIGHT")] {
            sp.mep.fixture_schedule.push(cadaddy_walk3d::FixtureType {
                tag: tag.into(),
                description: words.into(),
                installation: install.into(),
                source: "E-601 LIGHT FIXTURE SCHEDULE".into(),
                ..cadaddy_walk3d::FixtureType::default()
            });
        }
        (d, area, sp)
    }

    /// The building's wall face nearest `p` in the spec's walls (80 x 50 ft: 100..1060 x
    /// 100..700, 6 in thick), and its side.
    fn face_side(p: [f64; 2]) -> (f64, char) {
        [(p[1] - 100.0).abs(), (p[0] - 1_060.0).abs(), (p[1] - 700.0).abs(), (p[0] - 100.0).abs()]
            .into_iter()
            .zip(['S', 'E', 'N', 'W'])
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((f64::INFINITY, '?'))
    }

    #[test]
    fn building_lights_off_a_stray_outline_lay_the_sheet_and_land_apart_on_their_walls() {
        let (d, area, sp) = stray_outline_sheet();
        let types: BTreeSet<String> = sp.mep.fixture_schedule.iter().map(|f| f.tag.clone()).collect();
        let real = super::super::guided::SheetScale { scale: 120.0, source: "scale note 1\" = 10'-0\"".into(), ..paper_size() };
        // The box elsewhere alone would place it by its centre.
        let read_only = read("E-101", &d, area, &types, 12.0);
        assert_eq!(register(&read_only, &sp, "Level 1", true).method, "outline centre");
        let (read, fit) = read_laid("E-101", &d, area, &types, &sp, "Level 1", Some(&real), &[]);
        assert_eq!(fit.method, BY_LIGHTS, "{}", fit.why);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let of = |mark: &str| -> Vec<[f64; 2]> {
            built
                .tags
                .iter()
                .filter(|t| t.fields.get("type").is_some_and(|f| f.value == mark))
                .map(|t| [t.at_ft[0] * 12.0, t.at_ft[1] * 12.0])
                .collect()
        };
        let walls = of("W1");
        assert_eq!(walls.len(), 8, "{:#?}", built.tags);
        // Each on its wall's face, on the side the plan draws it, at its own place along it.
        let mut sides: BTreeMap<char, usize> = BTreeMap::new();
        for p in &walls {
            let (off, side) = face_side(*p);
            assert!(off <= 6.0, "{p:?} is {off} in off its wall");
            *sides.entry(side).or_default() += 1;
        }
        assert_eq!(sides, [('E', 2), ('N', 2), ('S', 3), ('W', 1)].into_iter().collect());
        // Where each is drawn, on the face it is drawn by (the sheet's building at [20000, 5000]
        // is the model's at [100, 100]).
        for want in
            [[300.0, 100.0], [600.0, 100.0], [900.0, 100.0], [1_060.0, 250.0], [1_060.0, 550.0], [400.0, 700.0], [800.0, 700.0], [100.0, 400.0]]
        {
            assert!(walls.iter().any(|q| dist(*q, want) <= 18.0), "none at {want:?}: {walls:?}");
        }
        let all: Vec<[f64; 2]> = walls.iter().copied().chain(of("C1")).collect();
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert!(dist(*a, *b) >= 24.0, "{a:?} and {b:?} on one spot");
            }
        }
        // The canopy light under the canopy north of the building; the pole in the lot.
        assert!(of("C1").first().is_some_and(|p| p[1] >= 700.0 && p[1] <= 820.0), "{:?}", of("C1"));
        assert_eq!(built.equipment.iter().filter(|e| e.kind == "pole").count(), 1);
        assert!(built.tags.iter().all(|t| !t.fields.contains_key("position_unsure")));
    }

    #[test]
    fn building_lights_on_a_sheet_not_laid_are_never_stacked_and_are_asked() {
        let (d, area, sp) = stray_outline_sheet();
        let types: BTreeSet<String> = sp.mep.fixture_schedule.iter().map(|f| f.tag.clone()).collect();
        let read = read("E-101", &d, area, &types, 12.0);
        // Laid by the box elsewhere: every light lands off one side of the building.
        let fit = register(&read, &sp, "Level 1", true);
        assert_eq!(fit.method, "outline centre", "{}", fit.why);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let on: Vec<&ElementTag> = built.tags.iter().filter(|t| t.fields.get("type").is_some_and(|f| f.value == "W1" || f.value == "C1")).collect();
        assert_eq!(on.len(), 9);
        let at: Vec<[f64; 2]> = on.iter().map(|t| [t.at_ft[0] * 12.0, t.at_ft[1] * 12.0]).collect();
        for (i, a) in at.iter().enumerate() {
            for b in at.iter().skip(i + 1) {
                assert!(dist(*a, *b) >= 24.0, "{a:?} and {b:?} on one spot");
            }
        }
        for t in &on {
            assert!(t.issues.iter().any(|x| x == "position_unsure"), "{t:#?}");
            assert!(t.fields.get("position_unsure").is_some_and(|f| f.value.starts_with("where on the building")), "{t:#?}");
        }
        assert!(built.findings.iter().any(|f| f.contains("9 luminaire(s) on the building") && f.contains("unsure")), "{:?}", built.findings);
    }

    /// fix-site-poles-followup: a count before the mark is the pole's heads (`(2)Q`); a height after
    /// it is the heads' mounting height (`Q @ 25'`), the pole that less its base; heads tagged one
    /// by one round one pole (a photometric plan's) are that one pole's.
    #[test]
    fn tagged_head_counts_and_heights_make_the_pole() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        pline(&mut d, "E-SITE", &square([10_200.0, 3_400.0], 25.0), true);
        text(&mut d, "(2)Q", 10_240.0, 3_390.0, h);
        // Three heads 4 ft apart, each its own symbol and tag.
        for c in [[11_200.0, 3_400.0], [11_260.0, 3_400.0], [11_230.0, 3_450.0]] {
            pline(&mut d, "E-SITE", &square(c, 8.0), true);
            text(&mut d, "Q @ 25'", c[0] + 10.0, c[1] - 6.0, h);
        }
        let area = [9_000.0, 1_000.0, 14_000.0, 5_000.0];
        let mut sp = spec_with_slab();
        sp.mep.fixture_schedule.push(cadaddy_walk3d::FixtureType {
            tag: "Q".into(),
            description: "LED AREA LIGHT".into(),
            source: "E-601 LIGHT FIXTURE SCHEDULE".into(),
            ..cadaddy_walk3d::FixtureType::default()
        });
        let types: BTreeSet<String> = ["Q".to_string()].into_iter().collect();
        let read = read("E-101", &d, area, &types, 12.0);
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let mut poles: Vec<(String, String)> = built
            .equipment
            .iter()
            .filter(|e| e.kind == "pole")
            .map(|e| (e.properties.get("HEADS").cloned().unwrap_or_default(), e.properties.get("POLE HEIGHT").cloned().unwrap_or_default()))
            .collect();
        poles.sort();
        assert_eq!(poles, [("2".to_string(), "20 ft".to_string()), ("3".to_string(), "22.5 ft".to_string())], "{:#?}", read.lights);
        assert_eq!(built.heads, 5);
    }

    #[test]
    fn site_tags_marks_and_mounting_codes_are_read() {
        assert_eq!(mark_key(" (A1) "), "A1");
        assert_eq!(mark_key("\"k3\""), "K3");
        assert_eq!(site_tag("(2)S1"), Some(("S1".into(), Some(2), None)));
        assert_eq!(site_tag("2-S1"), Some(("S1".into(), Some(2), None)));
        assert_eq!(site_tag("S1 @ 25'"), Some(("S1".into(), None, Some(25.0))));
        assert_eq!(site_tag("K9 @ 12\u{2019}"), Some(("K9".into(), None, Some(12.0))));
        assert_eq!(site_tag("(A1)"), Some(("A1".into(), None, None)));
        // A type named with digits first is itself; a sentence is no tag.
        assert_eq!(site_tag("2S1"), Some(("2S1".into(), None, None)));
        assert_eq!(site_tag("MOUNTED @ 20' ON WALL"), None);
        assert_eq!(site_tag("SEE NOTE 2"), None);
        assert_eq!(mount_code("PL"), Some(true));
        assert_eq!(mount_code("WS"), Some(false));
        assert_eq!(mount_code("CS"), Some(false));
        assert_eq!(mount_code("R"), Some(false));
        assert_eq!(mount_code("G"), None);
        assert_eq!(mount_code("IN GRADE"), None);
        assert_eq!(mount_code(""), None);
    }

    fn light_at(mark: &str, at: [f64; 2], tags: usize, mount_ft: Option<f64>) -> Light {
        Light {
            mark: mark.into(),
            at,
            bbox: [at[0] - 5.0, at[1] - 5.0, at[0] + 5.0, at[1] + 5.0],
            symbol: None,
            circuit: None,
            heads_drawn: 1,
            tags,
            existing: false,
            tagged_heads: None,
            mount_ft,
            mount_from: None,
            heads_at: Vec::new(),
        }
    }

    /// fix-site-poles-followup: a photometric plan beside the site plan, the same poles moved by
    /// one shift: laid on the site plan by the shift its poles agree on, each of its poles the
    /// site plan's (its height and its tagged heads given to it), one the site plan misses added
    /// where it puts it, a type only it tags (a wall light) left out.
    #[test]
    fn a_photometric_view_is_laid_on_the_site_plan_by_the_poles_both_draw() {
        let shift = [3_000.0, -40.0];
        let poles = [[0.0, 0.0], [1_000.0, 0.0], [0.0, 1_200.0], [900.0, 900.0]];
        let mut site = SiteRead { upf: 12.0, ..SiteRead::default() };
        site.lights = poles.iter().take(3).map(|p| light_at("S1", *p, 1, None)).collect();
        let mut photo = SiteRead { upf: 12.0, ..SiteRead::default() };
        // Its own small offsets (a few feet), the last pole the site plan doesn't draw.
        photo.lights = poles
            .iter()
            .enumerate()
            .map(|(i, p)| light_at("S1", [p[0] + shift[0] + 20.0 * i as f64, p[1] + shift[1]], if i == 1 { 2 } else { 1 }, Some(25.0)))
            .collect();
        photo.lights.push(light_at("K7", [500.0 + shift[0], 500.0 + shift[1]], 1, Some(10.0)));
        let Some((t, matched, added)) = merge_view(&mut site, &photo, "E-1") else { panic!("not laid: {:#?}", site.lights) };
        assert!(dist(t, shift) < 25.0 * 12.0, "{t:?}");
        assert_eq!((matched, added), (3, 1));
        assert_eq!(site.lights.len(), 4);
        assert!(site.lights.iter().all(|l| l.mark == "S1" && l.mount_ft == Some(25.0)), "{:#?}", site.lights);
        assert_eq!(site.lights.get(1).map(|l| l.tags), Some(2));
        let added_at = site.lights.get(3).map(|l| l.at).unwrap_or_default();
        assert!(dist(added_at, [900.0, 900.0]) < 70.0, "{added_at:?}");
        // One pair alone is no agreement: not laid.
        let mut lone = SiteRead { upf: 12.0, lights: vec![light_at("S1", [0.0, 0.0], 1, None)], ..SiteRead::default() };
        assert!(merge_view(&mut lone, &photo, "E-1").is_none());
    }

    #[test]
    fn a_hatchs_pieces_are_no_pull_boxes() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        // A planting bed's hatch: small squares close together, letters read among them.
        for i in 0..10 {
            for j in 0..8 {
                pline(&mut d, "L-PLNT-HATCH", &square([11_500.0 + 20.0 * f64::from(i), 3_500.0 + 20.0 * f64::from(j)], 6.0), true);
            }
        }
        for at in [[11_545.0, 3_555.0], [11_605.0, 3_595.0], [11_625.0, 3_515.0]] {
            text(&mut d, "J", at[0], at[1], h);
        }
        // A pull box its mark names, on its own.
        pline(&mut d, "E-SITE", &square([10_500.0, 3_200.0], 15.0), true);
        text(&mut d, "PB", 10_530.0, 3_195.0, h);
        let read = read("E-001", &d, [9_000.0, 1_000.0, 14_000.0, 5_000.0], &BTreeSet::new(), 12.0);
        let boxes: Vec<&Equip> = read.equipment.iter().filter(|q| q.kind == "pull_box").collect();
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        let sp = spec_with_slab();
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        assert_eq!(built.equipment.iter().filter(|e| e.kind == "pull_box").count(), 1);
    }

    /// Q6901: a site plan's box marks build a box only at the one small symbol each mark sits in
    /// or touches. A circled `J` against a sign's pad, and one in a hexagon beside a key note's
    /// marker and a curb's pieces, were read as the cluster of everything drawn round them (boxes
    /// 10 ft across, the sign's own pad taken); a stray letter in a landscape island and one on a
    /// dot-sized square were pull boxes 8 by 10 ft and 3 in. Now: the sign's and the detector's
    /// junction boxes at grade on them, the key note's handhole in grade at its noted size, every
    /// box its note's or its kind's size (none over 3 ft), the rest counted, not built.
    #[test]
    fn box_marks_build_one_box_at_their_own_symbol_sized_by_note_or_rule() {
        let mut d = Drawing::default();
        let h = 18.0;
        pline(&mut d, "-BASEC-BUILD", &[[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]], true);
        let ring = |c: [f64; 2], r: f64, n: u32| -> Vec<[f64; 2]> {
            (0..n).map(|k| f64::from(k) * std::f64::consts::TAU / f64::from(n)).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect()
        };
        // A sign's pad with its label, a circled J against it.
        pline(&mut d, "0", &square([11_600.0, 3_000.0], 40.0), true);
        text(&mut d, "MONUMENT SIGN", 11_660.0, 2_990.0, h);
        pline(&mut d, "0", &ring([11_535.0, 3_000.0], 14.0, 16), true);
        text(&mut d, "J", 11_530.0, 2_992.0, h);
        // A detector's J in a circle, its key note's hexagon against it and curb pieces round both.
        pline(&mut d, "0", &ring([10_500.0, 3_300.0], 14.0, 16), true);
        text(&mut d, "J", 10_495.0, 3_292.0, h);
        pline(&mut d, "0", &ring([10_535.0, 3_300.0], 18.0, 6), true);
        text(&mut d, "2", 10_530.0, 3_292.0, h);
        for k in 0..4 {
            let x = 10_420.0 + 60.0 * f64::from(k);
            pline(&mut d, "0", &[[x, 3_330.0], [x + 50.0, 3_330.0], [x + 50.0, 3_336.0], [x, 3_336.0]], true);
        }
        // A J the key note calls a handhole, its size printed in the note.
        pline(&mut d, "0", &square([12_300.0, 3_600.0], 12.0), true);
        text(&mut d, "J", 12_295.0, 3_592.0, h);
        pline(&mut d, "0", &ring([12_340.0, 3_600.0], 18.0, 6), true);
        text(&mut d, "3", 12_335.0, 3_592.0, h);
        // A landscape island with a stray letter OCR read in it; a dot-sized square by another.
        pline(&mut d, "0", &[[12_800.0, 2_200.0], [12_896.0, 2_200.0], [12_896.0, 2_320.0], [12_800.0, 2_320.0]], true);
        text(&mut d, "J", 12_840.0, 2_250.0, h);
        pline(&mut d, "0", &square([13_200.0, 2_500.0], 1.5), true);
        text(&mut d, "J", 13_202.0, 2_496.0, h);
        // A J with nothing drawn by it, and the legend's row.
        text(&mut d, "J", 9_400.0, 4_600.0, h);
        pline(&mut d, "0", &ring([9_410.0, 1_300.0], 14.0, 16), true);
        text(&mut d, "J", 9_405.0, 1_292.0, h);
        text(&mut d, "JUNCTION BOX AT GRADE", 9_440.0, 1_292.0, h);
        // The key notes.
        text(&mut d, "KEYNOTES:", 13_300.0, 4_800.0, h);
        text(&mut d, "1. MARQUEE SIGN, SEE ELEVATIONS.", 13_300.0, 4_760.0, h);
        text(&mut d, "2. DRIVE-THRU VEHICLE DETECTOR LOOP.", 13_300.0, 4_730.0, h);
        text(&mut d, "3. 24\"X36\" HANDHOLE IN GRADE.", 13_300.0, 4_700.0, h);
        let read = read("E-001", &d, [9_000.0, 1_000.0, 14_000.0, 5_000.0], &BTreeSet::new(), 12.0);
        let of = |k: &str| read.equipment.iter().filter(|q| q.kind == k).collect::<Vec<_>>();
        assert_eq!(of("pull_box").len(), 1, "{:?}", read.equipment);
        assert_eq!(of("junction_box").len(), 2, "{:?}", read.equipment);
        assert_eq!(of("sign").len(), 1, "the sign keeps its pad: {:?} {:?}", read.equipment, read.unplaced_labels);
        assert!(of("pull_box").iter().all(|q| q.noted_in == Some([24.0, 36.0])), "{:?}", of("pull_box"));
        let serves: Vec<Option<String>> = of("junction_box").iter().map(|q| q.serves.clone()).collect();
        assert!(serves.iter().any(|s| s.as_deref() == Some("MONUMENT SIGN")), "{serves:?}");
        assert!(serves.iter().any(|s| s.as_deref().is_some_and(|v| v.starts_with("key note 2: DRIVE-THRU"))), "{serves:?}");
        assert_eq!(read.boxes, BoxMarks { read: 7, built: 3, refused: 2, bare: 1, legend: 1, same_symbol: 0 }, "{:?}", read.boxes);

        let sp = spec_with_slab();
        let fit = register(&read, &sp, "Level 1", true);
        let built = plan(&sp, &read, &fit, "Level 1", &mut Seq::default());
        let boxes: Vec<&MepEquipment> = built.equipment.iter().filter(|e| e.kind == "pull_box" || e.kind == "junction_box").collect();
        assert_eq!(boxes.len(), 3, "{boxes:?}");
        // None over 3 ft; each sized by its note or its kind's default, never by what is drawn round it.
        let side = |e: &MepEquipment| (e.max[0] - e.min[0]).abs().max((e.max[1] - e.min[1]).abs()) / sp.units_per_foot;
        assert!(boxes.iter().all(|e| side(e) <= 3.0), "{boxes:?}");
        let pb = boxes.iter().find(|e| e.kind == "pull_box");
        assert!(pb.is_some_and(|e| e.bottom_ft < 0.0 && (side(e) - 3.0).abs() < 1e-6), "{pb:?}");
        assert!(pb.is_some_and(|e| e.sources.get("size").is_some_and(|v| v.starts_with("noted: key note 3"))), "{pb:?}");
        for e in boxes.iter().filter(|e| e.kind == "junction_box") {
            assert!(e.bottom_ft == 0.0 && (side(e) - 0.5).abs() < 1e-6, "{e:?}");
            assert!(e.sources.get("size").is_some_and(|v| v.starts_with("rule: trade practice")), "{e:?}");
            assert!(e.properties.get("MOUNTING").is_some_and(|m| m.starts_with("at grade on the device")), "{e:?}");
            assert!(!built.pads.iter().any(|p| p.equipment == e.tag), "a junction box stands on no pad: {:?}", built.pads);
        }
    }

    #[test]
    fn a_box_size_is_read_from_its_note() {
        assert_eq!(noted_box_in("PROVIDE 17\"X30\" HANDHOLE", 144.0), Some([17.0, 30.0]));
        assert_eq!(noted_box_in("17\" x 30\" x 18\" PULL BOX", 144.0), Some([17.0, 30.0]));
        assert_eq!(noted_box_in("4'X6' VAULT", 144.0), Some([48.0, 72.0]));
        assert_eq!(noted_box_in("2'-0\" X 3'-0\" BOX", 144.0), Some([24.0, 36.0]));
        assert_eq!(noted_box_in("24X36 BOX", 144.0), None);
        assert_eq!(noted_box_in("20'X30' PAD", 144.0), None);
    }

    /// Q6786: a civil grading plan at 1" = 20' beside the trade's site plan: the building's
    /// outline with its finished floor (`FF= 100.00`), the finished grade falling from 6 in under
    /// the floor at the walls to 3 ft under it 100 ft out, printed as spot grades (some with the
    /// hundreds left off, some in full, a top of curb) and contour labels. The site plan's
    /// buried runs (the poles' circuit, its home run, the secondary, the primary its note calls)
    /// were laid at their cover below the floor: short of it out there, at or above grade at the
    /// far pole. Laid to grade, every station outside the building keeps its cover, nothing is
    /// above grade, the stub-ups go down to their runs, and a rerun changes nothing.
    #[test]
    fn the_site_plans_buried_runs_are_laid_to_finished_grade() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, SheetScale, grade_step, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = site_sheet();
        // The grading plan: the building square to the sheet at (20 000, 5 000), 80 x 50 ft.
        let mut grading = Drawing::default();
        let (ox, oy) = (20_000.0, 5_000.0);
        pline(&mut grading, "C-BLDG", &[[ox, oy], [ox + 960.0, oy], [ox + 960.0, oy + 600.0], [ox, oy + 600.0]], true);
        text(&mut grading, "FF= 100.00", ox + 400.0, oy + 300.0, 12.0);
        text(&mut grading, "GRADING PLAN", ox + 200.0, oy - 2_500.0, 24.0);
        // The grade at a point, by its distance from the building (sheet inches).
        let grade_at = |x: f64, y: f64| {
            let dx = (ox - x).max(x - (ox + 960.0)).max(0.0);
            let dy = (oy - y).max(y - (oy + 600.0)).max(0.0);
            99.5 - 2.5 * (dx.hypot(dy) / 1_200.0).min(1.0)
        };
        let mut k = 0usize;
        for i in -8..=14 {
            for j in -8..=14 {
                let (x, y) = (ox + 120.0 * f64::from(i), oy + 120.0 * f64::from(j));
                if x > ox && x < ox + 960.0 && y > oy && y < oy + 600.0 {
                    continue;
                }
                k += 1;
                let z = grade_at(x, y);
                let v = match k % 4 {
                    0 => format!("{:.2}", z - 90.0),
                    1 => format!("{z:.2}"),
                    2 => format!("T/C = {:.2}", z + 0.5 - 90.0),
                    _ => format!("{:.2}", z - 90.0),
                };
                text(&mut grading, &v, x, y, 8.0);
            }
        }
        // Contour labels where the grade is a whole foot (out where it has fallen 1.5 and 2.5 ft).
        text(&mut grading, "98", ox + 960.0 + 480.0, oy + 300.0, 8.0);
        text(&mut grading, "97", ox + 960.0 + 1_500.0, oy + 300.0, 8.0);
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter().chain(grading.model.iter()) {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(spec_with_slab().to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let region = |number: &str, discipline: &str, rect: [f64; 4]| SheetRegion {
            number: number.into(),
            level: SITE_LEVEL.into(),
            discipline: discipline.into(),
            kind: "plan".into(),
            rect,
            area: Some(rect),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        };
        let grading_area = [ox - 1_200.0, oy - 2_600.0, ox + 2_200.0, oy + 2_000.0];
        job.sheet_regions = vec![region("E-001", "E", area), region("C-301", "C", grading_area)];
        for sheet in ["E-001", "C-301"] {
            let scale: SheetScale = serde_json::from_value(serde_json::json!({"sheet": sheet, "scale": 240.0, "source": "scale note 1\"=20'"}))
                .unwrap_or_else(|e| panic!("{e}"));
            job.sheet_scales.push(scale);
        }
        let mut result = serde_json::json!({});
        site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
        // The model's buried conduit objects (each run's, at its lowest).
        let objects = |s: &crate::Session| {
            let d = s.doc().unwrap_or_else(|e| panic!("{e}"));
            let ug: Vec<&cadaddy_doc::Entity> =
                d.model.iter().map(|e| &**e).filter(|e| super::super::bimlook::made_tag(e, "system") == Some(super::super::ugplan::E_UG)).collect();
            let low = ug
                .iter()
                .filter_map(|e| match &e.kind {
                    EntityKind::Mesh(m) => Some(m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min)),
                    _ => None,
                })
                .fold(f64::INFINITY, f64::min);
            (ug.len(), low)
        };
        let mut seen = vec![objects(&s)];
        let mut graded = Vec::new();
        for _ in 0..2 {
            let mut result = serde_json::json!({});
            grade_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
            graded.push(result["finished_grade"].clone());
            seen.push(objects(&s));
        }
        let g = graded.first().cloned().unwrap_or_default();
        eprintln!("{g:#}");
        // Read: the grading plan's grades, its floor the datum.
        assert!(g["grades"].as_u64().is_some_and(|n| n > 100), "{g:#}");
        assert!(g["datum"].as_str().is_some_and(|d| d.contains("FF= 100.00")), "{g:#}");
        // Before: laid from the floor, short of cover out there and out of the ground at the end.
        assert!(g["before"]["segments_short_of_cover"].as_u64().is_some_and(|n| n > 0), "{g:#}");
        assert!(g["before"]["min_cover_in"].as_f64().is_some_and(|c| c < 6.0), "{g:#}");
        // After: every station outside keeps its cover (24 in to the top), none above grade.
        assert_eq!(g["after"]["segments_short_of_cover"], serde_json::json!(0), "{g:#}");
        assert_eq!(g["after"]["segments_above_grade"], serde_json::json!(0), "{g:#}");
        assert_eq!(g["after"]["stations_without_grade"], serde_json::json!(0), "{g:#}");
        assert!(g["after"]["min_cover_in"].as_f64().is_some_and(|c| c >= 23.5), "{g:#}");
        assert!(g["runs_regraded"].as_u64().is_some_and(|n| n >= 3) && g["stub_ups_lowered"].as_u64().is_some_and(|n| n >= 1), "{g:#}");
        // Each says so, and a rerun has nothing to do.
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
        let site_runs: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.source_sheet.starts_with(SOURCE_PREFIX)).collect();
        assert!(site_runs.iter().filter(|r| r.top_ft.is_none()).all(|r| r.height_source.contains("laid to finished grade")), "{site_runs:#?}");
        let again = graded.get(1).cloned().unwrap_or_default();
        assert_eq!(again["runs_regraded"], serde_json::json!(0), "{again:#}");
        assert_eq!(again["after"], g["after"], "{again:#}");
        // The model's buried conduit built again, deeper, once: none left behind or doubled.
        eprintln!("buried conduit objects (count, lowest z) after site work, then each grade pass: {seen:?}");
        let (first, after, rerun) = (seen[0], seen[1], seen[2]);
        assert!(first.0 > 0 && after.0 >= first.0 && after.0 <= 3 * first.0, "{seen:?}");
        assert!(after.1 < first.1 - 6.0, "deeper: {seen:?}");
        assert_eq!(after, rerun, "{seen:?}");
    }

    #[test]
    fn a_lone_letter_type_does_not_make_a_site_sheet_a_trades() {
        let t = |v: &str| TextItem { value: v.into(), at: Vec2::ZERO, height: 1.0, rotation: 0.0 };
        let types: BTreeSet<String> = ["A", "C", "SL1"].iter().map(|x| x.to_string()).collect();
        // Grid letters, a detail's mark: the architectural site plan stays civil.
        assert!(trade_content(&[t("A"), t("C"), t("PARKING")], &types).is_none());
        assert!(trade_content(&[t("A"), t("SL1")], &types).is_some());
    }

    #[test]
    fn the_job_builds_nothing_off_an_existing_site_plan() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let (site, area) = site_sheet();
        let sp = spec_with_slab();
        if let Ok(d) = s.doc_mut() {
            for e in site.model.iter() {
                let _ = d.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            d.building_spec = Some(sp.to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        job.sheet_regions = vec![SheetRegion {
            number: "E-001".into(),
            level: SITE_LEVEL.into(),
            discipline: "E".into(),
            kind: "plan".into(),
            rect: area,
            area: Some(area),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: Some(cadaddy_walk3d::levels::SheetView { title: "EXISTING SITE PLAN".into(), rect: area }),
        }];
        let mut result = serde_json::json!({});
        site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
        let w = &result["site_work"];
        assert_eq!(w["poles"].as_u64().unwrap_or(0), 0, "{w:#}");
        assert_eq!(w["luminaires"].as_u64().unwrap_or(0), 0, "{w:#}");
        let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "pole").count(), 0);
    }

    #[test]
    fn existing_plans_labels_and_pole_heads_are_read_from_their_words() {
        assert!(existing_sheet("EXISTING SITE PLAN"));
        assert!(existing_sheet("SITE DEMOLITION PLAN"));
        assert!(!existing_sheet("SITE PLAN - EXISTING AND NEW"));
        assert!(!existing_sheet("ELECTRICAL SITE PLAN"));
        assert!(says_existing("EX. POLE LIGHT"));
        assert!(says_existing("(E) LIGHT TO REMAIN"));
        assert!(!says_existing("NEW POLE LIGHT"));
        assert!(!says_existing("EXIT SIGN"));
        assert_eq!(row_heads("LED AREA LIGHT, BACK TO BACK, 25' POLE"), Some(2));
        assert_eq!(row_heads("QUAD HEAD AREA LIGHT"), Some(4));
        assert_eq!(row_heads("LED AREA LIGHT"), None);
    }

    /// A site plan of the lot at 1" = 20' (drawing units inches, full size): the building's
    /// outline (80 x 50 ft, `-BASEC-BUILD`) and a pole light's symbol at each of `poles`, its tag
    /// (a type mark, or a panel circuit) beside it.
    fn pole_sheet(poles: &[([f64; 2], &str)]) -> (Drawing, [f64; 4]) {
        let mut d = Drawing::default();
        let outline = vec![[10_000.0, 2_000.0], [10_960.0, 2_000.0], [10_960.0, 2_600.0], [10_000.0, 2_600.0]];
        pline(&mut d, "-BASEC-BUILD", &outline, true);
        for (p, tag) in poles {
            pline(&mut d, "E-LGHT", &square(*p, 25.0), true);
            text(&mut d, tag, p[0] + 40.0, p[1] - 10.0, 18.0);
        }
        (d, [9_000.0, 1_000.0, 14_000.0, 5_000.0])
    }

    /// A site pole light as a site lighting schedule gives it: its heads 22 ft above grade on a
    /// 20 ft pole on a 2 ft base, each head 110 W.
    fn scheduled_pole(label: &str, heads: u32, spread: Option<f64>) -> cadaddy_walk3d::PoleLightType {
        cadaddy_walk3d::PoleLightType {
            label: label.into(),
            fixture: label.split('@').next().unwrap_or(label).into(),
            heads,
            spread_deg: spread,
            mounting_height_ft: Some(22.0),
            pole: "SQUARE STEEL".into(),
            pole_ft: Some(20.0),
            base_ft: Some(2.0),
            watts: Some(110.0),
            description: "AREA LIGHT TYPE 4".into(),
            source: "E-7 SITE LIGHTING SCHEDULE".into(),
            pole_source: "E-7 note (20' POLE + 2' BASE)".into(),
            ..cadaddy_walk3d::PoleLightType::default()
        }
    }

    fn field(t: &ElementTag, k: &str) -> String {
        t.fields.get(k).map(|f| f.value.clone()).unwrap_or_default()
    }

    fn luminaires(built: &Built) -> Vec<&ElementTag> {
        built.tags.iter().filter(|t| field(t, "device_kind") == "luminaire").collect()
    }

    /// Q6787: a site lighting schedule's pole types (P1 one head; P2 two heads 180 degrees apart;
    /// both 22 ft above grade, a 20 ft pole on a 2 ft base) and two pole symbols on the site plan.
    /// Each pole carries its arrangement's heads, every head a luminaire of its type with its
    /// watts, its pole and its aim, at the scheduled height above grade; the pole stands on its
    /// base and the base on grade (the floor of the slab level until grade is read, and said so).
    #[test]
    fn a_site_poles_heads_are_its_schedules_arrangement_at_its_mounting_height() {
        let (d, area) = pole_sheet(&[([10_200.0, 3_400.0], "P1"), ([11_100.0, 3_400.0], "P2")]);
        let mut sp = spec_with_slab();
        sp.mep.pole_lights = vec![scheduled_pole("P1", 1, None), scheduled_pole("P2", 2, Some(180.0))];
        let types: BTreeSet<String> = ["P1".to_string(), "P2".to_string()].into_iter().collect();
        let read = read("E-001", &d, area, &types, 12.0);
        assert_eq!(read.lights.len(), 2, "{:?}", read.lights);
        let fit = register(&read, &sp, "Level 1", true);
        assert!(fit.fitted(), "{}", fit.why);
        let mut seq = Seq::default();
        let built = plan(&sp, &read, &fit, "Level 1", &mut seq);
        let lights = luminaires(&built);
        // CHECK: the luminaires on the poles are the heads their arrangements give (1 + 2).
        assert_eq!((built.poles, built.heads, lights.len()), (2, 3, 3), "{lights:#?}");
        // CHECK: each head at the scheduled mounting height above grade (22 ft), with its type,
        // watts, pole and aim.
        for t in &lights {
            assert_eq!(
                (field(t, "mount_height_in"), field(t, "above_grade_in"), field(t, "watts")),
                ("264".into(), "264".into(), "110".into()),
                "{t:#?}"
            );
            assert!(field(t, "pole").starts_with("POLE-") && !field(t, "aim_deg").is_empty(), "{t:#?}");
            assert!(field(t, "grade").contains("no finished grade"), "{t:#?}");
            assert_eq!(field(t, "product"), "AREA LIGHT TYPE 4");
        }
        let twin: Vec<&&ElementTag> = lights.iter().filter(|t| field(t, "type") == "P2").collect();
        assert_eq!(twin.len(), 2, "{lights:#?}");
        assert_eq!(field(twin[0], "pole"), field(twin[1], "pole"));
        let aims: Vec<f64> = twin.iter().filter_map(|t| field(t, "aim_deg").parse::<f64>().ok()).collect();
        assert!(aims.len() == 2 && ((aims[0] - aims[1]).abs() - 180.0).abs() < 1.0, "{aims:?}");
        assert!(field(twin[0], "arrangement").starts_with("2 head(s)"), "{twin:#?}");
        // The lone head faces the lot, away from the building (north of it: 90 degrees).
        let lone = lights.iter().find(|t| field(t, "type") == "P1").unwrap_or_else(|| panic!("{lights:#?}"));
        assert_eq!(field(lone, "aim_deg"), "90");
        // The poles: 20 ft on bases standing 2 ft above grade.
        let poles: Vec<&MepEquipment> = built.equipment.iter().filter(|e| e.kind == "pole").collect();
        assert!(poles.iter().all(|e| (e.height_ft - 20.0).abs() < 1e-9 && (e.bottom_ft - 2.0).abs() < 1e-9), "{poles:#?}");
        let bases: Vec<&ConcreteElement> = built.concrete.iter().filter(|c| c.kind == "pole_base").collect();
        assert!(bases.len() == 2 && bases.iter().all(|c| (c.top_ft - 2.0).abs() < 1e-9), "{bases:#?}");
    }

    /// Q6787: the electrical site plan draws a pole tagged only by its circuit, and the photometric
    /// plan of the same site labels its pole light there (`P2`, two heads) and one more (`P1`) the
    /// site plan does not draw. The site plan's pole is that pole light (its heads, its circuit);
    /// the photometric plan's other pole is built where it puts it; none twice.
    #[test]
    fn a_photometric_plans_labels_type_the_site_plans_poles_and_add_the_ones_it_misses() {
        let mut sp = spec_with_slab();
        sp.mep.pole_lights = vec![scheduled_pole("P1", 1, None), scheduled_pole("P2", 2, Some(180.0))];
        let none: BTreeSet<String> = BTreeSet::new();
        let labels: BTreeSet<String> = ["P1".to_string(), "P2".to_string()].into_iter().collect();
        let (site, area) = pole_sheet(&[([10_200.0, 3_400.0], "LP-7")]);
        let site = read("E-001", &site, area, &none, 12.0);
        assert!(site.lights.first().is_some_and(|l| l.mark.is_empty() && l.circuit.as_deref() == Some("LP-7")), "{:?}", site.lights);
        // The photometric plan's pole 2 ft off the site plan's.
        let (photo, area) = pole_sheet(&[([10_224.0, 3_400.0], "P2"), ([11_100.0, 3_400.0], "P1")]);
        let photo = read("E-009", &photo, area, &labels, 12.0);
        let (site_fit, photo_fit) = (register(&site, &sp, "Level 1", true), register(&photo, &sp, "Level 1", true));
        assert!(site_fit.fitted() && photo_fit.fitted());
        let spots: Vec<([f64; 2], String, String)> =
            photo.lights.iter().map(|l| (photo_fit.to_model(l.at), l.mark.clone(), "E-009".to_string())).collect();
        let reads = vec![("E-001".to_string(), site, site_fit)];
        let mut seq =
            Seq { assigned: assign_labels(&sp, &reads, &spots), photometric: ["E-009".to_string()].into_iter().collect(), ..Seq::default() };
        seq.claimed = seq.assigned.values().filter_map(|(.., si)| spots.get(*si).map(|x| x.0)).collect();
        assert_eq!(seq.claimed.len(), 1, "{:?}", seq.assigned);
        let a = plan(&sp, &reads[0].1, &reads[0].2, "Level 1", &mut seq);
        let b = plan(&sp, &photo, &photo_fit, "Level 1", &mut seq);
        let (la, lb) = (luminaires(&a), luminaires(&b));
        assert_eq!((a.poles, la.len()), (1, 2), "{la:#?}");
        assert!(la.iter().all(|t| field(t, "type") == "P2" && field(t, "circuit") == "LP-7"), "{la:#?}");
        assert!(field(la[0], "type_basis").contains("photometric plan E-009"), "{la:#?}");
        assert_eq!((b.poles, lb.len()), (1, 1), "{lb:#?}");
        assert_eq!(field(lb[0], "type"), "P1");
        // A light the table mounts on the building is never on a pole.
        sp.mep.pole_lights.push(cadaddy_walk3d::PoleLightType {
            label: "WB".into(),
            fixture: "WB".into(),
            heads: 1,
            pole: "ON BUILDING".into(),
            ..Default::default()
        });
        let (wall, area) = pole_sheet(&[([10_200.0, 3_400.0], "WB")]);
        let wb: BTreeSet<String> = ["WB".to_string()].into_iter().collect();
        let wall = read("E-001", &wall, area, &wb, 12.0);
        let fit = register(&wall, &sp, "Level 1", true);
        let c = plan(&sp, &wall, &fit, "Level 1", &mut Seq::default());
        assert_eq!((c.poles, c.lights_mounted_on_building), (0, 1), "{:?}", c.findings);
    }

    #[test]
    fn an_arrangement_gives_a_poles_heads_and_the_angle_between_them() {
        assert_eq!(arrangement("BACK-BACK SA 2@180"), (Some(2), Some(180.0)));
        assert_eq!(arrangement("2 @ 90 degrees SA@90"), (Some(2), Some(90.0)));
        assert_eq!(arrangement("SINGLE SA"), (Some(1), None));
        assert_eq!(arrangement("SA@90"), (Some(2), Some(90.0)));
        assert_eq!(arrangement("QUAD"), (Some(4), Some(90.0)));
        assert_eq!(arrangement("3@120"), (Some(3), Some(120.0)));
        assert_eq!(arrangement("SA"), (None, None));
        assert_eq!(feet_cell("22"), Some(22.0));
        assert_eq!(feet_cell("22'-6\""), Some(22.5));
        assert_eq!(feet_cell("0.555"), None);
        assert_eq!(feet_cell(""), None);
        assert_eq!(pole_and_base_ft("(20' POLE + 2' BASE)"), Some((20.0, 2.0)));
        assert_eq!(pole_and_base_ft("25 FT POLE ON 3' BASE"), Some((25.0, 3.0)));
        assert_eq!(pole_and_base_ft("POLE LIGHT MOUNTING HEIGHT=22FT"), None);
        assert_eq!(pole_and_base_ft("(20\u{2019} POLE + 2\u{2019} BASE)"), Some((20.0, 2.0)));
    }

    /// Q6787: a photometric plan draws a twin pole light as its two heads, each outlined twice
    /// (nested), the pole between them and its label beside the lower head; a single head beside
    /// its label; the table's sample symbol beside the label in the table. Each pole stands at the
    /// centre of the heads its arrangement gives, the table's sample is no pole, and a stacked
    /// pattern of outlines (each head drawn twice) is still its heads.
    #[test]
    fn a_photometric_plans_pole_is_at_the_centre_of_its_labelled_heads() {
        let mut d = Drawing::default();
        let head = |d: &mut Drawing, c: [f64; 2]| {
            pline(d, "0", &[[c[0] - 24.0, c[1] - 36.0], [c[0] + 24.0, c[1] - 36.0], [c[0] + 24.0, c[1] + 36.0], [c[0] - 24.0, c[1] + 36.0]], true);
            pline(d, "0", &[[c[0] - 21.0, c[1] - 32.0], [c[0] + 21.0, c[1] - 32.0], [c[0] + 21.0, c[1] + 32.0], [c[0] - 21.0, c[1] + 32.0]], true);
        };
        // A twin pole at (1000, 1000): heads 72 in above and below it, its arm between.
        head(&mut d, [1_000.0, 928.0]);
        head(&mut d, [1_000.0, 1_072.0]);
        line(&mut d, "0", [1_000.0, 892.0], [1_000.0, 1_108.0]);
        text(&mut d, "SA 2@180", 1_036.0, 890.0, 27.0);
        text(&mut d, "MH: 22", 1_036.0, 850.0, 27.0);
        // A single head at (3000, 1000).
        head(&mut d, [3_000.0, 1_000.0]);
        text(&mut d, "SA", 3_036.0, 960.0, 27.0);
        // The table's sample symbol and label.
        head(&mut d, [5_000.0, 5_000.0]);
        text(&mut d, "SA 2@180", 5_036.0, 4_990.0, 27.0);
        let labels: BTreeMap<String, usize> = [("SA 2@180".to_string(), 2), ("SA".to_string(), 1)].into_iter().collect();
        let table = |p: [f64; 2]| p[0] > 4_500.0 && p[1] > 4_500.0;
        let got = photometric_poles(&d, [0.0, 0.0, 6_000.0, 6_000.0], &labels, 12.0, &table);
        let poles: Vec<(&str, [i64; 2], usize)> =
            got.iter().map(|l| (l.mark.as_str(), [l.at[0].round() as i64, l.at[1].round() as i64], l.heads_drawn)).collect();
        assert_eq!(poles, [("SA 2@180", [1_000, 1_000], 2), ("SA", [3_000, 1_000], 1)], "{got:#?}");
    }
}
