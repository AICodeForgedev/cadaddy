//! Devices stage: the device census, sheet by sheet: each sheet's symbols by its legends, schedules and trade (census_sheet and its parts).

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// What the device census reads off the drawing before it goes sheet by sheet (Q6212): the
/// sheets' texts, objects and symbols, the legends and schedules, the job's learned and
/// refused marks, and the tests it asks of a sheet or a mark.
#[derive(Clone, Copy)]
pub(super) struct Census<'a> {
    job: &'a GuidedJob,
    d: &'a cadaddy_doc::Drawing,
    spans: &'a [SheetSpan],
    texts: &'a [Vec<cadaddy_mepfix::sheet_facts::TextItem>],
    text_handles: &'a [Vec<u64>],
    objects: &'a [Vec<&'a std::sync::Arc<cadaddy_doc::Entity>>],
    spelled: &'a [super::spelled::Spelled],
    sheet_numbers: &'a BTreeSet<String>,
    legends: &'a [cadaddy_mepfix::device_types::Legend],
    none: &'a cadaddy_mepfix::device_types::Legend,
    site: &'a [bool],
    keyed: &'a [BTreeMap<String, (String, bool)>],
    every_legend: &'a cadaddy_mepfix::device_types::Legend,
    every_row: &'a BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>,
    trade_legends: &'a BTreeMap<String, (cadaddy_mepfix::device_types::Legend, BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>)>,
    k_in: f64,
    learned: &'a BTreeSet<String>,
    learned_electrical: &'a BTreeSet<String>,
    fire_alarm: &'a BTreeSet<String>,
    lighting_plans: &'a BTreeSet<String>,
    refused: &'a BTreeSet<&'a str>,
    ceiling_plans: &'a BTreeSet<&'a str>,
    glyphs: &'a [super::unitmarks::Template],
    bubbles: &'a [([f64; 2], f64, String, String)],
    building_at: &'a dyn Fn(&str, [f64; 2]) -> bool,
    trade_of: &'a dyn Fn(&str) -> String,
    luminaire_mark: &'a dyn Fn(&str) -> bool,
    luminaire_of: &'a dyn Fn(&str) -> (String, String),
    electrical: &'a dyn Fn(&str) -> bool,
    off_views: &'a dyn Fn(&str, cadaddy_geom::Vec2) -> bool,
    device_trade: &'a dyn Fn(&str) -> bool,
    scheduled_type: &'a dyn Fn(&str) -> bool,
    circuit_tag: &'a dyn Fn(&str) -> bool,
    circuit_like: &'a dyn Fn(&str) -> bool,
}

/// A symbol the census reads: its tag, where, its handle and its label's place and height.
pub(super) type CensusSymbol = (String, cadaddy_geom::Vec2, cadaddy_doc::Handle, Option<(cadaddy_geom::Vec2, f64)>);

/// Sort the drawing's device symbols sheet by sheet: each sheet's legends and schedules say
/// which symbols are samples; all of them together say which tags are device types.
pub(super) fn device_census(
    s: &Session,
    job: &GuidedJob,
    bubbles: &[([f64; 2], f64, String, String)],
    unloaded: &[(String, cadaddy_mepfix::device_types::Legend)],
) -> DeviceCensus {
    use cadaddy_mepfix::device_types::Legend;
    let mut c = DeviceCensus::default();
    let Ok(d) = s.doc() else { return c };
    let Some(store) = d.space(&s.space()) else { return c };
    // A sheet of no level is no floor's, but an enlarged view on it the sheet map gave a level is
    // that floor's (Q6700).
    let enlarged_levels = EnlargedLevels::of(job);
    let building_at = |sheet: &str, at: [f64; 2]| {
        job.level_at(at).is_none_or(|r| super::printmep::building_level(&r.level)) || enlarged_levels.at(sheet, at).is_some()
    };
    let (spans, groups, texts, text_handles, objects, symbols, spelled, on_shape, on_leader) = census_sheets_read(job, d, store);
    let (sheet_numbers, legends, site, keyed, unloaded) = census_legends(job, &mut c, &spans, &texts, &symbols, &objects, groups, unloaded);
    let unloaded = unloaded.as_slice();
    c.legend_types = legends.iter().flat_map(|l| l.types.iter().cloned()).collect();
    // The legends that speak for a sheet besides its own: on an electrical sheet every device
    // legend of the set (its legend sheet, the reflected ceiling plans' fixture legends); on
    // another trade's sheet that trade's (a mechanical plan's marks are the mechanical legend's,
    // a grid bubble's `C` no lighting schedule's); a general sheet (life safety, a cover) its own.
    let sheet_of = |g: usize| spans.get(g).map_or_else(String::new, |sp| sp.sheet.clone());
    let trade_of = |sheet: &str| {
        let number = sheet.split('/').next().unwrap_or(sheet);
        job.sheet_regions.iter().find(|r| r.number.eq_ignore_ascii_case(number)).map_or_else(
            || number.trim().chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase(),
            |r| r.discipline.to_ascii_uppercase(),
        )
    };
    let (mut every_legend, mut every_row, trade_legends) = census_trade_legends(job, &mut c, &spans, &legends, unloaded, &sheet_of, &trade_of);
    // The luminaire types the set's own fixture schedules and legends list (rows that say
    // luminaire, on an electrical sheet or in a luminaire schedule wherever printed), besides the
    // submittals': a type with no cut sheet among them (one the casework or millwork maker
    // supplies) is still a luminaire's mark, its row the source (Q6354). A row whose words name a
    // lighting kind closer (an exit sign, an emergency twin-head) is a luminaire's too: it is in
    // the count, unswitched (Q6906).
    let scheduled_luminaires: BTreeMap<String, String> = every_row
        .iter()
        .filter(|(k, _)| !k.trim().is_empty() && !k.chars().any(|ch| ch.is_ascii_lowercase()))
        .filter(|(_, (sh, row))| {
            let table = row.table.to_ascii_uppercase();
            (trade_of(sh) == "E" || cadaddy_mepfix::wordrules::words("schedules.luminaire_table_words").iter().any(|w| table.contains(w)))
                && matches!(row_kind(row, false), Some((_, "IfcLightFixture")))
        })
        .map(|(k, (sh, row))| (k.trim().to_ascii_uppercase(), format!("{sh} {}: {} {}", row.table, k.trim(), row.description).trim().to_string()))
        .collect();
    // A luminaire's mark (the submittals' or the schedules'), and what it is: its kind and the
    // document that says so.
    // (A mark printed in quotes or brackets is the mark inside them, Q6745.)
    let luminaire_mark = |m: &str| {
        let m = cadaddy_walk3d::marks::bare_mark(m);
        !m.chars().any(|ch| ch.is_ascii_lowercase())
            && (job.luminaire_types.iter().chain(&job.wall_luminaire_types).any(|l| cadaddy_walk3d::marks::bare_mark(l).eq_ignore_ascii_case(m))
                || scheduled_luminaires.contains_key(&m.to_ascii_uppercase()))
    };
    let luminaire_of = |m: &str| -> (String, String) {
        let m = cadaddy_walk3d::marks::bare_mark(m);
        let listed = |types: &[String]| types.iter().any(|l| cadaddy_walk3d::marks::bare_mark(l).eq_ignore_ascii_case(m));
        let row = scheduled_luminaires.get(&m.to_ascii_uppercase()).cloned().unwrap_or_default();
        if listed(&job.wall_luminaire_types) { ("wall luminaire".into(), row) } else { ("luminaire".into(), row) }
    };
    let k_in = super::perceive::units_per_inch(d);
    let (learned, learned_electrical, fire_alarm, lighting_plans, photometric_plans) = census_sheet_sets(job);
    let electrical = |sheet: &str| {
        let number = sheet.split('/').next().unwrap_or(sheet);
        job.sheet_regions
            .iter()
            .find(|r| r.number.eq_ignore_ascii_case(number))
            .map_or_else(|| number.trim().to_ascii_uppercase().starts_with('E'), |r| r.discipline.eq_ignore_ascii_case("E"))
    };
    // Where a sheet's views are (Q6797): a mark in its title block, or off its drawing area (a
    // seal, a stamp, the border), is none. A sheet whose frame wasn't found keeps every mark.
    let off_views = |sheet: &str, at: cadaddy_geom::Vec2| {
        let number = sheet.split('/').next().unwrap_or(sheet);
        let mut framed =
            job.sheet_regions.iter().filter(|r| r.number.eq_ignore_ascii_case(number) && (r.area.is_some() || r.title_block.is_some())).peekable();
        framed.peek().is_some() && framed.all(|r| !r.in_area([at.x, at.y]) || r.title_block.is_some_and(|b| in_rect(&b, [at.x, at.y])))
    };
    // Tags an answer said are not devices.
    let refused: BTreeSet<&str> = job.rules.iter().filter(|r| r.value == "not_device").filter_map(|r| r.key.strip_prefix("tag:")).collect();
    let none = Legend::default();
    // A reflected ceiling plan is loaded for its ceiling heights: its fixtures are the electrical
    // plans' (counted there), and it isn't registered onto the plans.
    let ceiling_plans: BTreeSet<&str> = job.sheet_regions.iter().filter(|r| r.kind == "rcp").map(|r| r.number.as_str()).collect();
    // The symbols of unlisted tags, by handle: stray lettering or a question, by their count.
    let mut unlisted: Vec<(u64, String)> = Vec::new();
    // A trade's devices are on its own sheets: another trade's (architectural, civil, landscape,
    // structural) letters wall types and keys with the same marks, unless the sheet has a legend
    // of devices of its own.
    let device_trade = |sheet: &str| {
        let number = sheet.split('/').next().unwrap_or(sheet);
        job.sheet_regions.iter().find(|r| r.number.eq_ignore_ascii_case(number)).is_none_or(|r| {
            let d = r.discipline.trim().to_ascii_uppercase();
            d.is_empty() || cadaddy_mepfix::wordrules::words("sheets.device_disciplines").contains(&d.as_str())
        })
    };
    // The legends' drawings (Q6719): a circuit label by a symbol makes a receptacle only where the
    // symbol could be the legend's receptacle, never by an exhaust fan's or a range's drawing.
    let glyphs: Vec<super::unitmarks::Template> = {
        let mut out = Vec::new();
        let mut rule = None;
        for g in 0..groups {
            let (Some(t), Some(o)) = (texts.get(g), objects.get(g)) else { continue };
            let sheet = sheet_of(g);
            page_templates(d, sheet.split('/').next().unwrap_or(&sheet), t, || o.iter().map(|e| &***e), &mut out, &mut rule);
        }
        out
    };
    let mut glyph_of: std::collections::HashMap<String, LabelledGlyph> = std::collections::HashMap::new();
    // Each sheet's circuit lettering height (its labels' median): the reach of a lighting control.
    let (mut electrical_drawn, mut electrical_listed) =
        census_numbered_items(job, &spans, &symbols, &texts, &electrical, &sheet_numbers, &mut every_legend, &mut every_row, &sheet_of);
    // A luminaire type the set schedules in a circuit's shape (`W7-5`: the fifth of the W7
    // family) is that luminaire's mark, not panel W7's circuit 5, unless the electrical sheets
    // letter that panel's other circuits (a circuit of that head that is no luminaire type).
    let panel_heads = circuit_heads(&electrical_listed, &luminaire_mark);
    let scheduled_type = |tag: &str| is_circuit_tag(tag) && luminaire_mark(tag) && !panel_heads.contains(&circuit_head(tag));
    let circuit_tag = |tag: &str| is_circuit_tag(tag) && !scheduled_type(tag);
    // Lettering that is a circuit label (`L2-8`, `Q-3,a`): a scheduled luminaire type in a
    // circuit's shape (`EM-2` over `L2-8`) is that luminaire's type mark, not a label (Q6885).
    let circuit_like = |v: &str| (circuit_text(v, &sheet_numbers) || is_circuit_tag(v)) && !scheduled_type(v.trim());
    let mut label_h: BTreeMap<String, f64> = BTreeMap::new();
    // Scheduled luminaire marks printed alone that no outline or leader ties to a drawing.
    let mut unlocated: Vec<super::readers::ReadDevice> = Vec::new();
    let cx = Census {
        job,
        d,
        spans: &spans,
        texts: &texts,
        text_handles: &text_handles,
        objects: &objects,
        spelled: &spelled,
        sheet_numbers: &sheet_numbers,
        legends: &legends,
        none: &none,
        site: &site,
        keyed: &keyed,
        every_legend: &every_legend,
        every_row: &every_row,
        trade_legends: &trade_legends,
        k_in,
        learned: &learned,
        learned_electrical: &learned_electrical,
        fire_alarm: &fire_alarm,
        lighting_plans: &lighting_plans,
        refused: &refused,
        ceiling_plans: &ceiling_plans,
        glyphs: &glyphs,
        bubbles,
        building_at: &building_at,
        trade_of: &trade_of,
        luminaire_mark: &luminaire_mark,
        luminaire_of: &luminaire_of,
        electrical: &electrical,
        off_views: &off_views,
        device_trade: &device_trade,
        scheduled_type: &scheduled_type,
        circuit_tag: &circuit_tag,
        circuit_like: &circuit_like,
    };
    for (g, syms) in symbols.iter().enumerate() {
        census_sheet(&cx, g, syms, &mut c, &mut glyph_of, &mut unlisted, &mut unlocated, &mut label_h, &mut electrical_drawn, &mut electrical_listed);
    }
    census_finish(job, &mut c, unlocated, unlisted, &label_h, &photometric_plans, &on_shape, &on_leader);
    c
}

