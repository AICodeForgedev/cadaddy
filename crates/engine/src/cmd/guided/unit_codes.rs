//! Finish and accessory codes on the typical units' sheets (Q6850): the window sill a unit's
//! finish plan tags at each window (`X-001`), the backsplash its kitchenette elevation tags over
//! the counter between two dimensioned heights (`WP-001`). Engineers draw the typical once; every
//! room of its type gets the item, as the field builds it.
//!
//! A code is a short mark of the rules' shape (`unitcodes.json`: letters, a dash, digits). What it
//! is comes from the set: the words on its legend row on any architectural sheet (`WP - 001
//! BACKSPLASH @ GUESTROOM KITCHENETTES`), else a note on its own sheet naming one of the kinds
//! (`PROVIDE QUARTZ COUNTERTOP AT KITCHENETTE, WINDOW SILL, AND BATH VANITY`) for a code standing
//! where that kind goes (the build checks it: a sill's code at a window). A code no row or note
//! tells is counted and left.
//!
//! - **Plan codes** are laid into every room of their view's type the way the view goes into it
//!   ([`lay_into_typical_rooms`]): each room's point on its floor's plan (the build finds the
//!   window there by its own plan position, its level's stacking move taken off).
//! - **Elevation codes** go to every room of the type: the band the elevation's height dimensions
//!   give round the code (`2'-10"` then `1'-8"` up from its floor line: 34 to 54 in), and how wide
//!   the band's bottom line runs, measured at the view's printed scale.
//!
//! Kept in the building spec (`trades.unit_codes`) for the build (`bim.atoms.build` specialties)
//! to lay where the trade installs them.

use super::*;
use cadaddy_mepfix::key;

const RULES: &str = include_str!("../unitcodes.json");

/// Most codes kept, rooms per code, legend sheets looked at.
const MAX_CODES: usize = 400;
const MAX_ROOMS_PER_CODE: usize = 2_000;
const MAX_LEGEND_SHEETS: usize = 60;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct CodeRules {
    code: CodeShape,
    legend_reach_h: f64,
    note_lines_above: usize,
    pub(crate) kinds: Vec<KindRule>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodeShape {
    max_letters: usize,
    min_digits: usize,
    max_digits: usize,
    max_suffix_letters: usize,
}

/// One kind of item a code can be (rules data).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct KindRule {
    pub(crate) kind: String,
    /// Where it goes: `window`, `counter`.
    pub(crate) at: String,
    words: Vec<String>,
    /// The letters its codes are lettered with where no legend row tells them (`TH`).
    prefixes: Vec<String>,
    note_words: Vec<String>,
    material_words: Vec<String>,
    pub(crate) reach_in: f64,
    pub(crate) overhang_in: f64,
    pub(crate) thick_in: f64,
    pub(crate) min_depth_in: f64,
    pub(crate) band_in: Vec<f64>,
    /// The casework kinds a counter run is made of (a backsplash's).
    pub(crate) counter_kinds: Vec<String>,
    pub(crate) run_in: f64,
    pub(crate) item: String,
    pub(crate) basis: String,
}

/// The rules data (none when it can't be read: no code is read).
pub(crate) fn code_rules() -> CodeRules {
    serde_json::from_str(RULES).unwrap_or_default()
}

/// The code a text is, written plain (`WP - 001` → `WP-001`), if it is one by the rules' shape.
pub(crate) fn code_of(r: &CodeRules, text: &str) -> Option<String> {
    code_shape(r, text, r.code.min_digits)
}

/// A code of the rules' shape with fewer digits than a code has (`TH-1`): a finish code only where
/// the set tells what it is (its legend row, its letters a kind's).
fn short_code_of(r: &CodeRules, text: &str) -> Option<String> {
    code_shape(r, text, 1).filter(|_| code_of(r, text).is_none())
}