/// Each sheet's texts, objects and symbols, grouped by the sheet whose import made them (anything
/// else one more group), with what each symbol's shape and leaders say (a step of [`device_census`]).
pub(super) fn census_sheets_read<'a>(
    job: &GuidedJob,
    d: &cadaddy_doc::Drawing,
    store: &'a cadaddy_doc::EntityStore,
) -> (
    Vec<SheetSpan>,
    usize,
    Vec<Vec<cadaddy_mepfix::sheet_facts::TextItem>>,
    Vec<Vec<u64>>,
    Vec<Vec<&'a std::sync::Arc<cadaddy_doc::Entity>>>,
    Vec<Vec<CensusSymbol>>,
    Vec<super::spelled::Spelled>,
    BTreeSet<u64>,
    BTreeMap<u64, Vec<cadaddy_geom::Vec2>>,
) {
    use cadaddy_mepfix::sheet_facts::{self, TextItem};
    // Group objects by the sheet whose import made them; anything else is one more group.
    let mut spans = job.sheet_spans.clone();
    spans.sort_by_key(|sp| sp.lo);
    let group_of = |h: u64| -> usize {
        let i = spans.partition_point(|sp| sp.lo <= h);
        match i.checked_sub(1).and_then(|k| spans.get(k).map(|sp| (k, sp))) {
            Some((k, sp)) if h < sp.hi => k,
            _ => spans.len(),
        }
    };
    let groups = spans.len() + 1;
    let mut texts: Vec<Vec<TextItem>> = vec![Vec::new(); groups];
    // Each text's handle (0: a symbol's tag put back among the texts).
    let mut text_handles: Vec<Vec<u64>> = vec![Vec::new(); groups];
    // Each sheet's objects, for its grid bubbles.
    let mut objects: Vec<Vec<&std::sync::Arc<cadaddy_doc::Entity>>> = vec![Vec::new(); groups];
    // Each symbol: its tag, where it is, its handle, and where its tag is printed (and how tall).
    type Symbol = CensusSymbol;
    let mut symbols: Vec<Vec<Symbol>> = vec![Vec::new(); groups];
    // A symbol block holding its lettering (and a leader to it) beside the symbol: the device is
    // where its shape is drawn, not at the block's insert point (Q6604).
    let mut shapes = super::symbolshape::BlockShapes::new(d);
    let mut on_shape: BTreeSet<u64> = BTreeSet::new();
    for e in store.iter() {
        let g = group_of(e.handle.0);
        if let Some(v) = objects.get_mut(g)
            && v.len() < MAX_SHEET_OBJECTS
        {
            v.push(e);
        }
        match &e.kind {
            cadaddy_doc::EntityKind::Insert(ins) if ins.block.starts_with("PDF-SYM-") => {
                let attr = ins.attribs.iter().find(|a| a.tag == "TAG");
                // (Its mark without the quotes or brackets it may be printed in, Q6745.)
                let tag = attr.map(|a| cadaddy_walk3d::marks::bare_mark(&a.text.value).to_string()).unwrap_or_default();
                // A tag at the origin is an import that didn't keep where it was printed.
                let tag_at = attr
                    .map(|a| (a.text.insert.xy(), a.text.height))
                    .filter(|(p, h)| p.x.is_finite() && p.y.is_finite() && (p.x != 0.0 || p.y != 0.0) && h.is_finite() && *h > 0.0);
                let at = match shapes.spot(ins) {
                    Some(p) => {
                        on_shape.insert(e.handle.0);
                        p
                    }
                    None => ins.insert.xy(),
                };
                if let Some(v) = symbols.get_mut(g) {
                    v.push((tag, at, e.handle, tag_at));
                }
            }
            // (not the OCR's readings kept for review: a lone letter misread off a hatch or a
            // corner is a person's to check, never a device's mark, Q6881)
            cadaddy_doc::EntityKind::Text(t) if !e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_REVIEW_LAYER) => {
                if let Some(v) = texts.get_mut(g)
                    && v.len() < MAX_SHEET_TEXTS
                    && t.height.is_finite()
                    && t.height > 0.0
                    && !t.value.trim().is_empty()
                {
                    v.push(TextItem { value: t.value.trim().to_string(), at: t.insert.xy(), height: t.height, rotation: t.rotation });
                    if let Some(hs) = text_handles.get_mut(g) {
                        hs.push(e.handle.0);
                    }
                }
            }
            _ => {}
        }
    }
    // A circuit, a switch's leg or a receptacle's designation the import took for a symbol's tag
    // ("A-2" by a stair's lines, the "e" by a sensor, the "GFCI" by a receptacle) is still printed
    // there: back among its sheet's texts, where it was printed.
    for (g, syms) in symbols.iter().enumerate() {
        for (tag, _, _, tag_at) in syms {
            if let (Some((at, h)), Some(v)) = (tag_at, texts.get_mut(g))
                && v.len() < MAX_SHEET_TEXTS
                && (sheet_facts::is_circuit_label(tag)
                    || super::readers::switch_designation(tag).is_some()
                    || !receptacle_designations(&[tag.as_str()]).is_empty())
            {
                v.push(TextItem { value: tag.clone(), at: *at, height: *h, rotation: 0.0 });
                if let Some(hs) = text_handles.get_mut(g) {
                    hs.push(0);
                }
            }
        }
    }
    // One text written several times at one point (the PDF's hidden text, its recovered text and
    // a device-layer copy) is one text; and lettering written one glyph per text (a seal's ring,
    // a spaced-out title) is no mark: its glyphs leave the texts marks are read from, and the
    // symbols the import made round them are none (Q6797).
    let mut spelled: Vec<super::spelled::Spelled> = Vec::with_capacity(groups);
    for g in 0..groups {
        let (Some(v), Some(hs)) = (texts.get_mut(g), text_handles.get_mut(g)) else {
            spelled.push(super::spelled::Spelled::default());
            continue;
        };
        let copies = super::spelled::later_copies(&v.iter().map(|t| (t.value.as_str(), t.at, t.height)).collect::<Vec<_>>());
        let glyphs: Vec<super::spelled::Glyph> = v
            .iter()
            .zip(&copies)
            .filter(|(_, c)| !**c)
            .map(|(t, _)| super::spelled::Glyph { value: t.value.clone(), at: t.at, height: t.height })
            .chain(
                symbols
                    .get(g)
                    .into_iter()
                    .flatten()
                    .filter_map(|(tag, _, _, tag_at)| tag_at.map(|(p, th)| super::spelled::Glyph { value: tag.clone(), at: p, height: th })),
            )
            .collect();
        let sp = super::spelled::Spelled::of(&glyphs);
        let keep: Vec<bool> = v.iter().zip(&copies).map(|(t, c)| !*c && sp.word_at(&t.value, t.at, t.height).is_none()).collect();
        if keep.iter().any(|k| !k) {
            let mut k = keep.iter();
            v.retain(|_| k.next().copied().unwrap_or(true));
            if hs.len() == keep.len() {
                let mut k = keep.iter();
                hs.retain(|_| k.next().copied().unwrap_or(true));
            }
        }
        spelled.push(sp);
    }
    // A tag set off its symbol on a leader names the symbol drawn at the leader's far end (Q6718):
    // its device goes on that symbol, not where the import made the block round the tag (the
    // tag's lettering and the leader's first piece). A tag with leaders to two symbols, or one
    // to two drawn alike back to back, names both: the second is a device of its own.
    let mut on_leader: BTreeMap<u64, Vec<cadaddy_geom::Vec2>> = BTreeMap::new();
    let drawn_g = std::cell::OnceCell::new();
    for (g, syms) in symbols.iter_mut().enumerate() {
        let mut heights: Vec<f64> =
            syms.iter().filter(|(t, _, _, _)| !t.is_empty()).filter_map(|(_, _, _, tag_at)| tag_at.map(|(_, th)| th)).collect();
        if heights.is_empty() {
            continue;
        }
        heights.sort_by(f64::total_cmp);
        let th = heights.get(heights.len() / 2).copied().unwrap_or(DEFAULT_MARK_HEIGHT);
        let page: Vec<&TextItem> = texts.get(g).into_iter().flatten().collect();
        let found = super::labelspot::LeaderSymbols::of(
            d,
            objects.get(g).into_iter().flatten().map(|e| e.as_ref()),
            drawn_g.get_or_init(|| super::labelspot::drawn_copies(d)),
            &page,
            th,
        );
        let before: Vec<(cadaddy_doc::Handle, cadaddy_geom::Vec2)> = syms.iter().map(|(_, at, h, _)| (*h, *at)).collect();
        for (tag, at, h, tag_at) in syms.iter_mut() {
            let Some((p, th)) = *tag_at else { continue };
            if tag.is_empty() {
                continue;
            }
            let label = TextItem { value: tag.clone(), at: p, height: th, rotation: 0.0 };
            // The lines printed with it (its circuit label under it): a leader may leave from them.
            let with: Vec<&TextItem> = page
                .iter()
                .copied()
                .filter(|u| {
                    let dy = p.y - u.at.y;
                    dy > 0.3 * th && dy <= MARK_OVER_LABEL_H * th && (u.at.x - p.x).abs() <= th
                })
                .collect();
            let spots = found.named(&label, &with, *h);
            let Some(first) = spots.first().copied() else { continue };
            let moved = first.dist(*at) > super::labelspot::LEADER_SNAP_H * th;
            // A second symbol is no other symbol block's own.
            let others: Vec<cadaddy_geom::Vec2> = spots
                .iter()
                .skip(1)
                .copied()
                .filter(|q| !before.iter().any(|(oh, o)| oh != h && o.dist(*q) <= super::labelspot::LEADER_SNAP_H * th))
                .collect();
            if !moved && others.is_empty() {
                continue;
            }
            if moved {
                *at = first;
                on_shape.remove(&h.0);
            }
            on_leader.insert(h.0, others);
        }
    }
    (spans, groups, texts, text_handles, objects, symbols, spelled, on_shape, on_leader)
}

/// Each sheet's legend read off its texts (with the plans' tags, the site sheets, the keyed
/// notes), the sheet numbers, and the legends of the sheets not loaded (a step of
/// [`device_census`]).
pub(super) fn census_legends(
    job: &GuidedJob,
    c: &mut DeviceCensus,
    spans: &[SheetSpan],
    texts: &[Vec<cadaddy_mepfix::sheet_facts::TextItem>],
    symbols: &[Vec<CensusSymbol>],
    objects: &[Vec<&std::sync::Arc<cadaddy_doc::Entity>>],
    groups: usize,
    unloaded: &[(String, cadaddy_mepfix::device_types::Legend)],
) -> (
    BTreeSet<String>,
    Vec<cadaddy_mepfix::device_types::Legend>,
    Vec<bool>,
    Vec<BTreeMap<String, (String, bool)>>,
    Vec<(String, cadaddy_mepfix::device_types::Legend)>,
) {
    use cadaddy_mepfix::device_types::{self, Legend};
    use cadaddy_mepfix::sheet_facts::{self, TextItem};
    // Sheet numbers: the set's, and each loaded sheet's own title block.
    let mut sheet_numbers = std::collections::BTreeSet::new();
    let listed = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array);
    for n in listed.into_iter().flatten().filter_map(|sh| sh.get("number").and_then(Value::as_str)) {
        sheet_numbers.extend(device_types::sheet_number_forms(n));
    }
    let mut legends = Vec::with_capacity(groups);
    for (g, t) in texts.iter().enumerate() {
        if let Some(id) = sheet_facts::identify_sheet(t) {
            sheet_numbers.extend(device_types::sheet_number_forms(&id.number));
        }
        // A title block's lettering (the designer's copyright line, the project's name) is no
        // legend's row (Q6683).
        let number = spans.get(g).map_or("", |sp| sp.sheet.split('/').next().unwrap_or(&sp.sheet)).trim();
        let blocks: Vec<[f64; 4]> =
            job.sheet_regions.iter().filter(|r| r.number.eq_ignore_ascii_case(number)).filter_map(|r| r.title_block).collect();
        let l = if blocks.is_empty() {
            device_types::read_legend(t)
        } else {
            let inside = |p: cadaddy_geom::Vec2, b: &[f64; 4]| {
                p.x >= b[0].min(b[2]) && p.x <= b[0].max(b[2]) && p.y >= b[1].min(b[3]) && p.y <= b[1].max(b[3])
            };
            let kept: Vec<TextItem> = t.iter().filter(|x| !blocks.iter().any(|b| inside(x.at, b))).cloned().collect();
            device_types::read_legend(&kept)
        };
        c.legend_tables += l.regions.len();
        c.legend_types.extend(l.types.iter().cloned());
        c.listed_marks.extend(l.types.iter().chain(l.rows.keys()).chain(l.marks.iter()).map(|t| t.trim().to_ascii_uppercase()));
        legends.push(l);
    }
    // A luminaire schedule read by its grid lists its types too, wherever it is printed (an
    // architectural floor plan's fixture schedule beside its door schedule), each type with its
    // schedule row: the plans' tags are matched against its marks before any is asked about (and
    // check which of its columns holds them).
    let plan_tags: BTreeSet<String> = symbols.iter().flatten().map(|(tag, ..)| tag.trim().to_ascii_uppercase()).filter(|t| !t.is_empty()).collect();
    for (g, l) in legends.iter_mut().enumerate() {
        let sheet = spans.get(g).map_or_else(String::new, |sp| sp.sheet.clone());
        let number = sheet.split('/').next().unwrap_or(&sheet).trim().to_string();
        let electrical = job.sheet_regions.iter().find(|r| r.number.eq_ignore_ascii_case(&number)).map_or_else(
            || cadaddy_mepfix::sheet_facts::discipline_of(&number).eq_ignore_ascii_case("E"),
            |r| r.discipline.eq_ignore_ascii_case("E"),
        );
        let segs = || {
            let mut out = Vec::new();
            for e in objects.get(g).into_iter().flatten() {
                if out.len() >= super::gridtable::MAX_SEGMENTS {
                    break;
                }
                super::gridtable::entity_segments(&e.kind, &mut out);
            }
            out
        };
        let sheet_texts: &[TextItem] = texts.get(g).map_or(&[][..], Vec::as_slice);
        for tb in luminaire_schedules(sheet_texts, segs, &number, electrical) {
            let schedule = schedule_legend(&tb, &plan_tags);
            if schedule.types.is_empty() {
                continue;
            }
            c.legend_tables += 1;
            c.legend_types.extend(schedule.types.iter().cloned());
            c.listed_marks.extend(schedule.types.iter().map(|t| t.trim().to_ascii_uppercase()));
            l.types.extend(schedule.types);
            l.regions.extend(schedule.regions);
            // The grid's row over a row the legend reader took from the same table.
            l.rows.extend(schedule.rows);
        }
    }
    // A legend row that keys a line (`S` SANITARY SEWER, `UGE` ... ELECTRIC LINE) lists no device
    // type, and a civil or landscape sheet's legend that lists no device (its line types, its
    // plants) speaks for no sheet: an electrical plan's `S` is no sewer (Q6596). What each
    // sheet's own legend keys instead, by mark: the row's words, and whether it keys a line.
    let site: Vec<bool> = (0..groups).map(|g| spans.get(g).is_some_and(|sp| site_sheet(job, &sp.sheet))).collect();
    let mut keyed: Vec<BTreeMap<String, (String, bool)>> = vec![BTreeMap::new(); groups];
    for (g, l) in legends.iter_mut().enumerate() {
        let site_only = site.get(g).copied().unwrap_or(false) && !device_legend(l);
        let keys: BTreeMap<String, (String, bool)> = l
            .rows
            .iter()
            .filter_map(|(k, r)| {
                let line = line_key_row(r);
                (line || site_only).then(|| (k.trim().to_ascii_uppercase(), (r.description.trim().to_string(), line)))
            })
            .collect();
        l.types.retain(|t| !keys.contains_key(&t.trim().to_ascii_uppercase()));
        l.rows.retain(|t, _| !keys.contains_key(&t.trim().to_ascii_uppercase()));
        if site_only {
            l.types.clear();
        }
        if let Some(k) = keyed.get_mut(g) {
            *k = keys;
        }
    }
    // A sheet of a trade that draws no devices (architectural, structural, general) letters its
    // doors, wall types, sections and details with the marks a device uses: its legends' rows
    // type no device mark, anywhere, unless the row names a device or its table a device trade
    // (Q6683). Their symbols are still samples.
    for (g, l) in legends.iter_mut().enumerate() {
        let sheet = spans.get(g).map_or("", |sp| sp.sheet.as_str());
        if !sheet.is_empty() && !draws_devices(&sheet_discipline(job, sheet)) {
            device_rows_only(l);
        }
    }
    let unloaded: Vec<(String, Legend)> = unloaded
        .iter()
        .map(|(sheet, l)| {
            let mut l = l.clone();
            if !draws_devices(&sheet_discipline(job, sheet)) {
                device_rows_only(&mut l);
            }
            (sheet.clone(), l)
        })
        .collect();
    (sheet_numbers, legends, site, keyed, unloaded)
}

/// Every sheet's legend together and each trade's own, with the legends of sheets not loaded and
/// the answered tables (a step of [`device_census`]).
pub(super) fn census_trade_legends(
    job: &GuidedJob,
    c: &mut DeviceCensus,
    spans: &[SheetSpan],
    legends: &[cadaddy_mepfix::device_types::Legend],
    unloaded: &[(String, cadaddy_mepfix::device_types::Legend)],
    sheet_of: &dyn Fn(usize) -> String,
    trade_of: &dyn Fn(&str) -> String,
) -> (
    cadaddy_mepfix::device_types::Legend,
    BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>,
    BTreeMap<String, (cadaddy_mepfix::device_types::Legend, BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>)>,
) {
    use cadaddy_mepfix::device_types::{self, Legend};
    let mut every_legend = Legend::default();
    let mut every_row: BTreeMap<String, (String, device_types::LegendRow)> = BTreeMap::new();
    let mut trade_legends: BTreeMap<String, (Legend, BTreeMap<String, (String, device_types::LegendRow)>)> = BTreeMap::new();
    for (g, l) in legends.iter().enumerate() {
        let sheet = sheet_of(g);
        let trade = trade_of(&sheet);
        for (k, row) in &l.rows {
            every_row.entry(k.clone()).or_insert_with(|| (sheet.clone(), row.clone()));
        }
        every_legend.merge(l.clone());
        if !trade.is_empty() && trade != "G" {
            let (tl, rows) = trade_legends.entry(trade).or_default();
            for (k, row) in &l.rows {
                rows.entry(k.clone()).or_insert_with(|| (sheet.clone(), row.clone()));
            }
            tl.merge(l.clone());
        }
    }
    // The luminaire schedules on the set's sheets the drawing doesn't hold (its electrical
    // schedules sheet) speak for the electrical sheets as every legend of the set does; so do
    // the legend rows the sheet-index answers gave (Q6517) for a legend the readers could not read.
    let answered: Vec<(String, Legend)> = super::sheetcheck::answered_tables(job)
        .into_iter()
        .filter(|(_, t)| !t.legend.is_empty())
        .map(|(sheet, t)| {
            let table = format!("{sheet} (answer, from the sheet image)");
            let rows: BTreeMap<String, device_types::LegendRow> = t
                .legend
                .iter()
                .map(|(k, v)| (k.trim().to_ascii_uppercase(), device_types::LegendRow { table: table.clone(), description: v.clone() }))
                .collect();
            let mut l = Legend { types: rows.keys().cloned().collect(), regions: Vec::new(), rows, marks: BTreeSet::new() };
            if !draws_devices(&sheet_discipline(job, &sheet)) {
                device_rows_only(&mut l);
            }
            (sheet, l)
        })
        .collect();
    // A plumbing or fire protection sheet's legend keys its own trade's marks (its `G` is natural
    // gas): on the electrical sheets only its luminaire schedule speaks (Q6707).
    let piping = super::symtable::piping_legend_disciplines();
    let for_electrical: Vec<(String, Legend)> = unloaded
        .iter()
        .map(|(sheet, l)| {
            if !piping.contains(&trade_of(sheet)) {
                return (sheet.clone(), l.clone());
            }
            let rows: BTreeMap<String, device_types::LegendRow> =
                l.rows.iter().filter(|(_, r)| super::lightsched::is_luminaire_title(&r.table, true)).map(|(k, r)| (k.clone(), r.clone())).collect();
            (sheet.clone(), Legend { types: rows.keys().cloned().collect(), regions: l.regions.clone(), rows, marks: l.marks.clone() })
        })
        .collect();
    for (_, l) in for_electrical.iter().chain(answered.iter()) {
        c.legend_tables += 1;
        c.legend_types.extend(l.types.iter().cloned());
        every_legend.merge(l.clone());
    }
    // A row that names a device kind before one that names none (a misread table's `C CONDENSER
    // WATER` on a details sheet against the legend sheet's `C CLOCK OUTLET (RECEPTACLE)`, Q6638).
    for kinded in [true, false] {
        for (sheet, l) in for_electrical.iter().chain(answered.iter()) {
            for (k, row) in l.rows.iter().filter(|(_, r)| row_kind(r, false).is_some() == kinded) {
                every_row.entry(k.clone()).or_insert_with(|| (sheet.clone(), row.clone()));
            }
        }
    }
    // The set's legend sheet (titled a legend: no plan the job loads, Q6638) speaks for its own
    // trade's sheets too, as it would loaded: a mechanical plan's marks are the MEP legend's.
    let classified: Vec<&Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).into_iter().flatten().collect();
    let legend_words = cadaddy_mepfix::wordrules::words("sheets.legend_notes_heading_words");
    let legend_sheet_trade = |sheet: &str| -> Option<String> {
        let entry =
            classified.iter().find(|c| c.get("number").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case(sheet.trim())))?;
        let title = entry.get("title").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
        if !title.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| legend_words.contains(&w)) {
            return None;
        }
        let d = entry.get("discipline").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        (!d.is_empty() && d != "G").then_some(d)
    };
    for kinded in [true, false] {
        for (sheet, l) in unloaded {
            let Some(trade) = legend_sheet_trade(sheet) else { continue };
            let (tl, rows) = trade_legends.entry(trade).or_default();
            for (k, row) in l.rows.iter().filter(|(_, r)| row_kind(r, false).is_some() == kinded) {
                tl.types.insert(k.clone());
                rows.entry(k.clone()).or_insert_with(|| (sheet.clone(), row.clone()));
            }
        }
    }
    // A table whose heading names a trade speaks for that trade's sheets wherever it is printed
    // (a CASEWORK AND PLUMBING FIXTURE SCHEDULE on an architectural sheet types the plumbing
    // plans' fixtures).
    let trades: BTreeSet<String> = (0..spans.len()).map(|g| trade_of(&sheet_of(g))).collect();
    for trade in trades.iter().filter(|t| !trade_names(t).is_empty()) {
        for (g, l) in legends.iter().enumerate() {
            let sheet = sheet_of(g);
            for (k, row) in l.rows.iter().filter(|(_, r)| trade_names(trade).iter().any(|w| r.table.to_ascii_uppercase().contains(w))) {
                let (tl, rows) = trade_legends.entry(trade.clone()).or_default();
                tl.types.insert(k.clone());
                rows.entry(k.clone()).or_insert_with(|| (sheet.clone(), row.clone()));
            }
        }
    }
    (every_legend, every_row, trade_legends)
}

/// The tags an answer made device types (for any sheet, for the electrical ones), and the fire
/// alarm, lighting and photometric plans by number (a step of [`device_census`]).
pub(super) fn census_sheet_sets(job: &GuidedJob) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    // Tags an answer made device types.
    let learned: std::collections::BTreeSet<String> = job
        .rules
        .iter()
        .filter(|r| r.value.starts_with("device:"))
        .filter_map(|r| r.key.strip_prefix("symbol:"))
        .map(|t| t.trim().to_string())
        .collect();
    // On the electrical sheets, the types the submittals give products for too (a set whose
    // fixture schedule is only in the lighting submittal lists its types there); another trade's
    // `H` is its own mark.
    let learned_electrical: std::collections::BTreeSet<String> = learned.iter().cloned().chain(job.submittal_types.iter().cloned()).collect();
    // A fire alarm plan's marks are its devices' (an `S` is a smoke detector there, not a switch).
    let fire_alarm: BTreeSet<String> = job
        .index
        .as_ref()
        .or(job.sheets.as_ref())
        .and_then(|i| i.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|sh| sh.get("title").and_then(Value::as_str).is_some_and(|t| t.to_ascii_uppercase().contains("FIRE ALARM")))
        .filter_map(|sh| sh.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase()))
        .collect();
    // The lighting plans (Q6885): a sheet whose title names lighting and no power or device
    // plan (`LEVEL 1 LIGHTING PLAN`, not `LIGHTING AND POWER PLAN`). Their circuit labels name
    // the circuits of the fixtures on their runs; they draw no receptacles of their own.
    let lighting_plans: BTreeSet<String> = job
        .index
        .as_ref()
        .and_then(|i| i.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(job.sheets.as_ref().and_then(|i| i.get("sheets")).and_then(Value::as_array).into_iter().flatten())
        .filter(|sh| sh.get("title").and_then(Value::as_str).is_some_and(lighting_plan_title))
        .filter_map(|sh| sh.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase()))
        .collect();
    // The photometric plans (Q6888): the lighting designer's copy of the luminaires for the light
    // calculation. A type read on one is no type read on the plans: the lighting plans' own tags
    // of it still stand.
    let photometric_plans: BTreeSet<String> = job
        .index
        .as_ref()
        .and_then(|i| i.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(job.sheets.as_ref().and_then(|i| i.get("sheets")).and_then(Value::as_array).into_iter().flatten())
        .filter(|sh| sh.get("title").and_then(Value::as_str).is_some_and(crate::cmd::sitework::photometric_title))
        .filter_map(|sh| sh.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase()))
        .collect();
    (learned, learned_electrical, fire_alarm, lighting_plans, photometric_plans)
}

/// The marks an electrical sheet's numbered equipment schedule speaks for, into the legends; the
/// tags the electrical sheets draw and list (a step of [`device_census`]).
pub(super) fn census_numbered_items(
    job: &GuidedJob,
    spans: &[SheetSpan],
    symbols: &[Vec<CensusSymbol>],
    texts: &[Vec<cadaddy_mepfix::sheet_facts::TextItem>],
    electrical: &dyn Fn(&str) -> bool,
    sheet_numbers: &BTreeSet<String>,
    every_legend: &mut cadaddy_mepfix::device_types::Legend,
    every_row: &mut BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>,
    sheet_of: &dyn Fn(usize) -> String,
) -> (BTreeSet<(String, String)>, BTreeSet<String>) {
    use cadaddy_mepfix::device_types;
    // An electrical sheet's equipment schedule that numbers its items (`KITCHEN ELECTRICAL
    // SCHEDULE`: item `30`) and the electrical plans' marks for them (`K30`): those rows speak for
    // the marks on every electrical sheet (Q6880).
    let mut items: BTreeMap<String, (String, device_types::LegendRow)> = BTreeMap::new();
    for g in 0..spans.len() {
        let sheet = sheet_of(g);
        if sheet.is_empty() || !electrical(&sheet) {
            continue;
        }
        for (k, row) in super::schedule_tables::item_schedule_rows(texts.get(g).map_or(&[][..], Vec::as_slice)) {
            items.entry(k).or_insert_with(|| (sheet.clone(), row));
        }
    }
    if !items.is_empty() {
        let on_electrical = (0..spans.len())
            .filter(|g| electrical(&sheet_of(*g)))
            .flat_map(|g| symbols.get(g).into_iter().flatten().map(|(tag, _, _, _)| tag.as_str()));
        // A legend's or schedule's own row of an electrical sheet keeps its mark; another trade's
        // (the architecture's food-service schedule) gives way to the electrical schedule's row,
        // which carries the item's electrical data.
        let electrical_row = |m: &str| every_row.get(m).is_some_and(|(sh, _)| electrical(sh));
        for (mark, row) in super::schedule_tables::item_marks(on_electrical, &items, &electrical_row) {
            every_legend.types.insert(mark.clone());
            every_row.insert(mark, row);
        }
    }
    // The marks the electrical sheets show (Q6880): each one an electrical plan draws, by its
    // level, and each word of an electrical sheet's lettering that is no sheet's number (a
    // schedule's row, a panel schedule's load `K12 - DISHWASHER`). An equipment schedule's row
    // with no electrical data is a connection only by them.
    let mut electrical_drawn: BTreeSet<(String, String)> = BTreeSet::new();
    let mut electrical_listed: BTreeSet<String> = BTreeSet::new();
    let upper_sheet_numbers: BTreeSet<String> = sheet_numbers.iter().map(|n| n.trim().to_ascii_uppercase()).collect();
    for g in 0..spans.len() {
        let sheet = sheet_of(g);
        if sheet.is_empty() || !electrical(&sheet) {
            continue;
        }
        for (tag, at, _, _) in symbols.get(g).into_iter().flatten() {
            let mark = tag.trim().to_ascii_uppercase();
            let level = job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone());
            electrical_drawn.insert((mark.clone(), level));
            electrical_listed.insert(mark);
        }
        for t in texts.get(g).into_iter().flatten() {
            for w in t.value.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | ':')) {
                let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_uppercase();
                if !w.is_empty() && w.len() <= MAX_LISTED_MARK && !upper_sheet_numbers.contains(&w) {
                    electrical_listed.insert(w);
                }
            }
        }
    }
    (electrical_drawn, electrical_listed)
}