fn code_shape(r: &CodeRules, text: &str, min_digits: usize) -> Option<String> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).take(16).collect::<String>().to_ascii_uppercase();
    let (head, tail) = t.split_once('-')?;
    let letters = head.chars().count();
    if letters == 0 || letters > r.code.max_letters || !head.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let digits = tail.chars().take_while(char::is_ascii_digit).count();
    let suffix = tail.chars().skip(digits).count();
    let ok = digits >= min_digits.max(1)
        && digits <= r.code.max_digits
        && suffix <= r.code.max_suffix_letters
        && tail.chars().skip(digits).all(|c| c.is_ascii_alphabetic());
    ok.then_some(t)
}

/// The kind a code's letters say it is (`TH-001`: a threshold), where a kind's rules name them.
fn kind_by_letters<'a>(r: &'a CodeRules, code: &str) -> Option<&'a KindRule> {
    let head = code.split('-').next().unwrap_or_default();
    r.kinds.iter().find(|k| k.prefixes.iter().any(|p| p.trim().eq_ignore_ascii_case(head)))
}

/// Whether `text` (padded, upper case) says one of `words` whole.
fn says(text: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.trim().is_empty() && text.contains(&format!(" {} ", w.trim().to_ascii_uppercase())))
}

fn padded(t: &str) -> String {
    let words: Vec<String> =
        t.split(|c: char| !c.is_ascii_alphanumeric() && c != '/').filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    format!(" {} ", words.join(" "))
}

/// A code's meaning as a legend row prints it, from one sheet's texts into `out`: the words
/// level with the code to its right; the row with the most words where it is printed on several
/// sheets, with its sheet.
fn legend_rows(texts: &[cadaddy_mepfix::sheet_facts::TextItem], sheet: &str, r: &CodeRules, out: &mut BTreeMap<String, (String, String)>) {
    let reach = if r.legend_reach_h > 0.0 { r.legend_reach_h } else { 80.0 };
    for t in texts.iter().filter(|t| t.rotation.abs() < 0.05).take(50_000) {
        let (code, short) = match (code_of(r, &t.value), short_code_of(r, &t.value)) {
            (Some(c), _) => (c, false),
            (None, Some(c)) => (c, true),
            _ => continue,
        };
        let h = t.height.max(1e-9);
        let mut row: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
            .iter()
            .filter(|o| o.rotation.abs() < 0.05 && (o.at.y - t.at.y).abs() <= 0.6 * h && o.at.x > t.at.x + 0.5 * h && o.at.x - t.at.x <= reach * h)
            .filter(|o| code_of(r, &o.value).is_none() && short_code_of(r, &o.value).is_none())
            .collect();
        row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        let words: String = row.iter().map(|o| o.value.trim()).collect::<Vec<_>>().join(" ");
        let n = words.split_whitespace().filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).count();
        // (a short code's row only where it names a kind: `P-3 WATER CLOSET` is a fixture's tag)
        if n < 2 || (short && kind_by_words(r, &words).is_none()) {
            continue;
        }
        let better = out.get(&code).is_none_or(|(w, _)| w.split_whitespace().count() < words.split_whitespace().count());
        if better {
            out.insert(code, (words.chars().take(240).collect(), sheet.to_string()));
        }
    }
}

/// The notes of a sheet naming a kind (`WINDOW SILL`): the note's line and the lines over it
/// (a note wraps), with the material its words name. By kind.
fn sheet_notes(texts: &[cadaddy_mepfix::sheet_facts::TextItem], r: &CodeRules) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    for t in texts.iter().filter(|t| t.rotation.abs() < 0.05).take(50_000) {
        let p = padded(&t.value);
        for k in r.kinds.iter().filter(|k| says(&p, &k.note_words)) {
            if out.contains_key(&k.kind) {
                continue;
            }
            let h = t.height.max(1e-9);
            let mut lines: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                .iter()
                .filter(|o| (o.at.x - t.at.x).abs() <= 2.0 * h && o.at.y > t.at.y && o.at.y - t.at.y <= (r.note_lines_above as f64 + 0.5) * 2.0 * h)
                .collect();
            lines.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            let note: String = lines.iter().map(|o| o.value.trim()).chain(std::iter::once(t.value.trim())).collect::<Vec<_>>().join(" ");
            let np = padded(&note);
            let material = k.material_words.iter().find(|w| np.contains(&format!(" {} ", w.to_ascii_uppercase()))).cloned().unwrap_or_default();
            out.insert(k.kind.clone(), (note.chars().take(240).collect(), material));
        }
    }
    out
}