/// The census finished: the luminaires no device was read for at their tags, the unlisted tags
/// counted, the second reads of a spot, the lighting controls, the extra devices and the plumbing
/// plans' authority (a step of [`device_census`]).
pub(super) fn census_finish(
    job: &GuidedJob,
    c: &mut DeviceCensus,
    unlocated: Vec<super::readers::ReadDevice>,
    unlisted: Vec<(u64, String)>,
    label_h: &BTreeMap<String, f64>,
    photometric_plans: &BTreeSet<String>,
    on_shape: &BTreeSet<u64>,
    on_leader: &BTreeMap<u64, Vec<cadaddy_geom::Vec2>>,
) {
    // A scheduled luminaire type the plans tag but no device of which was read anywhere (its
    // symbol drawn as nothing the readers know): one at each of its tags, unsure, rather than a
    // type on no plan (Q6906). A type read elsewhere keeps its count: its loose marks are lettering.
    // A photometric plan's reading of it is no reading on the plans (Q6888): its copies are not
    // built, so the plans' tags would otherwise build nothing.
    let read_types: BTreeSet<String> = c
        .placed
        .iter()
        .filter(|dv| !photometric_plans.contains(&dv.sheet.split('/').next().unwrap_or(&dv.sheet).trim().to_ascii_uppercase()))
        .map(|dv| dv.tag.trim().to_ascii_uppercase())
        .collect();
    for dv in unlocated.into_iter().filter(|dv| !read_types.contains(&dv.tag)) {
        *c.by_type.entry(dv.tag.clone()).or_default() += 1;
        c.bare_marks += 1;
        c.placed.push(dv);
    }
    // Unlisted marks printed once or twice are stray lettering.
    for (h, t) in unlisted {
        let n = c.unlisted.get(&t).map_or(0, |u| u.count);
        c.fates.push((
            h,
            if n < MIN_REPEATED_TAG {
                MarkFate::not_object("an unlisted mark printed once or twice: stray lettering")
            } else {
                MarkFate::unexplained(&format!("a mark no legend or schedule lists, printed {n} times (asked)"))
            },
        ));
    }
    let stray: usize = c.unlisted.values().filter(|u| u.count < MIN_REPEATED_TAG).map(|u| u.count).sum();
    c.stray = c.unlisted.iter().filter(|(_, u)| u.count < MIN_REPEATED_TAG).map(|(t, _)| t.clone()).collect();
    c.unlisted.retain(|_, u| u.count >= MIN_REPEATED_TAG);
    if stray > 0 {
        *c.not_device.entry("unlisted, printed once or twice").or_default() += stray;
    }
    // A device on its symbol's drawn shape off the block's insert point says so (Q6604).
    for dv in c.placed.iter_mut().filter(|dv| dv.spot.is_empty()) {
        if cadaddy_doc::Handle::parse_hex(&dv.handle).is_some_and(|h| on_shape.contains(&h.0)) {
            dv.spot = super::symbolshape::SHAPE_SPOT_BASIS.to_string();
        }
    }
    // A device on the symbol its tag's leader ends on says so, and the second symbol the tag
    // names (two back to back) is a second device (Q6718).
    let mut second: Vec<super::readers::ReadDevice> = Vec::new();
    for dv in c.placed.iter_mut() {
        let Some(others) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| on_leader.get(&h.0)) else { continue };
        if dv.spot.is_empty() {
            dv.spot = super::labelspot::Spot::Leader.basis(&dv.tag, &dv.sheet);
        }
        for p in others {
            let mut copy = dv.clone();
            copy.at = [p.x, p.y];
            copy.spot =
                format!("{} (the second of two symbols it names, drawn back to back)", super::labelspot::Spot::Leader.basis(&dv.tag, &dv.sheet));
            second.push(copy);
        }
    }
    for dv in second {
        *c.by_type.entry(dv.tag.clone()).or_default() += 1;
        c.placed.push(dv);
    }
    lighting_controls_on_luminaire_circuits(&mut c.placed, label_h);
    // Replicate devices on typical-floor sheets: a sheet covering levels [2,3,4] places its
    // devices on each of those levels (the primary is already placed; clone for the rest).
    let mut extras: Vec<super::readers::ReadDevice> = Vec::new();
    for dv in &c.placed {
        if let Some(reg) = job.level_at(dv.at) {
            let all = reg.all_levels();
            if all.len() > 1 {
                for extra_level in all.iter().skip(1) {
                    let mut copy = dv.clone();
                    copy.level = extra_level.clone();
                    extras.push(copy);
                }
            }
        }
    }
    if !extras.is_empty() {
        for e in &extras {
            *c.by_type.entry(e.tag.clone()).or_default() += 1;
        }
        c.placed.extend(extras);
    }
    plumbing_plan_authority(&plumbing_sheets(job), c);
}

/// One sheet's own values the device census's passes over its marks read (Q6212): its number,
/// the kind every symbol on it is (a fire alarm plan's), its legend, its texts and circuit labels,
/// the marks listed and learned for it, and its keyed notes.
#[derive(Clone, Copy)]
pub(super) struct SheetCensus<'b> {
    sheet: &'b String,
    kind: &'b String,
    legend: &'b cadaddy_mepfix::device_types::Legend,
    page_texts: &'b [cadaddy_mepfix::sheet_facts::TextItem],
    circuits: &'b [&'b cadaddy_mepfix::sheet_facts::TextItem],
    learned: &'b BTreeSet<String>,
    listed: &'b BTreeSet<String>,
    compound: &'b BTreeMap<cadaddy_doc::Handle, String>,
    shared_rows: &'b BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>,
    span: (u64, u64),
    fire_alarm_sheet: bool,
    plumbing: bool,
    kind_of_tag: &'b dyn Fn(&str) -> String,
    keyed: &'b dyn Fn() -> &'b Vec<KeyedNote>,
    keys: Option<&'b BTreeMap<String, (String, bool)>>,
    site_g: bool,
}

/// One sheet's symbols in the device census: each a device of a listed type, a circuit label, a
/// type mark or unlisted, by the sheet's legend and trade (a step of [`device_census`]).
pub(super) fn census_sheet(
    cx: &Census<'_>,
    g: usize,
    syms: &[CensusSymbol],
    c: &mut DeviceCensus,
    glyph_of: &mut std::collections::HashMap<String, LabelledGlyph>,
    unlisted: &mut Vec<(u64, String)>,
    unlocated: &mut Vec<super::readers::ReadDevice>,
    label_h: &mut BTreeMap<String, f64>,
    electrical_drawn: &mut BTreeSet<(String, String)>,
    electrical_listed: &mut BTreeSet<String>,
) {
    use cadaddy_mepfix::device_types::{self, TagVerdict};
    use cadaddy_mepfix::sheet_facts::TextItem;
    let Census {
        job,
        d,
        spans,
        texts,
        objects,
        sheet_numbers,
        legends,
        none,
        site,
        keyed,
        every_legend,
        every_row,
        trade_legends,
        learned,
        learned_electrical,
        fire_alarm,
        ceiling_plans,
        glyphs,
        trade_of,
        luminaire_mark,
        electrical,
        device_trade,
        circuit_tag,
        circuit_like,
        ..
    } = *cx;
    if spans.get(g).is_some_and(|sp| ceiling_plans.contains(sp.sheet.split('/').next().unwrap_or(&sp.sheet))) {
        for (_, _, h, _) in syms {
            c.fates.push((h.0, MarkFate::not_object("a reflected ceiling plan's symbol: the electrical plans count it")));
        }
        return;
    }
    let legend = legends.get(g).unwrap_or(none);
    let sheet_of_g = spans.get(g).map_or_else(String::new, |sp| sp.sheet.clone());
    let fire_alarm_g = fire_alarm.contains(&sheet_of_g.split('/').next().unwrap_or(&sheet_of_g).trim().to_ascii_uppercase());
    // A civil or landscape sheet's own legend must list devices for its marks to be any
    // (an electrical site plan's does); another trade's sheet any legend of its own.
    let site_g = site.get(g).copied().unwrap_or(false);
    let keys = keyed.get(g);
    // Another trade's sheet: a legend of its own that lists devices (Q6683).
    let own_devices = if site_g {
        device_legend(legend)
    } else if device_trade(&sheet_of_g) {
        !legend.regions.is_empty()
    } else {
        !legend.types.is_empty()
    };
    if (site_g || !device_trade(&sheet_of_g)) && !fire_alarm_g && !own_devices {
        let why = if site_g { SITE_MARK_WHY } else { "on another trade's sheet (no device legend of its own)" };
        *c.not_device.entry(why).or_default() += syms.len();
        for (tag, _, h, _) in syms {
            // Its legend row says which line or plant it is.
            let row = keys.and_then(|k| k.get(&tag.trim().to_ascii_uppercase()));
            let said = match row.filter(|(what, _)| site_g && !what.is_empty()) {
                Some((what, _)) => format!("{why}: its legend's {} {what}", tag.trim()),
                None => why.to_string(),
            };
            c.fates.push((h.0, MarkFate::not_object(&said)));
        }
        return;
    }
    let circuits: Vec<&TextItem> = texts.get(g).into_iter().flatten().filter(|t| circuit_text(&t.value, sheet_numbers)).collect();
    let sheet = spans.get(g).map_or_else(String::new, |sp| sp.sheet.clone());
    if let Some(h) = median_height(&circuits) {
        label_h.entry(sheet.clone()).or_insert(h);
    }
    // The types this sheet's legends list, and their rows with the sheet each is on.
    let no_rows = BTreeMap::new();
    let (shared, shared_rows) =
        if electrical(&sheet) { (every_legend, every_row) } else { trade_legends.get(&trade_of(&sheet)).map_or((none, &no_rows), |(l, r)| (l, r)) };
    // A mark only a legend's keyed line makes one (`W = WALL CAMERA`, `W/B=`: a note's word or
    // a slashed mark) speaks for that legend's own trade's sheets: an electrical plan's `W` is
    // still lettering when only the low-voltage legend keys it. A scheduled type of another
    // shape (`L1E`, `DX-1`) is no keyed mark: it speaks for every electrical sheet (Q6745).
    let own_trade = trade_legends.get(&trade_of(&sheet)).map(|(l, _)| &l.types);
    let keyed_only = |t: &str| device_types::keyed_mark(t) && !cadaddy_mepfix::sheet_facts::is_type_tag(t);
    let listed: BTreeSet<String> = legend
        .types
        .iter()
        .chain(shared.types.iter().filter(|t| !electrical(&sheet) || !keyed_only(t) || own_trade.is_some_and(|o| o.contains(*t))))
        .cloned()
        .collect();
    let plumbing = trade_of(&sheet) == "P";
    // Its grid bubbles (read when a symbol may be one).
    let mut bubbles_here: Option<Vec<(cadaddy_geom::Vec2, f64, String)>> = None;
    let span = spans.get(g).map_or((0, u64::MAX), |sp| (sp.lo, sp.hi));
    let learned = if electrical(&sheet) { &learned_electrical } else { &learned };
    let fire_alarm_sheet = fire_alarm.contains(&sheet.split('/').next().unwrap_or(&sheet).trim().to_ascii_uppercase());
    let kind = if fire_alarm_sheet { "fire alarm device".to_string() } else { String::new() };
    // A luminaire by its submittal (on an electrical plan): it hangs at the ceiling.
    let kind_of_tag = |t: &str| {
        let listed = |types: &[String]| types.iter().any(|l| cadaddy_walk3d::marks::bare_mark(l).eq_ignore_ascii_case(t));
        match (kind.is_empty() && electrical(&sheet), listed(&job.luminaire_types), listed(&job.wall_luminaire_types)) {
            (true, true, _) => "luminaire".to_string(),
            (true, _, true) => "wall luminaire".to_string(),
            _ => kind.clone(),
        }
    };
    // A symbol the import tagged with the circuit label beside it may still have its type
    // mark printed by it (`H` over a downlight whose `G-1,a` the import took): the nearest
    // device mark within reach that no other symbol is nearer. A mark with a circuit label of
    // its own printed under it (`K2` over `Q-1,a` by a receptacle tagged `Q-1`) is that
    // label's fixture's, not this symbol's.
    let page_texts: &[TextItem] = texts.get(g).map_or(&[][..], Vec::as_slice);
    let labelled_apart = |t: &TextItem, label: Option<(cadaddy_geom::Vec2, f64)>| {
        page_texts.iter().any(|u| {
            let dy = t.at.y - u.at.y;
            circuit_like(&u.value)
                && dy > 0.3 * t.height
                && dy <= MARK_OVER_LABEL_H * t.height
                && (u.at.x - t.at.x).abs() <= t.height
                && label.is_none_or(|(p, lh)| u.at.dist(p) > 0.5 * lh)
        })
    };
    // The legend types as they stand for the sheet (the steps below add none), so the closure
    // holds no borrow of the census the steps fill.
    let legend_types = c.legend_types.clone();
    let type_mark_by = |at: cadaddy_geom::Vec2, h: cadaddy_doc::Handle, label: Option<(cadaddy_geom::Vec2, f64)>| -> Option<String> {
        let label_h = label.map(|(_, lh)| lh).filter(|lh| lh.is_finite() && *lh > 0.0);
        let height = label_h.unwrap_or(DEFAULT_MARK_HEIGHT);
        page_texts
            .iter()
            .filter(|t| {
                label_h.is_none_or(|lh| t.height >= TYPE_MARK_MIN_H * lh && t.height <= TYPE_MARK_MAX_H * lh)
                    && t.at.dist(at) <= TYPE_MARK_REACH_H * height.max(t.height)
                    && !circuit_like(&t.value)
                    && !labelled_apart(t, label)
            })
            .filter_map(|t| match device_types::tag_verdict(&t.value, &legend_types, learned, sheet_numbers) {
                TagVerdict::Device(m) => Some((t, m)),
                // A luminaire schedule's mark is a type mark whatever its shape (`EM-2`, Q6885).
                _ if luminaire_mark(&t.value) => Some((t, cadaddy_walk3d::marks::bare_mark(&t.value).to_string())),
                _ => None,
            })
            .filter(|(t, _)| !syms.iter().any(|(_, o, oh, _)| *oh != h && o.dist(t.at) < at.dist(t.at)))
            .min_by(|a, b| a.0.at.dist(at).total_cmp(&b.0.at.dist(at)))
            .map(|(_, m)| m)
    };
    // A fire alarm symbol's subscript (a small `R` at an `S`'s lower right: a resident room's
    // smoke detector with sounder base) is part of its mark, not a device of its own: the
    // import may hang the letter on another symbol nearby.
    let (subscript_of, compound) =
        if fire_alarm_sheet { fire_alarm_subscripts(syms, texts.get(g).map_or(&[][..], Vec::as_slice)) } else { Default::default() };
    // The sheet's keynote markers and the devices their notes name, read once when a mark no
    // legend lists needs them (Q6672).
    let keyed_g: std::cell::OnceCell<Vec<KeyedNote>> = std::cell::OnceCell::new();
    let keyed = || {
        keyed_g.get_or_init(|| {
            let tags: Vec<TextItem> = syms
                .iter()
                .filter(|(t, ..)| !t.trim().is_empty())
                .filter_map(|(t, _, _, tag_at)| tag_at.map(|(p, th)| TextItem { value: t.trim().to_string(), at: p, height: th, rotation: 0.0 }))
                .collect();
            sheet_keynotes(d, &sheet, objects.get(g).map_or(&[][..], Vec::as_slice), page_texts, &tags)
        })
    };
    // What each circuit-labelled symbol's drawing is, by the legends' drawings (Q6719), and
    // whether the legend's receptacle is found in any of this sheet's: where it is, a labelled
    // drawing it isn't found in is another drawing (the search works at this sheet's size).
    let mut outlets_here = false;
    if electrical(&sheet) && kind.is_empty() && !glyphs.is_empty() {
        for (tag, _, h, tag_at) in syms {
            let tag = compound.get(h).unwrap_or(tag);
            if !circuit_tag(tag) {
                continue;
            }
            let Some(e) = d.model.get(*h) else { continue };
            let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
            let text_h = tag_at.map_or(0.0, |(_, th)| th);
            let verdict = glyph_of.entry(ins.block.clone()).or_insert_with(|| labelled_glyph(d, e, glyphs, text_h));
            outlets_here |= *verdict == LabelledGlyph::Outlet;
        }
    }
    let sx = SheetCensus {
        sheet: &sheet,
        kind: &kind,
        legend,
        page_texts,
        circuits: &circuits,
        learned,
        listed: &listed,
        compound: &compound,
        shared_rows,
        span,
        fire_alarm_sheet,
        plumbing,
        kind_of_tag: &kind_of_tag,
        keyed: &keyed,
        keys,
        site_g,
    };
    for (tag, at, h, tag_at) in syms {
        census_symbol(
            cx,
            &sx,
            c,
            g,
            syms,
            tag,
            at,
            h,
            tag_at,
            &mut bubbles_here,
            &mut outlets_here,
            glyph_of,
            electrical_drawn,
            electrical_listed,
            unlisted,
            &type_mark_by,
            &subscript_of,
        );
    }
    // A symbol's own lettering inside its drawing (`EB` in an emergency unit, `NL`), smaller
    // than the plan's type marks, with a luminaire schedule's mark printed by the symbol (`E`
    // beside it): the luminaire is that mark's type and the lettering an attribute; a symbol
    // the import made round the mark over the same drawing is that fixture again (Q6886).
    let mut adopted_marks: Vec<cadaddy_geom::Vec2> = Vec::new();
    census_adopted_marks(cx, &sx, c, syms, unlisted, &mut adopted_marks);
    // Labels set off their symbols on leaders: the sheet's straight pieces (Q6337), read once.
    let leaders_g = std::cell::OnceCell::new();
    let leaders_of = |h: f64| {
        leaders_g.get_or_init(|| {
            super::labelspot::Leaders::of(objects.get(g).into_iter().flatten().map(|e| &e.kind), 4.0 * if h > 0.0 { h } else { DEFAULT_MARK_HEIGHT })
        })
    };
    census_lone_marks(cx, &sx, c, g, syms, &mut adopted_marks, &mut bubbles_here, unlocated, &leaders_of);
    census_symbol_lettering(cx, &sx, c, g, &leaders_of);
}