/// Whether a sheet is the architect's or the interior designer's: where finish codes, their
/// legends and the typical units' finish plans and elevations are printed.
fn architects(sh: &super::printmep::SheetRef) -> bool {
    matches!(sh.discipline.to_ascii_uppercase().as_str(), "A" | "I" | "ID")
}

/// The kind a code is by its legend row's words, if one.
fn kind_by_words<'a>(r: &'a CodeRules, meaning: &str) -> Option<&'a KindRule> {
    let p = padded(meaning);
    r.kinds.iter().find(|k| says(&p, &k.words))
}

/// The plan and elevation codes of the typical units' sheets, into the building spec
/// (`trades.unit_codes`). The report.
pub(super) fn unit_codes_step(s: &mut Session, job: &GuidedJob) -> crate::Result<Value> {
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(json!({"skipped": "no building model yet"})) };
    let r = code_rules();
    if r.kinds.is_empty() {
        return Ok(json!({"skipped": "no code rules"}));
    }
    let (plan, elevation, unread) = {
        let d = s.doc()?;
        read_codes(d, job, &r)
    };
    let mut trades = if sp.trades.is_object() { sp.trades.clone() } else { json!({}) };
    trades["unit_codes"] = json!({"plan": plan, "elevation": elevation});
    sp.trades = trades;
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let rooms: usize = plan.iter().filter_map(|c| c["rooms"].as_array()).map(Vec::len).sum();
    progress_line(&format!(
        "  typical units' finish codes: {} plan codes laid into {rooms} rooms, {} elevation codes, {} codes no legend or note tells ({:.1} s)",
        plan.len(),
        elevation.len(),
        unread.len(),
        t.elapsed().as_secs_f64()
    ));
    Ok(json!({"plan_codes": plan.len(), "rooms": rooms, "elevation_codes": elevation.len(), "unread": unread.iter().take(40).collect::<Vec<_>>()}))
}