/// One symbol of a sheet in the device census: a subscript, spelled word or mark off the views is
/// none; a circuit label, a tag a legend covers, a refused or keyed mark, a site sheet's, or a
/// tag read by its type (a step of [`census_sheet`]).
pub(super) fn census_symbol<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'b>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &'b String,
    at: &cadaddy_geom::Vec2,
    h: &cadaddy_doc::Handle,
    tag_at: &Option<(cadaddy_geom::Vec2, f64)>,
    bubbles_here: &mut Option<Vec<(cadaddy_geom::Vec2, f64, String)>>,
    outlets_here: &mut bool,
    glyph_of: &mut std::collections::HashMap<String, LabelledGlyph>,
    electrical_drawn: &mut BTreeSet<(String, String)>,
    electrical_listed: &mut BTreeSet<String>,
    unlisted: &mut Vec<(u64, String)>,
    type_mark_by: &dyn Fn(cadaddy_geom::Vec2, cadaddy_doc::Handle, Option<(cadaddy_geom::Vec2, f64)>) -> Option<String>,
    subscript_of: &BTreeSet<cadaddy_doc::Handle>,
) {
    let SheetCensus { sheet, kind, legend, page_texts, learned, listed, compound, fire_alarm_sheet, keys, site_g, .. } = *sx;
    let Census { job, spelled, refused, building_at, luminaire_mark, luminaire_of, electrical, off_views, circuit_tag, .. } = *cx;
    if subscript_of.contains(h) {
        *c.not_device.entry("a fire alarm symbol's subscript (part of its mark)").or_default() += 1;
        return;
    }
    let tag = compound.get(h).unwrap_or(tag);
    // A letter of lettering written one glyph per text (a seal's ring), or a symbol off the
    // sheet's views (its title block, a stamp), is no device (Q6797).
    let printed = tag_at.map_or(*at, |(p, _)| p);
    if let Some(word) = spelled.get(g).and_then(|sp| sp.word_at(tag, printed, tag_at.map_or(DEFAULT_MARK_HEIGHT, |(_, th)| th))) {
        *c.not_device.entry(SPELLED_WHY).or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object(&super::spelled::Spelled::why(word))));
        return;
    }
    if off_views(sheet, *at) && off_views(sheet, printed) {
        *c.not_device.entry(OFF_VIEWS_WHY).or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object(OFF_VIEWS_WHY)));
        return;
    }
    // (On an electrical plan only: another trade's tags read like circuits, `P-3`. And a
    // luminaire's mark only, one the lighting submittals list: a note by a receptacle,
    // `HOR`, is no type.)
    let marked = if electrical(sheet) && kind.is_empty() && circuit_tag(tag) && !legend.covers(*at) && !refused.contains(tag.as_str()) {
        type_mark_by(*at, *h, *tag_at).filter(|m| luminaire_mark(m))
    } else {
        None
    };
    if let Some(t) = marked.filter(|_| building_at(sheet, [at.x, at.y])) {
        let (lum, source) = luminaire_of(&t);
        // A junction box lettered at the symbol (`J` in its circle): the luminaire's
        // connection, the luminaire built into casework or millwork.
        let label_h = tag_at.map_or(DEFAULT_MARK_HEIGHT, |(_, lh)| lh).max(f64::MIN_POSITIVE);
        let connection = page_texts
            .iter()
            .find(|x| junction_lettering(&x.value) && x.at.dist(*at) <= JUNCTION_LETTER_H * label_h)
            .map(|x| junction_connection(sheet, x.value.trim(), &t, tag))
            .unwrap_or_default();
        c.placed.push(super::readers::ReadDevice {
            tag: t.clone(),
            at: [at.x, at.y],
            sheet: sheet.clone(),
            level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
            circuit: tag.clone(),
            handle: h.hex(),
            kind: lum.into(),
            kind_source: source,
            connection,
            ..super::readers::ReadDevice::default()
        });
        *c.by_type.entry(t).or_default() += 1;
        c.retyped += 1;
        return;
    }
    if legend.covers(*at) {
        c.legend_samples += 1;
        c.fates.push((h.0, MarkFate::not_object("a legend or schedule's sample symbol")));
    } else if tag.is_empty() {
        c.untagged += 1;
        c.fates.push((h.0, MarkFate::unexplained("a repeated symbol with no mark by it: nothing says what it is")));
    } else if circuit_tag(tag) {
        census_circuit_label(cx, sx, c, g, syms, tag, at, h, tag_at, outlets_here, glyph_of);
    } else if refused.contains(tag.as_str()) {
        *c.not_device.entry("not a device (answered)").or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object("answered: not a device")));
    } else if let Some((what, _)) = keys.and_then(|k| k.get(&tag.trim().to_ascii_uppercase())).filter(|(_, line)| *line) {
        // Its own sheet's legend keys the mark as a line: the line's label (Q6596).
        *c.not_device.entry("a line label (its legend keys a line)").or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object(&format!("a line label: its legend keys {} as a line ({what})", tag.trim()))));
    } else if site_g && !fire_alarm_sheet && !listed.contains(tag.trim()) && !learned.contains(tag.trim()) {
        // On a civil or landscape sheet only its legends' marks are devices: the marks
        // every electrical set uses (`S`, `T`, `TV`) letter lines and key plants there.
        *c.not_device.entry("a line label or plant key on a civil or landscape sheet").or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object("a line label or plant key on a civil or landscape sheet: a mark its device legend doesn't list")));
    } else {
        census_tag(cx, sx, c, g, syms, tag, at, h, tag_at, bubbles_here, electrical_drawn, electrical_listed, unlisted);
    }
}

/// A circuit label (`L2-8`) on a sheet: the device it labels, or the label kept for the circuits
/// (a step of [`census_sheet`]).
pub(super) fn census_circuit_label(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &str,
    at: &cadaddy_geom::Vec2,
    h: &cadaddy_doc::Handle,
    tag_at: &Option<(cadaddy_geom::Vec2, f64)>,
    outlets_here: &mut bool,
    glyph_of: &mut std::collections::HashMap<String, LabelledGlyph>,
) {
    use cadaddy_mepfix::device_types::{self, TagVerdict};
    let Census { job, d, texts, sheet_numbers, lighting_plans, bubbles, building_at, luminaire_mark, electrical, circuit_like, .. } = *cx;
    let SheetCensus { sheet, kind, page_texts, learned, .. } = *sx;
    c.circuit += 1;
    // On an electrical plan a symbol only its circuit labels is a receptacle on that
    // circuit (a GFCI one when GFCI is printed by it): receptacles carry no type mark.
    let building = building_at(sheet, [at.x, at.y]);
    // A bubble the import made a symbol of: the sheet it points at is the symbol's tag.
    // (A "bubble" whose number is a device's type mark, `E` over `A-1`, is that
    // device's mark over its circuit.)
    let bubble = bubbles.iter().any(|(mid, r, detail, target)| {
        r.is_finite()
            && (at.x - mid[0]).hypot(at.y - mid[1]) <= 1.5 * r.max(0.0)
            && cadaddy_mepfix::printlinks::norm_sheet(target) == cadaddy_mepfix::printlinks::norm_sheet(tag)
            && !matches!(device_types::tag_verdict(detail, &c.legend_types, learned, sheet_numbers), TagVerdict::Device(_))
    });
    // A circuit label with a device's type mark printed over it (`F` over `Q-3`: a
    // luminaire's label, set clear of the light with a leader to it, often over a tub)
    // is that device's: a symbol it fell by is no receptacle on its circuit
    // (receptacles carry no type mark; their designations, GFCI or WP, are no type).
    let mark_over: Option<String> = tag_at.and_then(|(p, lh)| {
        let over = |q: cadaddy_geom::Vec2, height: f64, v: &str| {
            let dy = q.y - p.y;
            dy > 0.3 * lh
                && dy <= MARK_OVER_LABEL_H * lh
                && (q.x - p.x).abs() <= lh
                && height >= TYPE_MARK_MIN_H * lh
                && height <= TYPE_MARK_MAX_H * lh
                && !circuit_like(v)
                && receptacle_designations(&[v]).is_empty()
                && (matches!(device_types::tag_verdict(v, &c.legend_types, learned, sheet_numbers), TagVerdict::Device(_))
                    || luminaire_mark(v))
                // A mark with another circuit label of its own under it (`H` over
                // `K-1,a`) is that label's, not this one's.
                && !page_texts.iter().any(|u| {
                    let du = q.y - u.at.y;
                    circuit_like(&u.value)
                        && du > 0.3 * height
                        && du <= MARK_OVER_LABEL_H * height
                        && (u.at.x - q.x).abs() <= height
                        && u.at.dist(p) > 0.5 * lh
                })
        };
        page_texts.iter().find(|t| t.rotation.abs() < 1e-3 && over(t.at, t.height, &t.value)).map(|t| t.value.clone()).or_else(|| {
            syms.iter().filter(|(_, _, oh, _)| oh != h).find_map(|(ot, _, _, ota)| ota.filter(|(q, qh)| over(*q, *qh, ot)).map(|_| ot.clone()))
        })
    });
    // What the legends' drawings say the symbol is (Q6719): a label printed by another
    // drawing (an exhaust fan's, a range's) gives that equipment's circuit; a symbol is
    // a receptacle only when it could be the legend's receptacle.
    let drawn_as = match d.model.get(*h).map(|e| &e.kind) {
        Some(cadaddy_doc::EntityKind::Insert(ins)) => glyph_of.get(&ins.block),
        _ => None,
    };
    let not_outlet: Option<String> = match drawn_as {
        Some(LabelledGlyph::Other(row, legend_sheet)) => Some(format!(
            "a circuit label by the {row} drawing of the {legend_sheet} legend: that equipment's circuit, not a receptacle (a device needs its symbol)"
        )),
        Some(LabelledGlyph::Unmatched) if *outlets_here => Some(
            "a circuit label by a drawing that is not the legend's receptacle (found by this sheet's other labels): the circuit of what is drawn there, not a receptacle (a device needs its symbol)"
                .to_string(),
        ),
        _ => None,
    };
    // Its receptacle designations printed by it (GFCI, WP, USB…).
    let near: Vec<&str> = tag_at
        .map(|(p, h)| texts.get(g).into_iter().flatten().filter(|t| t.at.dist(p) <= RECEPTACLE_NOTE_H * h).map(|t| t.value.as_str()).collect())
        .unwrap_or_default();
    let marks = receptacle_designations(&near);
    // On a lighting plan (Q6885) a circuit label is wiring annotation (a homerun's,
    // a fixture's): it makes a receptacle only by the legend's receptacle drawing or
    // a receptacle's designation printed by it.
    let lighting_label = lighting_plans.contains(&sheet.split('/').next().unwrap_or(sheet).trim().to_ascii_uppercase())
        && marks.is_empty()
        && drawn_as != Some(&LabelledGlyph::Outlet);
    let not_outlet = not_outlet.or_else(|| lighting_label.then(|| LIGHTING_LABEL_WHY.to_string()));
    let fate = if bubble {
        MarkFate::not_object("a callout bubble: its sheet reference reads like a circuit")
    } else if !electrical(sheet) {
        MarkFate::not_object("a circuit-like label on a sheet that isn't electrical")
    } else if !kind.is_empty() {
        MarkFate::not_object("a circuit label on a fire alarm plan")
    } else if !circuit_text(tag, sheet_numbers) {
        MarkFate::not_object("a sheet number by a symbol")
    } else if let Some(m) = &mark_over {
        MarkFate::not_object(&format!("a circuit label under the type mark {m}: that device's label (its mark over its circuit), not a receptacle's"))
    } else if let Some(why) = &not_outlet {
        MarkFate::not_object(why)
    } else if !building {
        MarkFate::left_out("receptacle", super::inventory::OUT_OF_SCOPE, "on a sheet of no building level")
    } else {
        MarkFate::object("receptacle", "a symbol its circuit labels: a receptacle")
    };
    c.fates.push((h.0, fate));
    if lighting_label && not_outlet.as_deref() == Some(LIGHTING_LABEL_WHY) {
        *c.not_device.entry(LIGHTING_LABEL_WHY).or_default() += 1;
    } else if not_outlet.is_some() {
        *c.not_device.entry("a circuit label by another drawing than the legend's receptacle").or_default() += 1;
    }
    if electrical(sheet) && kind.is_empty() && building && !bubble && mark_over.is_none() && not_outlet.is_none() && circuit_text(tag, sheet_numbers)
    {
        // Its designations printed by it, else a plain one.
        let mark = if marks.is_empty() { "REC".to_string() } else { marks.join("/") };
        let mark = mark.as_str();
        c.placed.push(super::readers::ReadDevice {
            tag: mark.into(),
            at: [at.x, at.y],
            sheet: sheet.clone(),
            level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
            circuit: tag.to_string(),
            handle: h.hex(),
            kind: "receptacle".into(),
            leg: String::new(),
            room: String::new(),
            aff_in: None,
            aff_note: String::new(),
            kind_source: String::new(),
            ifc_class: String::new(),
            equipment: String::new(),
            near: String::new(),
            derived: String::new(),
            made: String::new(),
            notes: Vec::new(),
            keynote: String::new(),
            located: String::new(),
            keynotes: Vec::new(),
            gang: String::new(),
            drawn_at: None,
            moved: String::new(),
            connection: String::new(),
            fire_alarm: None,
            symbol: None,
            label_at: None,
            spot: String::new(),
            template: String::new(),
            registration: String::new(),
            circuit_basis: String::new(),
            circuit_review: String::new(),
            hoistway: String::new(),
            hoistway_view: String::new(),
            read_in: String::new(),
        });
        *c.by_type.entry(mark.to_string()).or_default() += 1;
    }
}

/// A tag no legend covers, no circuit label and not refused: a device of its type, a type mark,
/// lettering or unlisted, by the legends, the learned marks and the sheet's trade (a step of
/// [`census_sheet`]).
pub(super) fn census_tag(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &str,
    at: &cadaddy_geom::Vec2,
    h: &cadaddy_doc::Handle,
    tag_at: &Option<(cadaddy_geom::Vec2, f64)>,
    bubbles_here: &mut Option<Vec<(cadaddy_geom::Vec2, f64, String)>>,
    electrical_drawn: &mut BTreeSet<(String, String)>,
    electrical_listed: &mut BTreeSet<String>,
    unlisted: &mut Vec<(u64, String)>,
) {
    use cadaddy_mepfix::device_types::{self, TagVerdict};
    let Census { d, texts, objects, sheet_numbers, k_in, building_at, electrical, device_trade, scheduled_type, .. } = *cx;
    let SheetCensus { sheet, kind, legend, learned, listed, compound, shared_rows, span, fire_alarm_sheet, plumbing, kind_of_tag, keyed, .. } = *sx;
    // A mark with its subscript is the device its base mark says.
    // So is a luminaire type in a circuit's shape (Q6887), the submittals' or the
    // schedules'.
    let raw = if compound.contains_key(h) {
        TagVerdict::Device(tag.to_string())
    } else if scheduled_type(tag) && !sheet_numbers.contains(tag.trim()) {
        TagVerdict::Device(cadaddy_walk3d::marks::bare_mark(tag).to_string())
    } else {
        device_types::tag_verdict_listed(tag, listed, !c.legend_types.is_empty(), learned, sheet_numbers)
    };
    // A mark no legend lists, on an electrical plan, by a keynote's marker whose note
    // names a device (`6` by `AC`: AIR CURTAIN RECEPTACLE ...) is that device, the note
    // its basis: a schedule read off another sheet (which makes the legends strict)
    // never drops it (Q6672). A receptacle's or a switch's designation (`WP`, `GFCI`)
    // is no device's mark: the device is the symbol it is printed by.
    let note = match &raw {
        TagVerdict::Unlisted(_)
            if electrical(sheet)
                && kind.is_empty()
                && building_at(sheet, [at.x, at.y])
                && receptacle_designations(&[tag]).is_empty()
                && super::readers::switch_designation(tag).is_none() =>
        {
            let extent =
                d.model.get(*h).map(|e| cadaddy_doc::entity_bounds(d, e, 0)).filter(|b| !b.is_empty()).map(|b| [b.min.x, b.min.y, b.max.x, b.max.y]);
            keyed_note(keyed(), *at, extent, *tag_at)
        }
        _ => None,
    };
    let verdict = {
        match raw {
            TagVerdict::Unlisted(t) if note.is_some() => TagVerdict::Device(t),
            // A fire alarm plan's marks are its devices, listed or not: the sheet says
            // what they are.
            TagVerdict::Unlisted(t) if fire_alarm_sheet => TagVerdict::Device(t),
            // On an electrical plan a mechanical equipment's tag by its number (`HP` over
            // `3`, not a room's name by its room number) is that equipment's connection.
            TagVerdict::Unlisted(t)
                if electrical(sheet) && equipment_of(&t, texts.get(g).map_or(&[][..], Vec::as_slice), *tag_at).is_some_and(|e| e.contains('-')) =>
            {
                TagVerdict::Device(t)
            }
            // A data outlet's drop count printed by its symbol (`2D`) on a sheet of a
            // trade that draws devices: that outlet.
            TagVerdict::NotDevice(_) if drop_count(tag).is_some() && device_trade(sheet) => TagVerdict::Device(tag.trim().to_string()),
            v => v,
        }
    };
    match verdict {
        // A switch mark is an electrical plan's (Q6797): on another trade's plan only
        // where its legends list it.
        TagVerdict::Device(t)
            if !electrical(sheet) && kind.is_empty() && super::readers::device_kind(&t) == "switch" && !listed.contains(t.as_str()) =>
        {
            *c.not_device.entry(NOT_ELECTRICAL_SWITCH_WHY).or_default() += 1;
            c.fates.push((h.0, MarkFate::not_object(NOT_ELECTRICAL_SWITCH_WHY)));
        }
        // A pipe system's letters in a line's breaks or along it (`FW`), on a plan
        // that isn't electrical, label the line, even where a legend lists them as
        // its line type (Q6894).
        TagVerdict::Device(t)
            if !electrical(sheet)
                && !fire_alarm_sheet
                && pipe_line_label(&t, legend.rows.get(&t).or_else(|| shared_rows.get(&t).map(|(_, r)| r)), plumbing) =>
        {
            *c.not_device.entry(PIPE_LINE_LABEL_WHY).or_default() += 1;
            c.fates.push((h.0, MarkFate::not_object(PIPE_LINE_LABEL_WHY)));
        }
        // A sheet of no level (uncertain, not answered) or on the site datum is a
        // reference sheet: nothing on it is a model element.
        TagVerdict::Device(t) if !building_at(sheet, [at.x, at.y]) => {
            *c.not_device.entry("on a sheet of no building level").or_default() += 1;
            let k = kind_of_tag(&t);
            let k = if k.is_empty() { super::readers::device_kind(&t).to_string() } else { k };
            c.fates.push((h.0, MarkFate::left_out(&k, super::inventory::OUT_OF_SCOPE, "on a sheet of no building level")));
        }
        // A grid's bubble holds the symbol where it is printed: its tag or the block's
        // insert point, not only the spot its drawn shape gives the device (Q6604 moves
        // that off the bubble onto the linework beside it).
        TagVerdict::Device(t)
            if bubbles_here
                .get_or_insert_with(|| super::grids::grid_bubbles(d, objects.get(g).map_or(&[][..], Vec::as_slice), k_in, electrical(sheet)))
                .iter()
                .any(|(o, r, label)| {
                    let printed = [Some(*at), tag_at.map(|(p, _)| p), symbol_insert(d, *h)];
                    label.eq_ignore_ascii_case(&t) && printed.iter().flatten().any(|p| o.dist(*p) <= 1.3 * r)
                }) =>
        {
            *c.not_device.entry("a grid bubble").or_default() += 1;
        }
        TagVerdict::Device(t) => {
            census_device(cx, sx, c, g, syms, tag, at, h, tag_at, t, note, electrical_drawn, electrical_listed);
        }
        TagVerdict::NotDevice(why) => {
            *c.not_device.entry(why).or_default() += 1;
            let said =
                if why == "lettering" { "its tag is lettering, not a type mark".to_string() } else { format!("its tag is a {why}, not a type mark") };
            c.fates.push((h.0, MarkFate::not_object(&said)));
        }
        TagVerdict::Unlisted(t) => {
            unlisted.push((h.0, t.clone()));
            let u = c.unlisted.entry(t).or_insert_with(|| UnlistedTag { at: [at.x, at.y], sheet: sheet.clone(), span, ..UnlistedTag::default() });
            u.count += 1;
            if u.handles.len() < MAX_TAG_HANDLES {
                u.handles.push(h.hex());
            }
        }
    }
}

/// A tag the legends make a device type: the device read there, with its kind, its circuit, its
/// label and its keyed note (a step of [`census_tag`]).
pub(super) fn census_device<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'b>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &str,
    at: &cadaddy_geom::Vec2,
    h: &cadaddy_doc::Handle,
    tag_at: &Option<(cadaddy_geom::Vec2, f64)>,
    t: String,
    note: Option<&KeyedNote>,
    electrical_drawn: &mut BTreeSet<(String, String)>,
    electrical_listed: &mut BTreeSet<String>,
) {
    let SheetCensus { sheet, kind, legend, circuits, shared_rows, fire_alarm_sheet, plumbing, kind_of_tag, keyed, .. } = *sx;
    let Census { job, texts, text_handles, sheet_numbers, trade_of, luminaire_mark, luminaire_of, electrical, .. } = *cx;
    use cadaddy_mepfix::sheet_facts::TextItem;
    let sheet_texts = texts.get(g).map_or(&[][..], Vec::as_slice);
    let mut dv = super::readers::ReadDevice {
        tag: t.clone(),
        at: [at.x, at.y],
        sheet: sheet.clone(),
        level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
        circuit: super::readers::circuit_of(sheet_texts, circuits, tag, *tag_at, *at),
        handle: h.hex(),
        kind: kind_of_tag(&t).into(),
        ..super::readers::ReadDevice::default()
    };
    let own = legend.rows.get(&t).map(|row| (sheet.as_str(), row));
    let other = shared_rows.get(&t).map(|(sh, row)| (sh.as_str(), row));
    // The set's own luminaire schedule speaks before the marks every set uses:
    // on its electrical plans a mark it lists (`S`, a strip light type) is
    // that luminaire, not the switch the mark usually is.
    let scheduled = electrical(sheet) && own.or(other).is_some_and(|(_, r)| super::lightsched::is_luminaire_title(&r.table, true));
    // On a low-voltage sheet its legend's row says what a mark is, before what
    // the mark usually is on an electrical plan (`PS` a door power supply
    // there, not an occupancy sensor's power pack).
    let lv_row = super::doc_objects::trade_of_discipline(&trade_of(sheet)) == "low voltage"
        && own.or(other).is_some_and(|(_, r)| row_kind(r, plumbing).is_some());
    if let Some(k) = note.filter(|_| dv.kind.is_empty())
        && let Some((kind, ifc)) = k.kind
    {
        // Its keynote names it (Q6672); a mechanical equipment's tag printed by
        // it (`AC` over `2`) is the equipment it serves (the note's own number
        // is no tag's). A note naming a piece of equipment (an exhaust fan: a
        // kind an equipment tag names) makes the mark that equipment's
        // electrical connection (its switch or disconnect, `$ST` by EF-1): the
        // equipment itself is the mechanical trade's.
        if served_equipment_kind(kind) {
            dv.kind = "equipment connection".into();
        } else {
            dv.kind = kind.into();
            dv.ifc_class = ifc.into();
        }
        dv.kind_source = k.cite.clone();
        dv.keynotes.push(k.cite.clone());
        let unkeyed: Vec<TextItem> = sheet_texts
            .iter()
            .filter(|x| !keyed().iter().any(|o| o.number == x.value.trim() && o.at.dist(x.at) <= 1.5 * x.height.max(o.number_h)))
            .filter(|x| tag_at.is_none_or(|(p, th)| x.at.dist(p) <= 4.0 * th))
            .cloned()
            .collect();
        if let Some(e) = equipment_of(&t, &unkeyed, *tag_at).filter(|e| e.contains('-')) {
            dv.equipment = e;
        }
    } else if let Some(n) = drop_count(&t).filter(|_| dv.kind.is_empty() && own.or(other).is_none()) {
        dv.kind = "data_outlet".into();
        dv.ifc_class = "IfcOutlet".into();
        dv.kind_source = format!("{sheet}: {t} by its symbol, a data outlet of {n} drop(s) ({DROP_COUNT_RULE})");
        dv.notes.push(("drops".into(), n.to_string()));
    } else if dv.kind.is_empty() && (scheduled || lv_row || super::readers::device_kind(&t) == "device") {
        resolve_mark(&mut dv, own.or(other), plumbing, sheet_texts, *tag_at);
        // Its mounting as its legend row says (`CEILING MOUNTED`, `WALL MOUNTED
        // 8' TO 10' AFF`), when the row gave it its kind.
        if let Some((sh, r)) = own.or(other).filter(|_| !dv.kind_source.is_empty()) {
            legend_mounting(&mut dv, sh, r);
        }
    }
    // An equipment schedule's row with no electrical data (a food-service
    // schedule's work table, shelf, rack or sink) on another trade's sheet is
    // the equipment, not its electrical connection (Q6880): a connection only
    // where an electrical sheet lists its mark, and there the electrical
    // plan's own copy, where one draws it on this level, is the connection.
    if dv.kind == Kind::EquipmentConnectionWords
        && !electrical(sheet)
        && dv.equipment.is_empty()
        && let Some((row_sheet, r)) = own.or(other).filter(|(_, r)| unpowered_equipment_row(r))
    {
        let mark = t.trim().to_ascii_uppercase();
        let why = if electrical_drawn.contains(&(mark.clone(), dv.level.clone())) {
            Some((UNPOWERED_ROW_DRAWN_WHY, format!("{UNPOWERED_ROW_DRAWN_WHY} ({row_sheet} {}: {mark} {})", r.table, r.description)))
        } else if !electrical_listed.contains(&mark) {
            Some((UNPOWERED_ROW_WHY, format!("{UNPOWERED_ROW_WHY} ({row_sheet} {}: {mark} {})", r.table, r.description)))
        } else {
            None
        };
        if let Some((key, said)) = why {
            *c.not_device.entry(key).or_default() += 1;
            c.fates.push((h.0, MarkFate::not_object(&said)));
            return;
        }
    }
    // A junction box tagged with a luminaire's type (and its circuit and
    // switch leg) is that luminaire's connection: a luminaire built into
    // casework or millwork, which the plan draws only as its box. Built as
    // that luminaire there, on that circuit (Q6354).
    let junction = super::readers::device_kind(&t).contains("junction") || dv.kind.as_str().contains("junction");
    if junction && electrical(sheet) && kind.is_empty() {
        let others: Vec<cadaddy_geom::Vec2> = syms.iter().filter(|(_, _, oh, _)| oh != h).map(|(_, o, _, _)| *o).collect();
        let label_h = tag_at.map_or(DEFAULT_MARK_HEIGHT, |(_, lh)| lh);
        if let Some((m, label)) = junction_luminaire(*at, label_h, sheet_texts, &luminaire_mark, sheet_numbers, &others) {
            let (lum, source) = luminaire_of(&m);
            if let Some(l) = label {
                dv.circuit = l;
            }
            dv.connection = junction_connection(sheet, &t, &m, &dv.circuit);
            dv.tag = m;
            dv.kind = lum.into();
            dv.kind_source = source;
            dv.ifc_class = "IfcLightFixture".into();
        }
    }
    let t = dv.tag.clone();
    let k = if dv.kind.is_empty() { super::readers::device_kind(&t).to_string() } else { dv.kind.to_string() };
    // A low-voltage outlet carries no branch circuit: a circuit label read by
    // it is a power device's drawn with it (the import may make one symbol of
    // a TV outlet, the receptacle beside it and the furniture round them). The
    // label's receptacle is its own element on that circuit, beside its label,
    // unless another symbol is that label's; the outlet keeps no circuit and
    // stands by its own mark.
    let mut fused = None;
    if super::keynotes::lv_kind(&k) && !dv.circuit.trim().is_empty() {
        let circuit = std::mem::take(&mut dv.circuit);
        let label = sheet_texts
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                l.value.trim() == circuit.trim() && l.height.is_finite() && l.height > 0.0 && l.at.dist(*at) <= FUSED_LABEL_REACH_H * l.height
            })
            .min_by(|a, b| a.1.at.dist(*at).total_cmp(&b.1.at.dist(*at)));
        let claimed = |l: &TextItem| {
            syms.iter()
                .any(|(ot, _, oh, ota)| oh != h && ot.trim() == circuit.trim() && ota.is_some_and(|(p, lh)| p.dist(l.at) <= 0.5 * lh.max(l.height)))
        };
        if let Some((i, l)) = label.filter(|(_, l)| !claimed(l)) {
            let spot = beside_label(l, *at);
            // Its source is its label (the symbol is the outlet's).
            let text_handle = text_handles.get(g).and_then(|v| v.get(i)).copied().unwrap_or(0);
            if text_handle != 0 {
                c.fates.push((
                    text_handle,
                    MarkFate::object("receptacle", "a circuit label by a low-voltage outlet's symbol: the receptacle drawn with it"),
                ));
            }
            let near: Vec<&str> = sheet_texts.iter().filter(|o| o.at.dist(l.at) <= RECEPTACLE_NOTE_H * l.height).map(|o| o.value.as_str()).collect();
            let marks = receptacle_designations(&near);
            let mark = if marks.is_empty() { "REC".to_string() } else { marks.join("/") };
            if let Some((p, th)) = tag_at.filter(|(_, th)| th.is_finite() && *th > 0.0) {
                let own = TextItem { value: t.clone(), at: p, height: th, rotation: 0.0 };
                let mine = beside_label(&own, *at);
                dv.at = [mine.x, mine.y];
            }
            fused = Some(super::readers::ReadDevice {
                tag: mark,
                at: [spot.x, spot.y],
                sheet: sheet.clone(),
                level: job.level_at([spot.x, spot.y]).map_or_else(String::new, |r| r.level.clone()),
                circuit,
                handle: if text_handle == 0 { String::new() } else { cadaddy_doc::Handle(text_handle).hex() },
                kind: "receptacle".into(),
                ..super::readers::ReadDevice::default()
            });
        }
    }
    // A device of another system (a mechanical control, a fire alarm device on a
    // power plan, a radio-coverage box) carries no branch circuit: a circuit
    // label read by it is a power device's beside it or another trade's mark
    // (`RG-1`, a grille's) (Q6732). On its fire alarm plan a fire alarm
    // device's label is its loop, and stays.
    if !fire_alarm_sheet && super::keynotes::unpowered_kind(&k) && !dv.circuit.trim().is_empty() {
        let rules = super::keynotes::branch_circuits();
        let why = format!("a {} carries no branch circuit ({})", k.replace('_', " "), rules.unpowered_source);
        uncircuit(&mut dv, &why);
    }
    let why = match note {
        Some(n) => format!("its mark {t} is by keynote {}'s marker, the note naming a {}", n.number, k.replace('_', " ")),
        None => format!("its mark {t} is a device type"),
    };
    c.fates.push((h.0, MarkFate::object(&k, &why).with_source(&dv.kind_source)));
    c.placed.push(dv);
    *c.by_type.entry(t).or_default() += 1;
    if let Some(r) = fused {
        *c.by_type.entry(r.tag.clone()).or_default() += 1;
        c.placed.push(r);
    }
}