/// The codes (`plan`, `elevation`) and the codes nothing tells.
pub(super) fn read_codes(d: &cadaddy_doc::Drawing, job: &GuidedJob, r: &CodeRules) -> (Vec<Value>, Vec<Value>, BTreeSet<String>) {
    let mut plan: Vec<Value> = Vec::new();
    let mut elevation: Vec<Value> = Vec::new();
    let mut unread: BTreeSet<String> = BTreeSet::new();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return (plan, elevation, unread);
    }
    let k_in = super::perceive::units_per_inch(d);
    // One look at each sheet (cutting a sheet out of a whole set's drawing is the cost): its
    // legend rows (an architectural sheet's), and on a typical unit's sheet its notes naming a
    // kind and its elevations' codes.
    let mut legends: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut notes: BTreeMap<String, BTreeMap<String, (String, String)>> = BTreeMap::new();
    let mut found: Vec<ElevationCode> = Vec::new();
    // The typical plan views of the sheets with such a note: (sheet, title, type).
    let mut typed_views: Vec<(String, String, BTreeSet<String>)> = Vec::new();
    for sh in job_sheet_refs(job).iter().filter(|s| s.view.is_none() && architects(s)).take(MAX_LEGEND_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
        legend_rows(&texts, &sh.number, r, &mut legends);
        let (views, _) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        let elevations = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .any(|v| v.title.to_ascii_uppercase().contains(" WALL") && view_room_type(&v.title, &types, &vocabulary).is_some());
        if views.is_empty() && !elevations {
            continue;
        }
        let n = sheet_notes(&texts, r);
        if !n.is_empty() {
            for (title, _, words) in &views {
                if !typed_views.iter().any(|(s, _, w)| s == &sh.number && w == words) {
                    typed_views.push((sh.number.clone(), title.clone(), words.clone()));
                }
            }
            notes.insert(sh.number.clone(), n);
        }
        if elevations {
            found.extend(elevation_codes(&sub, sh, &texts, r, &types, &vocabulary, k_in));
        }
    }
    // What a code is: its legend row's kind, else its sheet's note's (checked where it stands by
    // the build), with the words that tell it.
    let kind_of = |code: &str, sheet: &str| -> Option<(&KindRule, String, String, String)> {
        if let Some((words, from)) = legends.get(code)
            && let Some(k) = kind_by_words(r, words)
        {
            let p = padded(words);
            let material = k.material_words.iter().find(|w| p.contains(&format!(" {} ", w.to_ascii_uppercase()))).cloned().unwrap_or_default();
            return Some((k, format!("{from} legend: {code} {words}"), material, "legend".into()));
        }
        // Its letters (`TH`), where no legend row tells it: the product undefined.
        if let Some(k) = kind_by_letters(r, code) {
            return Some((
                k,
                format!("{sheet}: {code}, lettered as a {}'s code (no legend row tells its product)", k.item),
                String::new(),
                "letters".into(),
            ));
        }
        // (A note tells only a kind whose place the build can check the code against: a sill's
        // window.)
        let n = notes.get(sheet)?;
        let (k, (note, material)) = r.kinds.iter().filter(|k| k.at == "window").find_map(|k| n.get(&k.kind).map(|v| (k, v)))?;
        let meaning = legends.get(code).map(|(w, f)| format!("; {f} legend: {code} {w}")).unwrap_or_default();
        Some((k, format!("{sheet} note: {note}{meaning}"), material.clone(), "note".into()))
    };
    // Plan codes, laid into their rooms.
    // (A code repeated on a sheet is often a symbol block's tag: its tags are read too.)
    let has = |_: &[cadaddy_mepfix::sheet_facts::TextItem]| true;
    // The kind a code is by its legend row, else its letters (a door's code follows its leader).
    let told = |code: &str| legends.get(code).and_then(|(words, _)| kind_by_words(r, words)).or_else(|| kind_by_letters(r, code));
    let marks = |sub: &cadaddy_doc::Drawing, _: &[cadaddy_mepfix::sheet_facts::TextItem]| -> Vec<ViewMark<String>> {
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(sub);
        let codes: Vec<(&cadaddy_mepfix::sheet_facts::TextItem, String)> = texts
            .iter()
            .filter_map(|t| {
                let code = code_of(r, &t.value).or_else(|| short_code_of(r, &t.value).filter(|c| told(c).is_some()))?;
                Some((t, code))
            })
            .take(MAX_CODES * 4)
            .collect();
        // A code of something in a door's opening is set off it on a leader (its tip in the
        // opening): the sheet's leaders, only where such a code is printed.
        let at_door = |c: &str| told(c).is_some_and(|k| k.at == "door");
        // (a PDF import's symbol block drawn from its first copy holds that copy's leader)
        let leaders = codes.iter().any(|(_, c)| at_door(c)).then(|| {
            let h = codes.iter().map(|(t, _)| t.height).filter(|h| h.is_finite() && *h > 0.0).fold(f64::INFINITY, f64::min);
            let lettering: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().collect();
            let drawn = super::labelspot::drawn_copies(sub);
            let mut pieces: Vec<cadaddy_doc::EntityKind> = Vec::new();
            for e in sub.model.iter() {
                super::labelspot::leader_pieces(sub, e, &drawn, &mut pieces);
            }
            super::labelspot::Leaders::of(pieces.iter(), if h.is_finite() { 4.0 * h } else { 1.0 }).with_lettering(&lettering)
        });
        codes
            .into_iter()
            .map(|(t, code)| {
                // The code's middle (a mark points from where it is printed), else its leader's tip.
                // A door's code set off where its view ends (by the wall its door is in) is that
                // view's by where it starts.
                let w = NOTE_CHAR_W * t.height * code.chars().count() as f64 * 0.5;
                let mid = t.at + cadaddy_geom::Vec2::from_angle(t.rotation) * w;
                if !at_door(&code) {
                    return ViewMark { view_at: mid, at: mid, what: code };
                }
                match leaders.as_ref().and_then(|l| l.leader_end(t, &[])) {
                    Some(tip) => ViewMark { view_at: tip, at: tip, what: code },
                    None => ViewMark { view_at: t.at, at: mid, what: code },
                }
            })
            .collect()
    };
    let mut groups: BTreeMap<(String, String, String), Vec<Value>> = BTreeMap::new();
    let mut type_of: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();
    lay_into_typical_rooms_of(
        d,
        job,
        &|sh| architects(sh),
        0.0,
        &has,
        &marks,
        &mut |m: &ViewMark<String>, sheet: &str, title: &str, ri: usize, room: &JobRoom, q| {
            let (name, level, _, number) = room;
            let key = (sheet.to_string(), title.to_string(), m.what.clone());
            let list = groups.entry(key.clone()).or_default();
            if list.len() >= MAX_ROOMS_PER_CODE {
                return;
            }
            list.push(json!({
                key::ROOM: stamped_room(name, number, ri),
                key::LEVEL: level,
                "plan_at": [(q.x * 100.0).round() / 100.0, (q.y * 100.0).round() / 100.0],
            }));
            type_of.entry(key).or_insert_with(|| type_words(name, None));
        },
    );
    for ((sheet, view, code), at_rooms) in groups {
        if plan.len() >= MAX_CODES {
            break;
        }
        let Some((k, said, material, by)) = kind_of(&code, &sheet) else {
            unread.insert(code);
            continue;
        };
        let words = type_of.get(&(sheet.clone(), view.clone(), code.clone())).cloned().unwrap_or_default();
        let type_rooms: Vec<Value> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (n, _, _, _))| type_words(n, None) == words)
            .take(MAX_ROOMS_PER_CODE)
            .map(|(ri, (name, level, _, number))| json!({key::ROOM: stamped_room(name, number, ri), key::LEVEL: level}))
            .collect();
        plan.push(json!({
            "code": code, key::KIND: k.kind, "at": k.at, "by": by, "said": said, "material": material,
            "sheet": sheet, "view": view, "rooms": at_rooms, "type_rooms": type_rooms,
        }));
    }
    // A kind a typical sheet's note calls for where it goes (a window sill at each window) is
    // its type's rooms' even where no code stands by it: one entry a type, its code none.
    for (sheet, view, words) in &typed_views {
        let Some(n) = notes.get(sheet) else { continue };
        let type_rooms: Vec<Value> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (nm, _, _, _))| type_words(nm, None) == *words)
            .take(MAX_ROOMS_PER_CODE)
            .map(|(ri, (name, level, _, number))| json!({key::ROOM: stamped_room(name, number, ri), key::LEVEL: level}))
            .collect();
        for k in r.kinds.iter().filter(|k| k.at == "window") {
            let Some((note, material)) = n.get(&k.kind) else { continue };
            if type_rooms.is_empty() || plan.len() >= MAX_CODES {
                continue;
            }
            plan.push(json!({
                "code": "", key::KIND: k.kind, "at": k.at, "by": "note", "said": format!("{sheet} note: {note}"), "material": material,
                "sheet": sheet, "view": view, "rooms": [], "type_rooms": type_rooms,
            }));
        }
    }
    // Elevation codes, with their band.
    for e in found {
        if elevation.len() >= MAX_CODES {
            break;
        }
        let Some((k, said, material, by)) = kind_of(&e.code, &e.sheet) else {
            unread.insert(e.code.clone());
            continue;
        };
        // An elevation's item is one where it stands up the wall: a sill's or a threshold's code
        // on an elevation is its plan's.
        if matches!(k.at.as_str(), "window" | "door") {
            continue;
        }
        let type_rooms: Vec<Value> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (n, _, _, _))| type_words(n, None) == e.words)
            .take(MAX_ROOMS_PER_CODE)
            .map(|(ri, (name, level, _, number))| json!({key::ROOM: stamped_room(name, number, ri), key::LEVEL: level}))
            .collect();
        if type_rooms.is_empty() {
            continue;
        }
        // Once per type and code (an elevation drawn twice, for another floor, is the same item).
        if elevation.iter().any(|x| x["code"] == json!(e.code) && x["type_rooms"] == json!(type_rooms)) {
            continue;
        }
        elevation.push(json!({
            "code": e.code, key::KIND: k.kind, "at": k.at, "by": by, "said": said, "material": material,
            "sheet": e.sheet, "view": e.title, "band_in": e.band.map(|b| json!([b.0, b.1])), "band_by": e.band_by,
            "width_in": e.width_in, "type_rooms": type_rooms,
        }));
    }
    (plan, elevation, unread)
}