/// The type marks the electrical sheet prints by a symbol that read none, adopted by it (a step
/// of [`census_sheet`]).
pub(super) fn census_adopted_marks(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    syms: &[CensusSymbol],
    unlisted: &mut Vec<(u64, String)>,
    adopted_marks: &mut Vec<cadaddy_geom::Vec2>,
) {
    let SheetCensus { sheet, kind, legend, page_texts, circuits, .. } = *sx;
    let Census { job, d, every_row, building_at, luminaire_mark, luminaire_of, electrical, .. } = *cx;
    if electrical(sheet) && kind.is_empty() {
        // Which list a mark is a row of: the submittals', else its schedule or legend table.
        let submitted = |m: &str| {
            job.luminaire_types.iter().chain(&job.wall_luminaire_types).any(|l| cadaddy_walk3d::marks::bare_mark(l).eq_ignore_ascii_case(m))
        };
        let list_of = |m: &str| {
            let m = cadaddy_walk3d::marks::bare_mark(m).trim().to_ascii_uppercase();
            if submitted(&m) {
                return Some(String::new());
            }
            every_row.get(&m).map(|(sh, r)| format!("{sh} {}", r.table.trim()))
        };
        let extent_of = |h: cadaddy_doc::Handle| {
            d.model.get(h).map(|e| cadaddy_doc::entity_bounds(d, e, 0)).filter(|b| !b.is_empty()).map(|b| [b.min.x, b.min.y, b.max.x, b.max.y])
        };
        let placed_here: BTreeMap<String, usize> =
            c.placed.iter().enumerate().filter(|(_, dv)| dv.sheet == *sheet && !dv.handle.is_empty()).map(|(i, dv)| (dv.handle.clone(), i)).collect();
        let unlisted_here: BTreeSet<u64> = unlisted.iter().map(|(h, _)| *h).collect();
        let mut cands: Vec<InnerLabelSymbol> = Vec::new();
        let mut printed: Vec<PrintedMark> = Vec::new();
        let mut others: Vec<(cadaddy_doc::Handle, [f64; 4])> = Vec::new();
        let mut tags_printed: Vec<(String, cadaddy_geom::Vec2, f64)> = Vec::new();
        for (tag, at, h, tag_at) in syms {
            let Some(extent) = extent_of(*h) else { continue };
            let read = placed_here.get(&h.hex()).and_then(|i| c.placed.get(*i));
            let luminaire = read.is_some_and(|dv| dv.kind.as_str().contains("luminaire") || dv.ifc_class == "IfcLightFixture");
            let bare = cadaddy_walk3d::marks::bare_mark(tag).trim().to_ascii_uppercase();
            let sized = tag_at.filter(|(_, th)| th.is_finite() && *th > 0.0);
            if let Some((p, th)) = sized
                && !bare.is_empty()
            {
                tags_printed.push((bare.clone(), p, th));
            }
            if let Some((p, lh)) = sized
                && !bare.is_empty()
                && !legend.covers(*at)
                && (luminaire || (unlisted_here.contains(&h.0) && building_at(sheet, [at.x, at.y])))
            {
                cands.push(InnerLabelSymbol { handle: *h, label: bare.clone(), label_at: p, label_h: lh, extent });
            }
            match sized {
                Some((p, th)) if luminaire_mark(tag) => printed.push(PrintedMark { value: bare, at: p, height: th, block: Some((*h, extent)) }),
                _ => others.push((*h, extent)),
            }
        }
        // The plan's own copies of a symbol's tag (its device-layer text) are that tag.
        for t in page_texts.iter().filter(|t| luminaire_mark(&t.value) && !legend.covers(t.at)) {
            let v = cadaddy_walk3d::marks::bare_mark(&t.value).trim().to_ascii_uppercase();
            if !tags_printed.iter().any(|(m, p, th)| *m == v && p.dist(t.at) <= 0.5 * th.max(t.height)) {
                printed.push(PrintedMark { value: v, at: t.at, height: t.height, block: None });
            }
        }
        let mut heights: Vec<f64> = printed.iter().map(|m| m.height).collect();
        heights.sort_by(f64::total_cmp);
        let type_h = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
        let lists = |label: &str, mark: &str| list_of(label).is_some_and(|l| list_of(mark).is_some_and(|m| m == l));
        let found = inner_label_marks(&cands, &printed, &others, type_h, &lists);
        let mut gone: BTreeSet<String> = BTreeSet::new();
        for (ci, mi) in found {
            let (Some(cand), Some(mark)) = (cands.get(ci), printed.get(mi)) else { continue };
            let (lum, source) = luminaire_of(&mark.value);
            let means = every_row
                .get(&cand.label)
                .map(|(sh, r)| format!(" ({sh} {}: {} {})", r.table.trim(), cand.label, r.description.trim()))
                .unwrap_or_default();
            let basis = format!(
                "{} is lettered inside its symbol{means}: an attribute, not its type; its type is the luminaire schedule mark {} printed by the symbol on {sheet} (one symbol, one fixture)",
                cand.label, mark.value
            );
            let why = format!("its type mark {} is printed by it; {} inside its drawing is an attribute", mark.value, cand.label);
            let hex = cand.handle.hex();
            let notes = [("symbol_label".to_string(), cand.label.clone()), ("symbol_label_basis".to_string(), basis)];
            match placed_here.get(&hex).and_then(|i| c.placed.get_mut(*i)) {
                Some(dv) => {
                    if let Some(n) = c.by_type.get_mut(&dv.tag) {
                        *n = n.saturating_sub(1);
                    }
                    dv.tag = mark.value.clone();
                    dv.kind = lum.clone().into();
                    dv.kind_source = source.clone();
                    dv.ifc_class = "IfcLightFixture".into();
                    dv.notes.extend(notes);
                }
                None => {
                    unlisted.retain(|(h, _)| *h != cand.handle.0);
                    if let Some(u) = c.unlisted.get_mut(&cand.label) {
                        u.count = u.count.saturating_sub(1);
                        u.handles.retain(|x| *x != hex);
                    }
                    let at = syms.iter().find(|(_, _, h, _)| *h == cand.handle).map_or(cand.label_at, |(_, a, _, _)| *a);
                    let tag_at = Some((cand.label_at, cand.label_h));
                    c.placed.push(super::readers::ReadDevice {
                        tag: mark.value.clone(),
                        at: [at.x, at.y],
                        sheet: sheet.clone(),
                        level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
                        circuit: super::readers::circuit_of(page_texts, circuits, &cand.label, tag_at, at),
                        handle: hex.clone(),
                        kind: lum.clone().into(),
                        kind_source: source.clone(),
                        ifc_class: "IfcLightFixture".into(),
                        notes: notes.to_vec(),
                        ..super::readers::ReadDevice::default()
                    });
                }
            }
            *c.by_type.entry(mark.value.clone()).or_default() += 1;
            *c.inner_labels.entry(cand.label.clone()).or_default() += 1;
            c.fates.push((cand.handle.0, MarkFate::object(&lum, &why).with_source(&source)));
            adopted_marks.push(mark.at);
            // The symbol the import made round the mark, over the same drawing: this fixture.
            if let Some((bh, extent)) = mark.block
                && bh != cand.handle
                && rect_gap(&extent, &cand.extent) <= INNER_COPY_GAP_H * mark.height
            {
                gone.insert(bh.hex());
                // (A mark no legend lists, the submittals' type, was an unlisted symbol.)
                if unlisted.iter().any(|(h, _)| *h == bh.0) {
                    unlisted.retain(|(h, _)| *h != bh.0);
                    if let Some(u) = c.unlisted.get_mut(&mark.value) {
                        u.count = u.count.saturating_sub(1);
                        u.handles.retain(|x| *x != bh.hex());
                    }
                    c.inner_label_copies += 1;
                }
                c.fates.push((
                    bh.0,
                    MarkFate::duplicate(
                        &lum,
                        &hex,
                        &format!(
                            "the type mark {} of the symbol lettered {} beside it, made a symbol of its own: one fixture",
                            mark.value, cand.label
                        ),
                    ),
                ));
            }
        }
        if !gone.is_empty() {
            let before = c.placed.len();
            c.placed.retain(|dv| {
                let copy = dv.sheet == *sheet && gone.contains(&dv.handle);
                if copy && let Some(n) = c.by_type.get_mut(&dv.tag) {
                    *n = n.saturating_sub(1);
                }
                !copy
            });
            c.inner_label_copies += before.saturating_sub(c.placed.len());
        }
        c.by_type.retain(|_, n| *n > 0);
        c.unlisted.retain(|_, u| u.count > 0);
    }
}

/// A luminaire the import made no symbol of (its type mark alone over a circuit label), and the
/// switches by the designations printed by their symbols (a step of [`census_sheet`]).
pub(super) fn census_lone_marks<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    adopted_marks: &mut [cadaddy_geom::Vec2],
    bubbles_here: &mut Option<Vec<(cadaddy_geom::Vec2, f64, String)>>,
    unlocated: &mut Vec<super::readers::ReadDevice>,
    leaders_of: &dyn Fn(f64) -> &'b super::labelspot::Leaders,
) {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let SheetCensus { sheet, kind, legend, .. } = *sx;
    let Census { texts, objects, sheet_numbers, luminaire_mark, electrical, off_views, .. } = *cx;
    // A luminaire the import made no symbol of: its type mark (one the lighting submittals
    // list) printed alone with a circuit label just under it (`H` over `G-1,a`), no device
    // read beside it: a luminaire there on that circuit. The mark as the schedule prints it:
    // a lower-case letter is a switch leg (`d` of `Q-11 d,e`), never a fixture type.
    if electrical(sheet) && kind.is_empty() {
        let luminaire = |v: &str| luminaire_mark(v);
        let sheet_texts: &[TextItem] = texts.get(g).map_or(&[][..], Vec::as_slice);
        // The labels the read symbols carry as their tags: each is its own device's (one label
        // names one device), never a mark's beside it.
        let read_handles: BTreeSet<String> = c.placed.iter().filter(|dv| dv.sheet == *sheet).map(|dv| dv.handle.clone()).collect();
        // (So are the type marks printed by symbols lettered inside, Q6886.)
        let taken_labels: Vec<cadaddy_geom::Vec2> = syms
            .iter()
            .filter(|(_, _, h, _)| read_handles.contains(&h.hex()))
            .filter_map(|(_, _, _, at)| at.map(|(p, _)| p))
            .chain(adopted_marks.iter().copied())
            .collect();
        let mut lone: Vec<super::readers::ReadDevice> = Vec::new();
        // Mark-shaped lettering printed on the plan that no loaded legend lists: a fixture
        // schedule on a sheet not loaded may list it (the devices stage reads those then).
        for t in sheet_texts.iter().filter(|t| !legend.covers(t.at) && !off_views(sheet, t.at) && type_mark_shaped(&t.value) && !luminaire(&t.value))
        {
            let v = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
            // A mark lettered like a circuit (`LA-1`, `EX-1`, `OC-32`) is still a mark when a
            // circuit label sits just under it (`LA-1` over `P1-6`): the schedule then decides.
            if sheet_numbers.contains(&v) || (circuit_text(&v, sheet_numbers) && !over_circuit_label(t, sheet_texts, sheet_numbers)) {
                continue;
            }
            if c.unread_marks.len() < MAX_UNREAD_MARKS || c.unread_marks.contains_key(&v) {
                *c.unread_marks.entry(v).or_default() += 1;
            }
        }
        // The sheet's closed outlines (a fixture drawn as a plain rectangle or circle), read
        // once, for marks printed with no circuit label under them.
        let outlines_g: std::cell::OnceCell<Vec<FixtureOutline>> = std::cell::OnceCell::new();
        let outlines = || outlines_g.get_or_init(|| fixture_outlines(objects.get(g).into_iter().flatten().map(|e| &e.kind)));
        // Its straight pieces, for a linear fixture drawn as loose lines (Q6906), read once.
        let pieces_g: std::cell::OnceCell<Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>> = std::cell::OnceCell::new();
        let pieces = || {
            pieces_g.get_or_init(|| {
                let mut out = Vec::new();
                for e in objects.get(g).into_iter().flatten() {
                    if out.len() >= super::gridtable::MAX_SEGMENTS {
                        break;
                    }
                    super::gridtable::entity_segments(&e.kind, &mut out);
                }
                out
            })
        };
        for t in sheet_texts.iter().filter(|t| luminaire(&t.value) && !legend.covers(t.at) && !off_views(sheet, t.at)) {
            census_lone_luminaire(cx, sx, c, g, t, sheet_texts, &taken_labels, &mut lone, bubbles_here, unlocated, leaders_of, &outlines, &pieces);
        }
        for dv in lone.into_iter().take(MAX_LONE_MARKS) {
            *c.by_type.entry(dv.tag.clone()).or_default() += 1;
            c.lone_marks += 1;
            c.placed.push(dv);
        }
    }
}