/// A code on a typical room's interior elevation: its type's words, its sheet and view, the band
/// of the wall it stands in (inches over the floor: low, high) as the view's height dimensions give
/// it, and how wide that band's bottom line runs (inches).
pub(super) struct ElevationCode {
    pub code: String,
    pub words: BTreeSet<String>,
    pub sheet: String,
    pub title: String,
    pub band: Option<(f64, f64)>,
    pub band_by: String,
    pub width_in: Option<f64>,
}

/// The codes of the typical rooms' interior elevations (views titled with a wall of a type: `SINGLE
/// QUEEN - ENTRY WALL`), each measured over its view's floor line (the middle of its F.F. level
/// marker) at the view's printed scale: its height dimensions (lengths printed upright, up the
/// side of the view) stacked from the floor, the one whose band holds the code's middle; the band's
/// bottom line's run along the wall.
/// One sheet's (`sub`, cut out of the set's drawing, with its texts and tags); `k_in` the
/// drawing's units an inch.
#[allow(clippy::too_many_arguments)]
pub(super) fn elevation_codes(
    sub: &cadaddy_doc::Drawing,
    sh: &super::printmep::SheetRef,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    r: &CodeRules,
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
    k_in: f64,
) -> Vec<ElevationCode> {
    let mut out = Vec::new();
    let upf = 12.0 * k_in;
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    if !texts.iter().any(|t| floor_marker(&t.value)) || !texts.iter().any(|t| code_of(r, &t.value).is_some()) {
        return out;
    }
    let views = cadaddy_mepfix::sheet_facts::view_titles(sub, texts);
    let elevations: Vec<&cadaddy_mepfix::sheet_facts::ViewTitle> = views
        .iter()
        .filter(|v| {
            let up = v.title.to_ascii_uppercase();
            (up.contains(" WALL") || up.contains("ELEVATION"))
                && !up.contains("RCP")
                && v.region.is_some()
                && view_room_type(&v.title, types, vocabulary).is_some()
        })
        .collect();
    if elevations.is_empty() {
        return out;
    }
    let sheet_scale = sheet_plan_scale(sh, &views, types, vocabulary);
    let rounds = cadaddy_mepfix::sheet_reader::round_shapes(sub);
    // Its level lines (a band's bottom: a countertop's edge).
    let mut flat: Vec<(f64, f64, f64)> = Vec::new();
    for e in sub.model.iter().take(MAX_ELEVATION_OBJECTS) {
        let mut seg = |a: cadaddy_geom::Vec2, b: cadaddy_geom::Vec2| {
            if (a.y - b.y).abs() <= 1e-6 * (1.0 + a.y.abs()) + 1e-6 && (a.x - b.x).abs() > 0.0 {
                flat.push((a.x.min(b.x), a.x.max(b.x), a.y));
            }
        };
        match &e.kind {
            cadaddy_doc::EntityKind::Line(l) => seg(cadaddy_geom::Vec2::new(l.a.x, l.a.y), cadaddy_geom::Vec2::new(l.b.x, l.b.y)),
            cadaddy_doc::EntityKind::LwPolyline(pl) => {
                let pts: Vec<cadaddy_geom::Vec2> = pl.vertices.iter().take(64).map(|v| cadaddy_geom::Vec2::new(v.p.x, v.p.y)).collect();
                for w in pts.windows(2) {
                    if let [a, b] = w {
                        seg(*a, *b);
                    }
                }
            }
            _ => {}
        }
    }
    for v in elevations {
        let Some(reg) = v.region else { continue };
        let factor = match (sheet_scale, view_scale(v)) {
            (Some(a), Some(b)) => a / b,
            _ => 1.0,
        };
        if !(factor.is_finite() && factor > 0.0) {
            continue;
        }
        let m = ELEVATION_MARKER_FT * upf;
        let around = [reg[0] - m, reg[1] - m, reg[2] + m, reg[3] + m];
        let floor = texts.iter().filter(|t| inside(&around, t.at) && floor_marker(&t.value)).find_map(|t| {
            rounds
                .iter()
                .map(|(c, _)| cadaddy_geom::Vec2::new(c[0], c[1]))
                .filter(|c| c.dist(t.at) <= ELEVATION_MARKER_TEXTS * t.height)
                .min_by(|a, b| a.dist(t.at).total_cmp(&b.dist(t.at)))
                .map(|c| c.y)
        });
        let Some(floor) = floor else { continue };
        let inch = k_in / factor;
        if !(inch.is_finite() && inch > 0.0) {
            continue;
        }
        // Its height dimensions: lengths printed upright in or by the view, in columns.
        let mut dims: Vec<(f64, f64, f64)> = texts
            .iter()
            .filter(|t| inside(&around, t.at) && (t.rotation.abs() - std::f64::consts::FRAC_PI_2).abs() < 0.05)
            .filter_map(|t| {
                let ft = cadaddy_mepfix::heights::parse_feet_inches(&t.value)?;
                (ft > 0.0 && ft < 20.0).then_some((t.at.x, t.at.y, ft * 12.0))
            })
            .collect();
        dims.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut columns: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut last_x = f64::NEG_INFINITY;
        for (x, y, len) in dims {
            if (x - last_x).abs() > 2.0 * inch || columns.is_empty() {
                columns.push(Vec::new());
            }
            last_x = x;
            if let Some(c) = columns.last_mut() {
                c.push((y, len));
            }
        }
        for c in &mut columns {
            c.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let Some(words) = view_room_type(&v.title, types, vocabulary) else { continue };
        // Its codes: in the view, or just past its linework (a leader's tag).
        let near = [reg[0] - m / 3.0, reg[1] - m / 3.0, reg[2] + m / 3.0, reg[3] + m / 3.0];
        for t in texts.iter().filter(|t| inside(&near, t.at)) {
            let Some(code) = code_of(r, &t.value) else { continue };
            let aff = (t.at.y + t.height / 2.0 - floor) / inch;
            // The band of a column's stack, from the floor up, that holds the code.
            // (The narrowest of the columns' bands that holds it: an overall height beside a
            // chain of parts is no band of its own.)
            let band = columns
                .iter()
                .filter_map(|c| {
                    let mut lo = 0.0;
                    for (_, len) in c {
                        let hi = lo + len;
                        if aff >= lo && aff <= hi {
                            return Some((lo, hi));
                        }
                        lo = hi;
                    }
                    None
                })
                .min_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
            let (band, band_by) = match band {
                Some(b) => (Some(b), format!("{} {}: the height dimensions {:.0} to {:.0} in over its floor line", sh.number, v.title, b.0, b.1)),
                None => (None, String::new()),
            };
            // The band's bottom line under the code: its run along the wall.
            let width_in = band.and_then(|(lo, _)| {
                let y = floor + lo * inch;
                flat.iter()
                    .filter(|(x0, x1, fy)| {
                        (fy - y).abs() <= 1.0 * inch
                            && *x0 <= t.at.x + 24.0 * inch
                            && *x1 >= t.at.x - 24.0 * inch
                            && inside(&around, cadaddy_geom::Vec2::new(*x0, *fy))
                    })
                    .map(|(x0, x1, _)| (x1 - x0) / inch)
                    .filter(|w| *w >= 12.0 && *w <= 240.0)
                    .max_by(f64::total_cmp)
                    .map(|w| w.round())
            });
            out.push(ElevationCode { code, words: words.clone(), sheet: sh.number.clone(), title: v.title.clone(), band, band_by, width_in });
        }
    }
    out
}