/// One luminaire type mark printed alone: the luminaire there with its circuit, unless a read
/// symbol, a gridline, a note or a device already has it (a step of [`census_lone_marks`]).
pub(super) fn census_lone_luminaire<'b, 'l>(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    sheet_texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    taken_labels: &[cadaddy_geom::Vec2],
    lone: &mut Vec<super::readers::ReadDevice>,
    bubbles_here: &mut Option<Vec<(cadaddy_geom::Vec2, f64, String)>>,
    unlocated: &mut Vec<super::readers::ReadDevice>,
    leaders_of: &dyn Fn(f64) -> &'b super::labelspot::Leaders,
    outlines: &dyn Fn() -> &'l Vec<FixtureOutline>,
    pieces: &dyn Fn() -> &'l Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>,
) {
    let SheetCensus { sheet, legend, .. } = *sx;
    let Census { job, d, objects, sheet_numbers, k_in, bubbles, luminaire_of, .. } = *cx;
    let reach = LONE_MARK_REACH_H * t.height;
    // A read symbol's own tag: its device is made already, on the symbol, wherever the
    // tag's leader took it (Q6718).
    if taken_labels.iter().any(|p| p.dist(t.at) <= TAKEN_BARE_EPS_H * t.height) {
        return;
    }
    if job.level_at([t.at.x, t.at.y]).is_some_and(|r| !super::printmep::building_level(&r.level)) {
        return;
    }
    // Its circuit: a label under it, within reach, lettered as it is (a mark of another
    // size is no fixture's: a glyph misread from linework, a title), and no read
    // symbol's own tag.
    let label = sheet_texts
        .iter()
        .filter(|o| {
            circuit_text(&o.value, sheet_numbers)
                && o.at.y < t.at.y
                && o.at.dist(t.at) <= reach
                && t.height <= LONE_MARK_SIZE * o.height
                && o.height <= LONE_MARK_SIZE * t.height
                && !taken_labels.iter().any(|p| p.dist(o.at) <= TAKEN_LABEL_EPS * o.height)
        })
        .min_by(|a, b| a.at.dist(t.at).total_cmp(&b.at.dist(t.at)));
    let Some(label) = label else {
        // No circuit label under it (Q6639): the scheduled type mark alone, printed by
        // the fixture's outline (inside it or just beside it) or on a leader to it,
        // the circuit shown by the home run instead. Not a read symbol's own tag, not
        // a grid or callout bubble's letter, and with no outline or leader it is
        // lettering (the schedule's copy, a note): left out.
        let h = t.height;
        if !(h.is_finite() && h > 0.0) || taken_labels.iter().any(|p| p.dist(t.at) <= TAKEN_BARE_EPS_H * h) {
            return;
        }
        if bubbles.iter().any(|(mid, r, _, _)| cadaddy_geom::Vec2::new(mid[0], mid[1]).dist(t.at) <= 1.3 * r) {
            return;
        }
        let grid = bubbles_here
            .get_or_insert_with(|| super::grids::grid_bubbles(d, objects.get(g).map_or(&[][..], Vec::as_slice), k_in, true))
            .iter()
            .any(|(o, r, l)| l.eq_ignore_ascii_case(t.value.trim()) && o.dist(t.at) <= 1.3 * r);
        if grid {
            return;
        }
        // Its outline: a closed one, else a strip drawn as loose lines closed at its ends.
        let closed = bare_mark_outline(t, sheet_texts, outlines());
        let strip = if closed.is_none() { bare_mark_shape(t, sheet_texts, &strip_outlines(t, pieces())) } else { None };
        let outline = closed.or_else(|| strip.map(|o| o.lo.mid(o.hi)));
        // With no outline and no leader the mark still tags a scheduled fixture: kept
        // aside, placed at the mark (unsure) only if its type ends up on no plan
        // otherwise (Q6906).
        let (at, how, sure) = match super::labelspot::locate(t, &[], Some(leaders_of(h)), &outline.into_iter().collect::<Vec<_>>(), f64::MAX) {
            (p, super::labelspot::Spot::Leader) => (p, "at the end of the leader from it", true),
            (p, super::labelspot::Spot::Symbol) => (p, "at the fixture outline it is printed by", true),
            _ => (t.at, AT_MARK_SPOT, false),
        };
        // (A fixture read anywhere along a strip is that strip: its middle is far from
        // where the other reading put it.)
        let read = |dv: &super::readers::ReadDevice| {
            let fixture = dv.kind.is_empty() || dv.kind.as_str().contains("luminaire");
            let p = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
            let on_strip = strip.is_some_and(|o| {
                let m = STRIP_TAKEN_H * h;
                p.x >= o.lo.x - m && p.x <= o.hi.x + m && p.y >= o.lo.y - m && p.y <= o.hi.y + m
            });
            fixture && (p.dist(at) <= LONE_SYMBOL_H * h || on_strip)
        };
        if c.placed.iter().filter(|dv| dv.sheet == *sheet).any(read)
            || lone.iter().any(read)
            || unlocated.iter().filter(|dv| dv.sheet == *sheet).any(read)
        {
            return;
        }
        let tag = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
        let (lum, source) = luminaire_of(&tag);
        // A switch leg lettered under the mark (`(a)` under `(DX-2)`): its leg.
        let leg = sheet_texts
            .iter()
            .filter(|o| o.at.y < t.at.y && o.at.dist(t.at) <= MARK_OVER_LABEL_H * h && o.height <= LONE_MARK_SIZE * h)
            .filter_map(|o| leg_letter(&o.value))
            .next()
            .unwrap_or_default();
        let dv = super::readers::ReadDevice {
            tag: tag.clone(),
            at: [at.x, at.y],
            sheet: sheet.clone(),
            level: job.level_at([t.at.x, t.at.y]).map_or_else(String::new, |r| r.level.clone()),
            kind: lum.into(),
            kind_source: source,
            leg,
            label_at: Some([t.at.x, t.at.y]),
            spot: format!("{how}: its type mark {} on {sheet} (no circuit label under it)", t.value.trim()),
            notes: if sure { Vec::new() } else { vec![(key::CONFIDENCE.to_string(), "unsure".to_string())] },
            ..super::readers::ReadDevice::default()
        };
        if sure {
            lone.push(dv);
            c.bare_marks += 1;
        } else if unlocated.len() < MAX_LONE_MARKS {
            unlocated.push(dv);
        }
        return;
    };
    // Read already: a luminaire of this sheet by the mark (its symbol, beside or under
    // it), or a device of no other kind where the symbol would be drawn (between the
    // mark and its circuit label). A receptacle beside the mark, or one whose symbol
    // the import put there, is another device.
    let spot = cadaddy_geom::Vec2::new((t.at.x + label.at.x) / 2.0, (t.at.y + label.at.y) / 2.0);
    let read = |dv: &super::readers::ReadDevice| {
        let p = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
        let fixture = dv.kind.is_empty() || dv.kind.as_str().contains("luminaire");
        (dv.kind.as_str().contains("luminaire") && p.dist(t.at) <= reach) || (fixture && p.dist(spot) <= LONE_SYMBOL_H * t.height)
    };
    if c.placed.iter().filter(|dv| dv.sheet == *sheet).any(read) || lone.iter().any(read) {
        return;
    }
    let tag = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
    // The whole label: its circuit numbers and the switch leg printed after them.
    let circuit = label_circuit(&label.value);
    let (lum, source) = luminaire_of(&tag);
    // A junction box lettered by the mark and its label (`J` in its circle, no symbol
    // made of it): the luminaire's connection there, the luminaire built into
    // casework or millwork (Q6354).
    let jbox = sheet_texts
        .iter()
        .filter(|x| junction_lettering(&x.value) && x.at.dist(spot) <= reach && !legend.covers(x.at))
        .min_by(|a, b| a.at.dist(spot).total_cmp(&b.at.dist(spot)));
    let connection = jbox.map(|x| junction_connection(sheet, x.value.trim(), &tag, &circuit)).unwrap_or_default();
    // Where the symbol is drawn: the box, when lettered; else where a leader from the
    // mark or its label ends (Q6337); else between them, where a symbol so lettered is
    // drawn.
    let (at, spot) = match jbox {
        Some(x) => (
            x.at,
            format!(
                "at the junction box {} lettered by its mark {} and its circuit label {} on {sheet}",
                x.value.trim(),
                t.value.trim(),
                label.value.trim()
            ),
        ),
        None => match super::labelspot::locate(label, &[t], Some(leaders_of(label.height)), &[], 0.0) {
            (p, super::labelspot::Spot::Leader) => {
                (p, super::labelspot::Spot::Leader.basis(&format!("{} {}", t.value.trim(), label.value.trim()), sheet))
            }
            _ => (
                spot,
                format!(
                    "between its mark {} and its circuit label {} on {sheet}, where a symbol so lettered is drawn (no leader from them)",
                    t.value.trim(),
                    label.value.trim()
                ),
            ),
        },
    };
    lone.push(super::readers::ReadDevice {
        tag: tag.clone(),
        at: [at.x, at.y],
        sheet: sheet.clone(),
        level: job.level_at([t.at.x, t.at.y]).map_or_else(String::new, |r| r.level.clone()),
        circuit,
        kind: lum.into(),
        kind_source: source,
        connection,
        label_at: Some([label.at.x, label.at.y]),
        spot,
        ..super::readers::ReadDevice::default()
    });
}

/// A symbol's own lettering inside its drawing with a luminaire schedule's mark by it: the
/// luminaire is that mark's type, the lettering an attribute (a step of [`census_sheet`]).
pub(super) fn census_symbol_lettering<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    leaders_of: &dyn Fn(f64) -> &'b super::labelspot::Leaders,
) {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let SheetCensus { sheet, kind, legend, .. } = *sx;
    let Census { job, texts, text_handles, objects, sheet_numbers, luminaire_mark, electrical, off_views, .. } = *cx;
    // Switches, by the designation printed by the switch symbol on an electrical sheet
    // (`D,b` a dimmer on leg b, `3,a` a 3-way on leg a, a lone `c`): the switch and the leg
    // of fixtures it controls. A lone leg letter by an occupancy sensor is the sensor's leg.
    if electrical(sheet) && kind.is_empty() {
        let page: Vec<&TextItem> = texts.get(g).into_iter().flatten().collect();
        // The sheet's short strokes, for switch symbols drawn as loose linework (Q6602), read
        // once; and where a device stands already (no second one takes its symbol).
        let strokes_g = std::cell::OnceCell::new();
        let strokes_of = |h: f64| {
            strokes_g.get_or_init(|| {
                super::labelspot::Strokes::of(objects.get(g).into_iter().flatten().map(|e| &e.kind), if h > 0.0 { h } else { DEFAULT_MARK_HEIGHT })
            })
        };
        let mut taken: Vec<cadaddy_geom::Vec2> =
            c.placed.iter().filter(|dv| dv.sheet == *sheet).map(|dv| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1])).collect();
        for (i, t) in texts.get(g).into_iter().flatten().enumerate() {
            let Some((tag, leg)) = super::readers::switch_designation(&t.value) else { continue };
            let text_handle = text_handles.get(g).and_then(|v| v.get(i)).copied().unwrap_or(0);
            // A fixture's tag (`X-1 K7,b`: its circuit, its type the documents list, its
            // switch leg) is no switch's designation (Q6719).
            if super::unitmarks::fixture_tag(t, &page, luminaire_mark, sheet_numbers) {
                if text_handle != 0 {
                    c.fates
                        .push((text_handle, MarkFate::not_object("a fixture's tag (its circuit, type and switch leg), not a switch's designation")));
                }
                continue;
            }
            let level = job.level_at([t.at.x, t.at.y]);
            if legend.covers(t.at) || off_views(sheet, t.at) || level.is_some_and(|r| !super::printmep::building_level(&r.level)) {
                continue;
            }
            let reach = SENSOR_LEG_H * t.height;
            let gap = |dv: &super::readers::ReadDevice| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]).dist(t.at);
            if tag.is_empty() {
                let sensor = c
                    .placed
                    .iter_mut()
                    .filter(|dv| dv.sheet == *sheet && dv.leg.is_empty() && super::readers::device_kind(&dv.tag) == "occupancy sensor")
                    .filter(|dv| gap(dv) <= reach)
                    .min_by(|a, b| gap(a).total_cmp(&gap(b)));
                if let Some(dv) = sensor {
                    dv.leg = leg;
                    if text_handle != 0 {
                        c.fates.push((text_handle, MarkFate::not_object("an occupancy sensor's switch leg letter")));
                    }
                    continue;
                }
            }
            let tag = if tag.is_empty() { "S".to_string() } else { tag };
            if text_handle != 0 {
                c.fates.push((text_handle, MarkFate::object("switch", "a switch's designation printed by its symbol")));
            }
            // A designation the known marks don't name (`G1,a`: `SG1`) is still a switch's:
            // the switch symbol printed it.
            let (kind, kind_source) = if super::readers::device_kind(&tag) == "device" {
                ("switch".to_string(), format!("{sheet} switch designation {}", t.value.trim()))
            } else {
                (String::new(), String::new())
            };
            // Where a leader from the designation ends (Q6337), else the switch symbol by it
            // the import read as a big letter or left as loose linework (Q6602), else (said
            // so) its lettering.
            let (at, spot) = super::labelspot::locate_switch(t, &page, Some(leaders_of(t.height)), Some(strokes_of(t.height)), &taken);
            taken.push(at);
            c.placed.push(super::readers::ReadDevice {
                tag: tag.clone(),
                at: [at.x, at.y],
                sheet: sheet.clone(),
                level: level.map_or_else(String::new, |r| r.level.clone()),
                leg,
                handle: if text_handle == 0 { String::new() } else { cadaddy_doc::Handle(text_handle).hex() },
                kind: kind.into(),
                kind_source,
                label_at: Some([t.at.x, t.at.y]),
                spot: spot.basis(&t.value, sheet),
                ..super::readers::ReadDevice::default()
            });
            *c.by_type.entry(tag).or_default() += 1;
        }
    }
}
