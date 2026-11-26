//! Devices and marks: the device census, symbols, marks and their placement.

use super::*;

/// An unlisted tag printed by several symbols: a question with a crop.
#[derive(Clone, Debug, Default)]
pub(super) struct UnlistedTag {
    pub(super) count: usize,
    /// The first symbol printing it, and its sheet.
    pub(super) at: [f64; 2],
    pub(super) sheet: String,
    /// That sheet's handles (`lo..hi`), where the crop looks.
    pub(super) span: (u64, u64),
    pub(super) handles: Vec<String>,
}

/// The job's device symbols (pdfnative's repeated clusters, `PDF-SYM-N` inserts with the
/// nearby mark in a TAG attribute), sorted by what their tags say.
#[derive(Clone, Debug, Default)]
pub(super) struct DeviceCensus {
    /// Devices per type tag.
    pub(super) by_type: BTreeMap<String, usize>,
    /// Symbols tagged with a circuit or panel reference (`D-1`): wiring labels, not types.
    pub(super) circuit: usize,
    /// Of those, the ones whose type mark is printed by them (`H` over a downlight): that type.
    pub(super) retyped: usize,
    /// Luminaires read from their type mark and circuit label alone (no symbol made of them).
    pub(super) lone_marks: usize,
    /// Of the luminaires read from a mark alone, those with no circuit label under it: the mark
    /// beside the fixture's outline or on a leader to it (Q6639).
    pub(super) bare_marks: usize,
    /// Luminaires typed by the schedule mark printed beside their symbol, the lettering inside
    /// the drawing (`EB` in an emergency unit) kept as an attribute (Q6886): by that lettering.
    pub(super) inner_labels: BTreeMap<String, usize>,
    /// Symbols the import made round such a mark over the same drawing: the same fixture, left
    /// out as copies (Q6886).
    pub(super) inner_label_copies: usize,
    /// Mark-shaped texts the electrical plans print again and again that no loaded legend or
    /// schedule lists, by text: a fixture schedule on a sheet not loaded may (Q6639).
    pub(super) unread_marks: BTreeMap<String, usize>,
    /// Symbols with no tag beside them.
    pub(super) untagged: usize,
    /// Symbols drawn inside a legend or schedule: samples, not devices.
    pub(super) legend_samples: usize,
    /// Symbols whose "tag" is lettering or a sheet number, by reason.
    pub(super) not_device: BTreeMap<&'static str, usize>,
    /// Tag-shaped marks no legend lists, by tag.
    pub(super) unlisted: BTreeMap<String, UnlistedTag>,
    /// Unlisted marks printed once or twice: stray lettering, unless a legend on a sheet the job
    /// doesn't load lists them (Q6638: a legend sheet's device schedule).
    pub(super) stray: BTreeSet<String>,
    /// Every type the loaded legends and schedules list, and how many tables listed them.
    pub(super) legend_types: std::collections::BTreeSet<String>,
    pub(super) legend_tables: usize,
    /// Every mark the loaded legends and schedules list, devices or not (a casework and plumbing
    /// fixture schedule's water heater on an architectural sheet, which types no device): a
    /// plan's tag of one is that row's, never a fixture its letters name (Q6916).
    pub(super) listed_marks: std::collections::BTreeSet<String>,
    /// Each device counted in `by_type`, for the model.
    pub(super) placed: Vec<super::readers::ReadDevice>,
    /// What each symbol (and each switch designation read as a switch) is, by its handle: the
    /// print inventory's verdicts.
    pub(super) fates: Vec<(u64, super::inventory::MarkFate)>,
    /// The overall plans' devices [`super::registration::enlarged_authority`] left out as copies
    /// of a registered enlarged view's (Q6920): the job keeps them so the symbol search takes
    /// the same decision.
    pub(super) enlarged_left_out: Vec<super::readers::ReadDevice>,
}

/// Two air devices of one level closer than this (feet) are one device read twice (the plans'
/// reading and the reading by the air device schedule's marks, Q6698).
pub(super) const AIR_DEVICE_SAME_FT: f64 = 2.0;

/// An unlisted tag printed by fewer symbols than this is stray lettering, not a question.
pub(super) const MIN_REPEATED_TAG: usize = 3;
/// Why a symbol is no device (Q6797): lettering written one glyph per text, off the sheet's views,
/// or a switch mark on a plan that isn't electrical.
pub(super) const SPELLED_WHY: &str = "lettering written one glyph per text (a seal's ring or spaced-out title)";
pub(super) const OFF_VIEWS_WHY: &str = "off the sheet's views (in its title block, seal or border): no mark";
pub(super) const NOT_ELECTRICAL_SWITCH_WHY: &str = "a switch mark on a plan that isn't electrical, whose legends don't list it: no switch";
/// Why an equipment schedule's mark is no connection (Q6880): its row gives no electrical data and
/// no electrical sheet lists it, or an electrical plan draws it on its level (that copy is the
/// connection).
pub(super) const UNPOWERED_ROW_WHY: &str =
    "an equipment schedule's row with no electrical data, its mark on no electrical sheet: the equipment, no electrical connection";
pub(super) const UNPOWERED_ROW_DRAWN_WHY: &str =
    "an equipment schedule's row with no electrical data whose mark an electrical plan draws on its level: that plan's copy is the connection";
/// Longest word of an electrical sheet's lettering taken as a mark it lists.
pub(super) const MAX_LISTED_MARK: usize = 12;
/// Most crops drawn for unlisted tags.
pub(super) const MAX_TAG_CROPS: usize = 12;
/// Most handles kept per unlisted tag.
pub(super) const MAX_TAG_HANDLES: usize = 20;
/// What the device census reads off the drawing before it goes sheet by sheet (Q6212): the
/// sheets' texts, objects and symbols, the legends and schedules, the job's learned and
/// refused marks, and the tests it asks of a sheet or a mark.
#[derive(Clone, Copy)]
struct Census<'a> {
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
type CensusSymbol = (String, cadaddy_geom::Vec2, cadaddy_doc::Handle, Option<(cadaddy_geom::Vec2, f64)>);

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
        bubbles: &bubbles,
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
fn census_sheets_read<'a>(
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
            cadaddy_doc::EntityKind::Text(t) => {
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
fn census_legends(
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
fn census_trade_legends(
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
fn census_sheet_sets(job: &GuidedJob) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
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
fn census_numbered_items(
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
fn census_finish(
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
    lighting_controls_on_luminaire_circuits(&mut c.placed, &label_h);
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
struct SheetCensus<'b> {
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
fn census_sheet(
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
    let legend = legends.get(g).unwrap_or(&none);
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
    let circuits: Vec<&TextItem> = texts.get(g).into_iter().flatten().filter(|t| circuit_text(&t.value, &sheet_numbers)).collect();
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
            .filter_map(|t| match device_types::tag_verdict(&t.value, &legend_types, learned, &sheet_numbers) {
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
            let verdict = glyph_of.entry(ins.block.clone()).or_insert_with(|| labelled_glyph(d, e, &glyphs, text_h));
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
fn census_symbol<'b>(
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
    if off_views(&sheet, *at) && off_views(&sheet, printed) {
        *c.not_device.entry(OFF_VIEWS_WHY).or_default() += 1;
        c.fates.push((h.0, MarkFate::not_object(OFF_VIEWS_WHY)));
        return;
    }
    // (On an electrical plan only: another trade's tags read like circuits, `P-3`. And a
    // luminaire's mark only, one the lighting submittals list: a note by a receptacle,
    // `HOR`, is no type.)
    let marked = if electrical(&sheet) && kind.is_empty() && circuit_tag(tag) && !legend.covers(*at) && !refused.contains(tag.as_str()) {
        type_mark_by(*at, *h, *tag_at).filter(|m| luminaire_mark(m))
    } else {
        None
    };
    if let Some(t) = marked.filter(|_| building_at(&sheet, [at.x, at.y])) {
        let (lum, source) = luminaire_of(&t);
        // A junction box lettered at the symbol (`J` in its circle): the luminaire's
        // connection, the luminaire built into casework or millwork.
        let label_h = tag_at.map_or(DEFAULT_MARK_HEIGHT, |(_, lh)| lh).max(f64::MIN_POSITIVE);
        let connection = page_texts
            .iter()
            .find(|x| junction_lettering(&x.value) && x.at.dist(*at) <= JUNCTION_LETTER_H * label_h)
            .map(|x| junction_connection(&sheet, x.value.trim(), &t, tag))
            .unwrap_or_default();
        c.placed.push(super::readers::ReadDevice {
            tag: t.clone(),
            at: [at.x, at.y],
            sheet: sheet.clone(),
            level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
            circuit: tag.clone(),
            handle: h.hex(),
            kind: lum,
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
        census_circuit_label(cx, &sx, c, g, syms, tag, at, h, tag_at, outlets_here, glyph_of);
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
        census_tag(cx, &sx, c, g, syms, tag, at, h, tag_at, bubbles_here, electrical_drawn, electrical_listed, unlisted);
    }
}

/// A circuit label (`L2-8`) on a sheet: the device it labels, or the label kept for the circuits
/// (a step of [`census_sheet`]).
fn census_circuit_label(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &String,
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
    let building = building_at(&sheet, [at.x, at.y]);
    // A bubble the import made a symbol of: the sheet it points at is the symbol's tag.
    // (A "bubble" whose number is a device's type mark, `E` over `A-1`, is that
    // device's mark over its circuit.)
    let bubble = bubbles.iter().any(|(mid, r, detail, target)| {
        r.is_finite()
            && (at.x - mid[0]).hypot(at.y - mid[1]) <= 1.5 * r.max(0.0)
            && cadaddy_mepfix::printlinks::norm_sheet(target) == cadaddy_mepfix::printlinks::norm_sheet(tag)
            && !matches!(device_types::tag_verdict(detail, &c.legend_types, learned, &sheet_numbers), TagVerdict::Device(_))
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
                && (matches!(device_types::tag_verdict(v, &c.legend_types, learned, &sheet_numbers), TagVerdict::Device(_))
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
    let lighting_label = lighting_plans.contains(&sheet.split('/').next().unwrap_or(&sheet).trim().to_ascii_uppercase())
        && marks.is_empty()
        && drawn_as != Some(&LabelledGlyph::Outlet);
    let not_outlet = not_outlet.or_else(|| lighting_label.then(|| LIGHTING_LABEL_WHY.to_string()));
    let fate = if bubble {
        MarkFate::not_object("a callout bubble: its sheet reference reads like a circuit")
    } else if !electrical(&sheet) {
        MarkFate::not_object("a circuit-like label on a sheet that isn't electrical")
    } else if !kind.is_empty() {
        MarkFate::not_object("a circuit label on a fire alarm plan")
    } else if !circuit_text(tag, &sheet_numbers) {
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
    if electrical(&sheet)
        && kind.is_empty()
        && building
        && !bubble
        && mark_over.is_none()
        && not_outlet.is_none()
        && circuit_text(tag, &sheet_numbers)
    {
        // Its designations printed by it, else a plain one.
        let mark = if marks.is_empty() { "REC".to_string() } else { marks.join("/") };
        let mark = mark.as_str();
        c.placed.push(super::readers::ReadDevice {
            tag: mark.into(),
            at: [at.x, at.y],
            sheet: sheet.clone(),
            level: job.level_at([at.x, at.y]).map_or_else(String::new, |r| r.level.clone()),
            circuit: tag.clone(),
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
        });
        *c.by_type.entry(mark.to_string()).or_default() += 1;
    }
}

/// A tag no legend covers, no circuit label and not refused: a device of its type, a type mark,
/// lettering or unlisted, by the legends, the learned marks and the sheet's trade (a step of
/// [`census_sheet`]).
fn census_tag(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &String,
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
        TagVerdict::Device(tag.clone())
    } else if scheduled_type(tag) && !sheet_numbers.contains(tag.trim()) {
        TagVerdict::Device(cadaddy_walk3d::marks::bare_mark(tag).to_string())
    } else {
        device_types::tag_verdict_listed(tag, &listed, !c.legend_types.is_empty(), learned, &sheet_numbers)
    };
    // A mark no legend lists, on an electrical plan, by a keynote's marker whose note
    // names a device (`6` by `AC`: AIR CURTAIN RECEPTACLE ...) is that device, the note
    // its basis: a schedule read off another sheet (which makes the legends strict)
    // never drops it (Q6672). A receptacle's or a switch's designation (`WP`, `GFCI`)
    // is no device's mark: the device is the symbol it is printed by.
    let note = match &raw {
        TagVerdict::Unlisted(_)
            if electrical(&sheet)
                && kind.is_empty()
                && building_at(&sheet, [at.x, at.y])
                && receptacle_designations(&[tag.as_str()]).is_empty()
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
                if electrical(&sheet) && equipment_of(&t, texts.get(g).map_or(&[][..], Vec::as_slice), *tag_at).is_some_and(|e| e.contains('-')) =>
            {
                TagVerdict::Device(t)
            }
            // A data outlet's drop count printed by its symbol (`2D`) on a sheet of a
            // trade that draws devices: that outlet.
            TagVerdict::NotDevice(_) if drop_count(tag).is_some() && device_trade(&sheet) => TagVerdict::Device(tag.trim().to_string()),
            v => v,
        }
    };
    match verdict {
        // A switch mark is an electrical plan's (Q6797): on another trade's plan only
        // where its legends list it.
        TagVerdict::Device(t)
            if !electrical(&sheet) && kind.is_empty() && super::readers::device_kind(&t) == "switch" && !listed.contains(t.as_str()) =>
        {
            *c.not_device.entry(NOT_ELECTRICAL_SWITCH_WHY).or_default() += 1;
            c.fates.push((h.0, MarkFate::not_object(NOT_ELECTRICAL_SWITCH_WHY)));
        }
        // A pipe system's letters in a line's breaks or along it (`FW`), on a plan
        // that isn't electrical, label the line, even where a legend lists them as
        // its line type (Q6894).
        TagVerdict::Device(t)
            if !electrical(&sheet)
                && !fire_alarm_sheet
                && pipe_line_label(&t, legend.rows.get(&t).or_else(|| shared_rows.get(&t).map(|(_, r)| r)), plumbing) =>
        {
            *c.not_device.entry(PIPE_LINE_LABEL_WHY).or_default() += 1;
            c.fates.push((h.0, MarkFate::not_object(PIPE_LINE_LABEL_WHY)));
        }
        // A sheet of no level (uncertain, not answered) or on the site datum is a
        // reference sheet: nothing on it is a model element.
        TagVerdict::Device(t) if !building_at(&sheet, [at.x, at.y]) => {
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
                .get_or_insert_with(|| super::grids::grid_bubbles(d, objects.get(g).map_or(&[][..], Vec::as_slice), k_in, electrical(&sheet)))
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
fn census_device<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'b>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    tag: &String,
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
        circuit: super::readers::circuit_of(sheet_texts, &circuits, tag, *tag_at, *at),
        handle: h.hex(),
        kind: kind_of_tag(&t),
        ..super::readers::ReadDevice::default()
    };
    let own = legend.rows.get(&t).map(|row| (sheet.as_str(), row));
    let other = shared_rows.get(&t).map(|(sh, row)| (sh.as_str(), row));
    // The set's own luminaire schedule speaks before the marks every set uses:
    // on its electrical plans a mark it lists (`S`, a strip light type) is
    // that luminaire, not the switch the mark usually is.
    let scheduled = electrical(&sheet) && own.or(other).is_some_and(|(_, r)| super::lightsched::is_luminaire_title(&r.table, true));
    // On a low-voltage sheet its legend's row says what a mark is, before what
    // the mark usually is on an electrical plan (`PS` a door power supply
    // there, not an occupancy sensor's power pack).
    let lv_row = super::doc_objects::trade_of_discipline(&trade_of(&sheet)) == "low voltage"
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
    if dv.kind == "equipment connection"
        && !electrical(&sheet)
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
    let junction = super::readers::device_kind(&t).contains("junction") || dv.kind.contains("junction");
    if junction && electrical(&sheet) && kind.is_empty() {
        let others: Vec<cadaddy_geom::Vec2> = syms.iter().filter(|(_, _, oh, _)| oh != h).map(|(_, o, _, _)| *o).collect();
        let label_h = tag_at.map_or(DEFAULT_MARK_HEIGHT, |(_, lh)| lh);
        if let Some((m, label)) = junction_luminaire(*at, label_h, sheet_texts, &luminaire_mark, &sheet_numbers, &others) {
            let (lum, source) = luminaire_of(&m);
            if let Some(l) = label {
                dv.circuit = l;
            }
            dv.connection = junction_connection(&sheet, &t, &m, &dv.circuit);
            dv.tag = m;
            dv.kind = lum;
            dv.kind_source = source;
            dv.ifc_class = "IfcLightFixture".into();
        }
    }
    let t = dv.tag.clone();
    let k = if dv.kind.is_empty() { super::readers::device_kind(&t).to_string() } else { dv.kind.clone() };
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
fn census_adopted_marks(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    syms: &[CensusSymbol],
    unlisted: &mut Vec<(u64, String)>,
    adopted_marks: &mut Vec<cadaddy_geom::Vec2>,
) {
    let SheetCensus { sheet, kind, legend, page_texts, circuits, .. } = *sx;
    let Census { job, d, every_row, building_at, luminaire_mark, luminaire_of, electrical, .. } = *cx;
    if electrical(&sheet) && kind.is_empty() {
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
            let luminaire = read.is_some_and(|dv| dv.kind.contains("luminaire") || dv.ifc_class == "IfcLightFixture");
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
                && (luminaire || (unlisted_here.contains(&h.0) && building_at(&sheet, [at.x, at.y])))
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
                    dv.kind = lum.clone();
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
                        circuit: super::readers::circuit_of(page_texts, &circuits, &cand.label, tag_at, at),
                        handle: hex.clone(),
                        kind: lum.clone(),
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
fn census_lone_marks<'b>(
    cx: &Census<'_>,
    sx: &SheetCensus<'_>,
    c: &mut DeviceCensus,
    g: usize,
    syms: &[CensusSymbol],
    adopted_marks: &mut Vec<cadaddy_geom::Vec2>,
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
    if electrical(&sheet) && kind.is_empty() {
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
        for t in sheet_texts.iter().filter(|t| !legend.covers(t.at) && !off_views(&sheet, t.at) && type_mark_shaped(&t.value) && !luminaire(&t.value))
        {
            let v = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
            // A mark lettered like a circuit (`LA-1`, `EX-1`, `OC-32`) is still a mark when a
            // circuit label sits just under it (`LA-1` over `P1-6`): the schedule then decides.
            if sheet_numbers.contains(&v) || (circuit_text(&v, &sheet_numbers) && !over_circuit_label(t, sheet_texts, &sheet_numbers)) {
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
        for t in sheet_texts.iter().filter(|t| luminaire(&t.value) && !legend.covers(t.at) && !off_views(&sheet, t.at)) {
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
fn census_lone_luminaire<'b, 'l>(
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
            circuit_text(&o.value, &sheet_numbers)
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
            let fixture = dv.kind.is_empty() || dv.kind.contains("luminaire");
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
            kind: lum,
            kind_source: source,
            leg,
            label_at: Some([t.at.x, t.at.y]),
            spot: format!("{how}: its type mark {} on {sheet} (no circuit label under it)", t.value.trim()),
            notes: if sure { Vec::new() } else { vec![("confidence".to_string(), "unsure".to_string())] },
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
        let fixture = dv.kind.is_empty() || dv.kind.contains("luminaire");
        (dv.kind.contains("luminaire") && p.dist(t.at) <= reach) || (fixture && p.dist(spot) <= LONE_SYMBOL_H * t.height)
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
    let connection = jbox.map(|x| junction_connection(&sheet, x.value.trim(), &tag, &circuit)).unwrap_or_default();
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
                (p, super::labelspot::Spot::Leader.basis(&format!("{} {}", t.value.trim(), label.value.trim()), &sheet))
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
        kind: lum,
        kind_source: source,
        connection,
        label_at: Some([label.at.x, label.at.y]),
        spot,
        ..super::readers::ReadDevice::default()
    });
}

/// A symbol's own lettering inside its drawing with a luminaire schedule's mark by it: the
/// luminaire is that mark's type, the lettering an attribute (a step of [`census_sheet`]).
fn census_symbol_lettering<'b>(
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
    if electrical(&sheet) && kind.is_empty() {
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
            if super::unitmarks::fixture_tag(t, &page, luminaire_mark, &sheet_numbers) {
                if text_handle != 0 {
                    c.fates
                        .push((text_handle, MarkFate::not_object("a fixture's tag (its circuit, type and switch leg), not a switch's designation")));
                }
                continue;
            }
            let level = job.level_at([t.at.x, t.at.y]);
            if legend.covers(t.at) || off_views(&sheet, t.at) || level.is_some_and(|r| !super::printmep::building_level(&r.level)) {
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
                kind,
                kind_source,
                label_at: Some([t.at.x, t.at.y]),
                spot: spot.basis(&t.value, &sheet),
                ..super::readers::ReadDevice::default()
            });
            *c.by_type.entry(tag).or_default() += 1;
        }
    }
}

/// The plan-tag fixtures the devices stage reads ([`plan_tag_fixtures`]): the rows, the fixtures
/// and the tags left out (handle, kept handle, why).
pub(super) struct PlanTagDevices {
    pub(super) rows: TagPrefixRows,
    pub(super) fixtures: Vec<super::readers::ReadDevice>,
    pub(super) left: Vec<[String; 3]>,
}

/// The marks a plan tag's letters never name a fixture for: every mark the set's read legends
/// and schedules list (any trade's, device or not: a casework and plumbing fixture schedule's
/// water heater row), every plumbing fixture the census read, the plumbing fixture schedule's rows and what the
/// building spec already schedules (its equipment, fixture and air device schedules).
pub(super) fn plan_tag_known(s: &Session, job: &GuidedJob, census: &DeviceCensus) -> Result<BTreeSet<String>> {
    let mut known: BTreeSet<String> = census.legend_types.iter().map(|t| t.trim().to_ascii_uppercase()).collect();
    known.extend(census.listed_marks.iter().cloned());
    // A fixture read already (a schedule typed it): building it again would double it. Another
    // trade's device of the same mark on a plumbing plan is left to the build, where the plumbing
    // fixture's mark wins (`others_mark`).
    known.extend(census.placed.iter().filter(|dv| plumbing_kind(dv)).map(|dv| dv.tag.trim().to_ascii_uppercase()));
    if let (Some((sch, _, _)), _) = find_plumbing_schedule(s.doc()?, job) {
        known.extend(sch.rows.iter().flat_map(|r| cadaddy_mepfix::fixture_schedule::tags_of(&r.tag)).map(|t| t.to_ascii_uppercase()));
    }
    if let Ok((sp, _)) = super::bspec::current(s, "bim_build") {
        known.extend(spec_scheduled_marks(&sp));
    }
    known.retain(|t| !t.is_empty());
    Ok(known)
}

/// The marks the building spec schedules: its equipment's tags, its fixture and air device
/// schedules' (upper case).
pub(super) fn spec_scheduled_marks(sp: &cadaddy_walk3d::BuildingSpec) -> BTreeSet<String> {
    sp.mep
        .equipment
        .iter()
        .map(|e| e.tag.trim().to_ascii_uppercase())
        .chain(sp.mep.fixture_schedule.iter().map(|t| t.tag.trim().to_ascii_uppercase()))
        .chain(sp.mep.air_device_schedule.iter().map(|t| t.tag.trim().to_ascii_uppercase()))
        .filter(|t| !t.is_empty())
        .collect()
}

/// The devices stage's plan-tag fixtures (Q6916): [`plan_tag_fixtures`] with [`plan_tag_known`].
pub(super) fn plan_tag_devices(s: &Session, job: &GuidedJob, census: &DeviceCensus) -> Result<PlanTagDevices> {
    let known = plan_tag_known(s, job, census)?;
    let (rows, fixtures, left) = plan_tag_fixtures(s.doc()?, job, &known);
    Ok(PlanTagDevices { rows, fixtures, left })
}

/// Whether `dv` is a plumbing fixture (or stack) by the kind its schedule row gave it.
pub(super) fn plumbing_kind(dv: &super::readers::ReadDevice) -> bool {
    dv.kind == "plumbing fixture" || dv.kind == "plumbing stack"
}

/// A plumbing fixture is the plumbing trade's (Q6829): on a level whose plumbing plan shows
/// fixtures of a type, another trade's plan's symbols of that type (the architectural plan's
/// tubs and lavatories, drawn as its background) are the same fixtures, counted once, on the
/// plumbing plan. Where no plumbing plan of the level shows that type, the other plan's
/// fixtures are the set's and stay. How many were left out.
pub(super) fn plumbing_plan_authority(plumbing: &BTreeSet<String>, c: &mut DeviceCensus) -> usize {
    let on_plumbing = |dv: &super::readers::ReadDevice| plumbing.contains(&sheet_key(&dv.sheet));
    // Each (level, type) the plumbing plans show, and one of its fixtures (the one kept).
    let mut shown: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    for dv in c.placed.iter().filter(|dv| plumbing_kind(dv) && on_plumbing(dv) && !dv.level.trim().is_empty()) {
        shown
            .entry((dv.level.trim().to_ascii_uppercase(), dv.tag.trim().to_ascii_uppercase()))
            .or_insert_with(|| (dv.handle.clone(), dv.sheet.clone()));
    }
    if shown.is_empty() {
        return 0;
    }
    let before = c.placed.len();
    let mut keep = Vec::with_capacity(before);
    for dv in std::mem::take(&mut c.placed) {
        let key = (dv.level.trim().to_ascii_uppercase(), dv.tag.trim().to_ascii_uppercase());
        let kept = if plumbing_kind(&dv) && !on_plumbing(&dv) { shown.get(&key) } else { None };
        let Some((kept_handle, kept_sheet)) = kept else {
            keep.push(dv);
            continue;
        };
        if let Some(n) = c.by_type.get_mut(&dv.tag) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.by_type.remove(&dv.tag);
            }
        }
        if let Ok(h) = u64::from_str_radix(&dv.handle, 16) {
            let why = format!("the plumbing plan {kept_sheet} shows this level's {} fixtures: this plan's symbol is a copy of one of them", dv.tag);
            c.fates.push((h, MarkFate::duplicate(&dv.kind, kept_handle, &why)));
        }
    }
    c.placed = keep;
    before.saturating_sub(c.placed.len())
}

/// The median height of `texts` (finite, positive), if any.
pub(super) fn median_height(texts: &[&cadaddy_mepfix::sheet_facts::TextItem]) -> Option<f64> {
    let mut h: Vec<f64> = texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
    h.sort_by(f64::total_cmp);
    h.get(h.len() / 2).copied()
}

/// Takes the circuit label read by a device off it (it can't carry it): the label kept beside it
/// (`circuit_read`) with why (`correction`), never changed silently.
pub(super) fn uncircuit(dv: &mut super::readers::ReadDevice, why: &str) {
    let read = std::mem::take(&mut dv.circuit);
    let read = read.trim();
    dv.notes.retain(|(k, _)| k != "circuit_read" && k != "correction");
    dv.notes.push(("circuit_read".into(), read.to_string()));
    dv.notes.push(("correction".into(), format!("circuit {read} read by its symbol is not built: {why}")));
}

/// A circuit label without its switch leg (`L-1,a` → `L-1`).
pub(super) fn without_leg(label: &str) -> &str {
    let t = label.trim();
    match t.rsplit_once(',') {
        Some((head, leg)) if leg.trim().len() == 1 && leg.trim().chars().all(|c| c.is_ascii_lowercase()) => head.trim(),
        _ => t,
    }
}

/// A circuit label's switch leg (`L-1,a` → `a`), if any.
pub(super) fn leg_of(label: &str) -> &str {
    let t = label.trim();
    let bare = without_leg(t);
    t.get(bare.len()..).map_or("", |r| r.trim_start_matches([',', ' ']).trim())
}

/// Whether a read device is a luminaire.
pub(super) fn read_luminaire(dv: &super::readers::ReadDevice) -> bool {
    dv.kind.contains("luminaire") || dv.ifc_class == "IfcLightFixture"
}

/// Each lighting control (an occupancy sensor) on the circuit of the luminaires it controls
/// (Q6732; rules `branch_circuits`): the label read by it stands when a luminaire of its sheet and
/// level within reach (`lighting_control_reach_h` of its sheet's circuit lettering heights)
/// carries it; else it takes the nearest such luminaire's circuit (one on its switch leg first).
/// With no luminaire near, a label another power device of its sheet carries (a receptacle's) is
/// that device's, and is taken off. What it read is kept beside it, with why.
pub(super) fn lighting_controls_on_luminaire_circuits(placed: &mut [super::readers::ReadDevice], label_h: &BTreeMap<String, f64>) {
    let rules = super::keynotes::branch_circuits();
    let kind_of =
        |dv: &super::readers::ReadDevice| if dv.kind.is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.clone() };
    let controls: Vec<usize> =
        (0..placed.len()).filter(|i| placed.get(*i).is_some_and(|dv| super::keynotes::lighting_control_kind(&kind_of(dv)))).collect();
    if controls.is_empty() {
        return;
    }
    // The luminaires with a circuit: sheet, level, where, circuit, leg.
    let lights: Vec<(String, String, cadaddy_geom::Vec2, String, String)> = placed
        .iter()
        .filter(|dv| read_luminaire(dv) && !without_leg(&dv.circuit).is_empty())
        .map(|dv| {
            let leg = if dv.leg.is_empty() { leg_of(&dv.circuit).to_string() } else { dv.leg.clone() };
            (dv.sheet.clone(), dv.level.clone(), cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]), without_leg(&dv.circuit).to_string(), leg)
        })
        .collect();
    // The other power devices' circuits on each sheet (a receptacle's label).
    let power: BTreeSet<(String, String)> = placed
        .iter()
        .filter(|dv| !read_luminaire(dv) && !super::keynotes::lighting_control_kind(&kind_of(dv)) && !super::keynotes::unpowered_kind(&kind_of(dv)))
        .map(|dv| (dv.sheet.clone(), without_leg(&dv.circuit).to_string()))
        .filter(|(_, c)| !c.is_empty())
        .collect();
    let reach_h =
        if rules.lighting_control_reach_h.is_finite() && rules.lighting_control_reach_h > 0.0 { rules.lighting_control_reach_h } else { 60.0 };
    for i in controls {
        let Some(dv) = placed.get_mut(i) else { continue };
        let at = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
        let reach = reach_h * label_h.get(&dv.sheet).copied().unwrap_or(DEFAULT_MARK_HEIGHT);
        let mut near: Vec<&(String, String, cadaddy_geom::Vec2, String, String)> =
            lights.iter().filter(|(sh, lv, p, _, _)| *sh == dv.sheet && *lv == dv.level && p.dist(at) <= reach).collect();
        near.sort_by(|a, b| a.2.dist(at).total_cmp(&b.2.dist(at)));
        let read = without_leg(&dv.circuit).to_string();
        if !read.is_empty() && near.iter().any(|l| l.3 == read) {
            continue;
        }
        let pick = near.iter().find(|l| !dv.leg.is_empty() && l.4 == dv.leg).or_else(|| near.first()).copied();
        let kind = kind_of(dv).replace('_', " ");
        match pick {
            Some((_, _, p, circuit, _)) => {
                let off = p.dist(at);
                // The circuit is derived (a rule's, not a label's): its basis said with it.
                dv.notes.retain(|(k, _)| k != "circuit_basis");
                dv.notes.push((
                    "circuit_basis".into(),
                    format!(
                        "derived: the circuit of the luminaires it controls, the nearest within reach ({off:.0} drawing units) on {circuit} ({})",
                        rules.lighting_control_source
                    ),
                ));
                if read.is_empty() {
                    dv.circuit = circuit.clone();
                } else {
                    uncircuit(
                        dv,
                        &format!(
                            "the {kind} is on the circuit of the luminaires it controls: the nearest luminaire within reach ({off:.0} drawing units) is on {circuit}, not on {read} ({})",
                            rules.lighting_control_source
                        ),
                    );
                    dv.circuit = circuit.clone();
                }
            }
            None if !read.is_empty() && power.contains(&(dv.sheet.clone(), read.clone())) => {
                uncircuit(
                    dv,
                    &format!(
                        "the {kind} is on the circuit of the luminaires it controls, and {read} is another power device's beside it (no luminaire within reach carries it) ({})",
                        rules.lighting_control_source
                    ),
                );
            }
            None => {}
        }
    }
}

/// Leave out the census's devices another sheet already shows (`identity::duplicate_devices`);
/// how many.
pub(super) fn device_identity(s: &Session, job: &GuidedJob, census: &mut DeviceCensus) -> usize {
    let Ok(d) = s.doc() else { return 0 };
    let sheets: Vec<super::identity::SheetBox> = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan" && !r.level.trim().is_empty() && r.not_built.is_empty() && r.rect.iter().all(|v| v.is_finite()))
        .map(|r| super::identity::SheetBox::new(&r.number, &r.discipline, &r.level, r.rect))
        .collect();
    let upf = 12.0 * super::perceive::units_per_inch(d);
    let (drop, _) = super::identity::duplicate_devices(d, &sheets, upf, &census.placed);
    if drop.is_empty() {
        return 0;
    }
    for (i, k) in &drop {
        let (Some(dv), Some(kept)) = (census.placed.get(*i), census.placed.get(*k)) else { continue };
        let Ok(h) = u64::from_str_radix(&dv.handle, 16) else { continue };
        let kind = if dv.kind.is_empty() { super::readers::device_kind(&dv.tag) } else { dv.kind.as_str() };
        let why = format!("one device with the one on {}: the same type and circuit at one spot", kept.sheet);
        census.fates.push((h, MarkFate::duplicate(kind, &kept.handle, &why)));
    }
    let mut keep = Vec::with_capacity(census.placed.len());
    for (i, dv) in std::mem::take(&mut census.placed).into_iter().enumerate() {
        if drop.contains_key(&i) {
            if let Some(n) = census.by_type.get_mut(&dv.tag) {
                *n = n.saturating_sub(1);
            }
            continue;
        }
        keep.push(dv);
    }
    census.by_type.retain(|_, n| *n > 0);
    census.placed = keep;
    drop.len()
}

/// An 800-pixel PNG of the drawing around `at` (the first symbol printing an unlisted tag),
/// written into `dir`; its path.  Returns `None` when the render is blank after retries.
pub(super) fn tag_crop(
    s: &Session,
    at: [f64; 2],
    span: (u64, u64),
    handle: Option<&str>,
    dir: &std::path::Path,
    name: &str,
    sheet: &str,
) -> Option<String> {
    let d = s.doc().ok()?;
    let store = d.space(&s.space())?;
    let centre = cadaddy_geom::Vec2::new(at[0], at[1]);
    // Size the window from the symbol itself: a few symbol widths each way.
    let sym = handle
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .and_then(|h| store.iter().find(|e| e.handle.0 == h))
        .map(|e| cadaddy_doc::entity_bounds(d, e, 0))
        .filter(|b| !b.is_empty());
    let r = sym.map_or(0.0, |b| b.width().max(b.height()));
    let base_half = if r.is_finite() && r > 0.0 { 4.0 * r } else { 24.0 };
    let ro = cadaddy_render::raster::RasterOptions { background: cadaddy_color::Rgb(255, 255, 255), hairline: 1.0, px_per_mm: 0.0, antialias: true };
    // Try progressively wider windows if the render is blank.
    let mut png_bytes: Option<Vec<u8>> = None;
    for zoom in &[1.0_f64, 2.0, 4.0] {
        let half = base_half * zoom;
        let window = cadaddy_geom::Bounds2::new(centre, centre).expand(half);
        // The sheets overlap in model space: draw only this sheet's objects.
        let near: Vec<&cadaddy_doc::Entity> = store
            .iter()
            .filter(|e| (span.0..span.1).contains(&e.handle.0) && cadaddy_doc::entity_bounds(d, e, 0).intersects(&window))
            .map(|e| e.as_ref())
            .take(20_000)
            .collect();
        let list = cadaddy_render::build_entities(d, near, &cadaddy_render::Options::default());
        let view = cadaddy_render::raster::View::fit(&window, 800, 800, 0.0);
        let Some(pm) = cadaddy_render::raster::render(&list, &view, &ro) else { continue };
        let blank = pm.data().chunks_exact(4).all(|px| px[0] == 255 && px[1] == 255 && px[2] == 255);
        if let Ok(encoded) = pm.encode_png() {
            if !blank {
                png_bytes = Some(encoded);
                break;
            }
            // Keep the last render even if blank — we'll save it if nothing better comes.
            png_bytes = Some(encoded);
        }
    }
    let png = png_bytes?;
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(24).collect();
    let sheet_safe: String = sheet.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(16).collect();
    let path = dir.join(format!("tag-{safe}-{sheet_safe}.png"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::create_dir_all(dir).ok()?;
        crate::writefile::write(&path, png).ok()?;
        Some(path.to_string_lossy().into_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (png, path);
        None
    }
}

/// Circuit and panel references end in a dash and a number (`D-1`, `DP1-13`, `B-12`); device
/// marks don't (`A`, `OS`, `EF`, `L4`, `XA`).
/// Whether a text printed beside a device is its circuit: `G-12`, `LP-3,5` (see
/// [`cadaddy_mepfix::sheet_facts::is_circuit_label`]) and the panel-and-number forms `LP1-3`, `2LA-12`, `H1/7`
/// (a panel name with a letter, then one to three digits), never one of the set's sheet numbers.
pub fn circuit_text(t: &str, sheet_numbers: &BTreeSet<String>) -> bool {
    let t = t.trim();
    if sheet_numbers.contains(t) || sheet_numbers.contains(&t.to_ascii_uppercase()) {
        return false;
    }
    if cadaddy_mepfix::sheet_facts::is_circuit_label(t) {
        return true;
    }
    let Some((panel, n)) = t.rsplit_once(['-', '/']) else { return false };
    (2..=6).contains(&panel.len())
        && panel.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && panel.chars().any(|c| c.is_ascii_uppercase())
        && panel.chars().any(|c| c.is_ascii_digit())
        && (1..=3).contains(&n.len())
        && n.chars().all(|c| c.is_ascii_digit())
}

/// A circuit label as the fixture it names carries it: its panel and circuit numbers with the
/// switch leg printed after them (`K-1,a`, `M-23,25`), the leg written as the typical-room reader
/// writes it. Cutting the leg off loses the switch that controls the fixture, and the room's
/// label is then left for another fixture.
pub(crate) fn label_circuit(label: &str) -> String {
    match super::propfill::split_switch_leg(label) {
        (c, Some(leg)) => format!("{c},{leg}"),
        (c, None) => c,
    }
}

pub(crate) fn is_circuit_tag(tag: &str) -> bool {
    tag.rsplit_once('-').is_some_and(|(head, n)| !head.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A circuit-shaped tag's panel (`W7` of `W7-5`), upper case.
fn circuit_head(tag: &str) -> String {
    tag.trim().rsplit_once('-').map_or_else(String::new, |(head, _)| head.trim().to_ascii_uppercase())
}

/// The panels the electrical sheets letter circuits of (Q6887): the head of every circuit-shaped
/// word or tag that is no luminaire type. A head only scheduled types carry (`W7` of `W7-3` and
/// `W7-5`, the rows of a fixture schedule) is a type family, no panel.
fn circuit_heads(words: &BTreeSet<String>, luminaire_mark: &dyn Fn(&str) -> bool) -> BTreeSet<String> {
    words.iter().filter(|w| is_circuit_tag(w) && !luminaire_mark(w)).map(|w| circuit_head(w)).filter(|h| !h.is_empty()).collect()
}

/// How far from an occupancy sensor its leg letter is printed, in the letter's heights.
pub(super) const SENSOR_LEG_H: f64 = 4.0;
/// The devices `devices` read on each sheet, by kind: `{sheet: {kind: count}}` (Q6885).
pub(super) fn devices_by_sheet(devices: &[super::readers::ReadDevice]) -> serde_json::Map<String, Value> {
    let mut by: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for d in devices {
        let sheet = d.sheet.split('/').next().unwrap_or(&d.sheet).trim();
        let kind = if d.kind.trim().is_empty() { "device" } else { d.kind.trim() };
        *by.entry(sheet.to_string()).or_default().entry(kind.to_string()).or_default() += 1;
    }
    by.into_iter().map(|(sheet, kinds)| (sheet, json!(kinds))).collect()
}

/// Why a circuit label on a lighting plan by no receptacle's drawing is no receptacle (Q6885).
pub(super) const LIGHTING_LABEL_WHY: &str = "a circuit label on a lighting plan: the circuit of the fixtures on its run (a homerun's or a fixture's label), not a receptacle (no receptacle drawing or mark by it)";

/// A lighting plan's title (Q6885): it names lighting (`LIGHTING PLAN`, `LTG PLAN`) and no power
/// or device plan beside it (`LIGHTING AND POWER PLAN` is a combined plan: its circuit labels
/// may be receptacles'). The words are rules data.
pub(super) fn lighting_plan_title(title: &str) -> bool {
    let words: Vec<String> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    has(cadaddy_mepfix::wordrules::words("sheets.lighting_plan_title_words"))
        && !has(cadaddy_mepfix::wordrules::words("sheets.not_lighting_only_title_words"))
}

/// How far from a receptacle's circuit label a note on it (GFCI) is printed, in its heights.
pub(super) const RECEPTACLE_NOTE_H: f64 = 4.0;
/// How far a symbol's type mark is printed from it, in the mark's text heights (over or beside
/// it, its circuit label on the other side).
pub(super) const TYPE_MARK_REACH_H: f64 = 3.0;
/// A type mark is lettered about as high as the symbol's circuit label: from this share to this
/// many times its height (taller is strokes the lettering reader took for a letter, a chair's
/// outline read as `C`).
pub(super) const TYPE_MARK_MIN_H: f64 = 0.6;
pub(super) const TYPE_MARK_MAX_H: f64 = 2.0;
/// A circuit label printed under a type mark, within this many of the mark's heights below it,
/// is the mark's own.
pub(super) const MARK_OVER_LABEL_H: f64 = 2.2;
/// A tag's text height where the import didn't keep it (drawing units).
pub(super) const DEFAULT_MARK_HEIGHT: f64 = 6.0;
/// A lone luminaire mark's circuit label is within this of it, in its text heights; a device read
/// that close is the mark's.
/// A lone fixture mark and its circuit label are lettered alike: neither more than this many
/// times the other's height.
pub(super) const LONE_MARK_SIZE: f64 = 1.6;
pub(super) const LONE_MARK_REACH_H: f64 = 4.0;
/// A device read within this of where a lone mark's symbol would be drawn (in its text heights)
/// is that symbol.
pub(super) const LONE_SYMBOL_H: f64 = 2.0;
/// A label printed where a read symbol's tag is (within this share of its height) is that tag.
pub(super) const TAKEN_LABEL_EPS: f64 = 0.05;
/// Most luminaires one sheet's lone marks add.
pub(super) const MAX_LONE_MARKS: usize = 2_000;
/// Mark-shaped lettering no loaded legend lists, printed at least this often on the electrical
/// plans, sends the devices stage to the schedules on the sheets not loaded (Q6639).
pub(super) const MIN_UNREAD_MARK_REPEATS: usize = 3;
/// Distinct unread marks kept, at most.
pub(super) const MAX_UNREAD_MARKS: usize = 400;
/// A bare mark printed where a read symbol's tag is (within this many of its heights) is that tag.
pub(super) const TAKEN_BARE_EPS_H: f64 = 0.25;
/// A fixture's outline beside a bare type mark: its long side from this many to this many of the
/// mark's heights (smaller is a dot or an arrowhead, larger a room or a casework run), its short
/// side at least this many (a closed sliver is a line).
pub(super) const OUTLINE_MIN_H: f64 = 0.6;
pub(super) const OUTLINE_MAX_H: f64 = 15.0;
pub(super) const OUTLINE_MIN_SIDE_H: f64 = 0.3;
/// The mark is inside its fixture's outline or within this many of its heights of it.
pub(super) const OUTLINE_REACH_H: f64 = 1.5;
/// A linear fixture drawn as loose lines (Q6906): its two long sides parallel within this sine,
/// their ends level within this share of the mark's height, and at most this many straight
/// pieces round one mark looked at.
pub(super) const STRIP_PARALLEL_SIN: f64 = 0.03;
pub(super) const STRIP_END_H: f64 = 0.3;
pub(super) const MAX_STRIP_PIECES: usize = 400;
/// Where a scheduled luminaire whose tag no drawing could be tied to is put (Q6906): its tag. The
/// symbol table's search, which reads the plans' drawings later, moves it onto the drawing it
/// finds typed by that tag.
pub(super) const AT_MARK_SPOT: &str = "at the mark itself (no fixture outline or leader found by it; unsure)";
/// A luminaire put at its tag is the symbol table's copy typed by that mark within this many
/// lettering heights of the tag.
pub(super) const AT_MARK_DRAWING_H: f64 = 4.0;
/// A fixture read within this many of the mark's heights of a strip's outline is that strip.
pub(super) const STRIP_TAKEN_H: f64 = 1.0;
/// A text's letters are about this share of its height wide.
pub(super) const MARK_CHAR_W_H: f64 = 0.7;
/// Closed outlines of one sheet looked at, and corners of one, at most.
pub(super) const MAX_OUTLINES: usize = 200_000;
pub(super) const MAX_OUTLINE_CORNERS: usize = 64;

/// A closed outline drawn on a sheet (a circle, a closed polyline): its extents.
#[derive(Clone, Copy, Debug)]
pub(super) struct FixtureOutline {
    pub(super) lo: cadaddy_geom::Vec2,
    pub(super) hi: cadaddy_geom::Vec2,
}

/// The closed outlines among a sheet's objects: circles, and closed polylines of a few corners
/// (an arc side's bulge widens its extents by its rise).
pub(super) fn fixture_outlines<'a>(objects: impl IntoIterator<Item = &'a cadaddy_doc::EntityKind>) -> Vec<FixtureOutline> {
    use cadaddy_geom::Vec2;
    let mut out = Vec::new();
    for k in objects {
        if out.len() >= MAX_OUTLINES {
            break;
        }
        let o = match k {
            cadaddy_doc::EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => {
                let (x, y, r) = (c.center.x, c.center.y, c.radius);
                FixtureOutline { lo: Vec2::new(x - r, y - r), hi: Vec2::new(x + r, y + r) }
            }
            cadaddy_doc::EntityKind::LwPolyline(pl) if pl.closed && (2..=MAX_OUTLINE_CORNERS).contains(&pl.vertices.len()) => {
                let (mut lo, mut hi) = (Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN));
                let mut rise = 0.0f64;
                let n = pl.vertices.len();
                for (i, v) in pl.vertices.iter().enumerate() {
                    lo = Vec2::new(lo.x.min(v.p.x), lo.y.min(v.p.y));
                    hi = Vec2::new(hi.x.max(v.p.x), hi.y.max(v.p.y));
                    if v.bulge.is_finite()
                        && v.bulge != 0.0
                        && let Some(next) = pl.vertices.get((i + 1) % n)
                    {
                        rise = rise.max(v.bulge.abs().min(1.0) * v.p.dist(next.p) / 2.0);
                    }
                }
                FixtureOutline { lo: Vec2::new(lo.x - rise, lo.y - rise), hi: Vec2::new(hi.x + rise, hi.y + rise) }
            }
            _ => continue,
        };
        if o.lo.is_finite() && o.hi.is_finite() && o.hi.x > o.lo.x && o.hi.y > o.lo.y {
            out.push(o);
        }
    }
    out
}

/// The extents a text's letters fill (level, or turned a quarter either way).
pub(super) fn text_box(t: &cadaddy_mepfix::sheet_facts::TextItem) -> (cadaddy_geom::Vec2, cadaddy_geom::Vec2) {
    use cadaddy_geom::Vec2;
    let h = t.height;
    let w = MARK_CHAR_W_H * h * t.value.trim().chars().count().max(1) as f64;
    let turned = (t.rotation.sin().abs()) > 0.7;
    let (dx, dy) = if turned { (h, w) } else { (w, h) };
    let (x, y) = if turned && t.rotation.sin() > 0.0 {
        (t.at.x - h, t.at.y)
    } else if turned {
        (t.at.x, t.at.y - w)
    } else {
        (t.at.x, t.at.y)
    };
    (Vec2::new(x, y), Vec2::new(x + dx, y + dy))
}

/// The gap between two extents (0 when they overlap).
pub(super) fn box_gap(a: (cadaddy_geom::Vec2, cadaddy_geom::Vec2), b: (cadaddy_geom::Vec2, cadaddy_geom::Vec2)) -> f64 {
    let dx = (b.0.x - a.1.x).max(a.0.x - b.1.x).max(0.0);
    let dy = (b.0.y - a.1.y).max(a.0.y - b.1.y).max(0.0);
    dx.hypot(dy)
}

/// The rectangles drawn as loose straight pieces round a type mark (Q6906): a linear fixture
/// (a strip, a vapour-tight wrap) drawn as two long parallel lines closed by a piece across each
/// end, which no closed outline holds. `pieces` the sheet's straight pieces; only those within a
/// fixture's size of the mark are looked at. Their extents, as closed outlines are given.
pub(super) fn strip_outlines(t: &cadaddy_mepfix::sheet_facts::TextItem, pieces: &[(cadaddy_geom::Vec2, cadaddy_geom::Vec2)]) -> Vec<FixtureOutline> {
    use cadaddy_geom::Vec2;
    let h = t.height;
    if !(h.is_finite() && h > 0.0) {
        return Vec::new();
    }
    let mark = text_box(t);
    let reach = (OUTLINE_REACH_H + OUTLINE_MAX_H) * h;
    let tol = STRIP_END_H * h;
    let near: Vec<(Vec2, Vec2)> = pieces
        .iter()
        .copied()
        .filter(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) >= OUTLINE_MIN_SIDE_H * h)
        .filter(|(a, b)| box_gap(mark, (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)))) <= reach)
        .take(MAX_STRIP_PIECES)
        .collect();
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let dot = |u: Vec2, v: Vec2| u.x * v.x + u.y * v.y;
    let mut out = Vec::new();
    for (i, &(a, b)) in near.iter().enumerate() {
        let len = a.dist(b);
        if !(OUTLINE_MIN_H * h..=OUTLINE_MAX_H * h).contains(&len) {
            continue;
        }
        let u = Vec2::new((b.x - a.x) / len, (b.y - a.y) / len);
        for &(c, d) in near.iter().skip(i + 1) {
            let len2 = c.dist(d);
            if len2 <= 0.0 || cross(u, Vec2::new((d.x - c.x) / len2, (d.y - c.y) / len2)).abs() > STRIP_PARALLEL_SIN {
                continue;
            }
            // The other side: as far off as a fixture is wide, its ends level with these.
            let off = cross(u, Vec2::new(c.x - a.x, c.y - a.y));
            if off.abs() < OUTLINE_MIN_SIDE_H * h || off.abs() > len {
                continue;
            }
            let (s0, s1) = {
                let (p, q) = (dot(u, Vec2::new(c.x - a.x, c.y - a.y)), dot(u, Vec2::new(d.x - a.x, d.y - a.y)));
                (p.min(q), p.max(q))
            };
            if s0.abs() > tol || (s1 - len).abs() > tol {
                continue;
            }
            // A piece across each end, reaching both sides.
            let (lo, hi) = (off.min(0.0), off.max(0.0));
            let capped = |at: f64| {
                near.iter().any(|&(p, q)| {
                    let (ap, aq) = (dot(u, Vec2::new(p.x - a.x, p.y - a.y)), dot(u, Vec2::new(q.x - a.x, q.y - a.y)));
                    let (cp, cq) = (cross(u, Vec2::new(p.x - a.x, p.y - a.y)), cross(u, Vec2::new(q.x - a.x, q.y - a.y)));
                    (ap - at).abs() <= tol && (aq - at).abs() <= tol && cp.min(cq) <= lo + tol && cp.max(cq) >= hi - tol
                })
            };
            if !capped(0.0) || !capped(len) {
                continue;
            }
            let xs = [a.x, b.x, c.x, d.x];
            let ys = [a.y, b.y, c.y, d.y];
            let lo = Vec2::new(xs.iter().copied().fold(f64::MAX, f64::min), ys.iter().copied().fold(f64::MAX, f64::min));
            let hi = Vec2::new(xs.iter().copied().fold(f64::MIN, f64::max), ys.iter().copied().fold(f64::MIN, f64::max));
            if hi.x > lo.x && hi.y > lo.y {
                out.push(FixtureOutline { lo, hi });
            }
        }
    }
    out
}

/// The fixture a type mark printed with no circuit label labels (Q6639): the middle of the
/// nearest closed outline of a fixture's size the mark is inside or just beside. An outline that
/// holds other lettering (a keynote's hexagon with its number, a room with its name) is a marker
/// or a space, not a fixture.
pub(super) fn bare_mark_outline(
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    outlines: &[FixtureOutline],
) -> Option<cadaddy_geom::Vec2> {
    bare_mark_shape(t, texts, outlines).map(|o| o.lo.mid(o.hi))
}

/// The outline [`bare_mark_outline`] takes for a bare type mark, whole.
pub(super) fn bare_mark_shape(
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    outlines: &[FixtureOutline],
) -> Option<FixtureOutline> {
    let h = t.height;
    if !(h.is_finite() && h > 0.0) {
        return None;
    }
    let mark = text_box(t);
    let own = t.value.trim();
    let lettered = |o: &FixtureOutline| {
        texts.iter().take(MAX_SHEET_TEXTS).any(|x| {
            let (lo, hi) = text_box(x);
            let mid = lo.mid(hi);
            x.value.trim() != own && mid.x > o.lo.x && mid.x < o.hi.x && mid.y > o.lo.y && mid.y < o.hi.y
        })
    };
    outlines
        .iter()
        .filter(|o| {
            let (w, d) = (o.hi.x - o.lo.x, o.hi.y - o.lo.y);
            let (long, short) = (w.max(d), w.min(d));
            (OUTLINE_MIN_H * h..=OUTLINE_MAX_H * h).contains(&long) && short >= OUTLINE_MIN_SIDE_H * h
        })
        .map(|o| (box_gap(mark, (o.lo, o.hi)), o))
        .filter(|(gap, _)| *gap <= OUTLINE_REACH_H * h)
        .filter(|(_, o)| !lettered(o))
        .min_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| ((a.1.hi.x - a.1.lo.x) * (a.1.hi.y - a.1.lo.y)).total_cmp(&((b.1.hi.x - b.1.lo.x) * (b.1.hi.y - b.1.lo.y))))
        })
        .map(|(_, o)| *o)
}

/// Lettering shaped like a device type mark: one to eight capitals, digits and dashes (`D`,
/// `G4E`, `LA-1`), maybe in quotes or brackets (`(DX-2)`, `"L2"`, Q6745), with a letter.
pub(super) fn type_mark_shaped(v: &str) -> bool {
    let inner = cadaddy_walk3d::marks::bare_mark(v);
    let n = inner.chars().count();
    (1..=8).contains(&n)
        && inner.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && inner.chars().any(|c| c.is_ascii_uppercase())
        && !inner.starts_with(['-', '.'])
        && !inner.ends_with(['-', '.'])
}

/// A circuit label printed just under `t`, lettered as it is (Q6639): `P1-6` under `LA-1`, the
/// type-over-circuit tag. The same reach and size rules as a lone mark's circuit label.
pub(super) fn over_circuit_label(
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    sheet_numbers: &BTreeSet<String>,
) -> bool {
    let h = t.height;
    if !(h.is_finite() && h > 0.0) {
        return false;
    }
    texts.iter().any(|o| {
        o.at.y < t.at.y
            && o.at.dist(t.at) <= LONE_MARK_REACH_H * h
            && h <= LONE_MARK_SIZE * o.height
            && o.height <= LONE_MARK_SIZE * h
            && circuit_text(&o.value, sheet_numbers)
    })
}

/// A switch leg lettered under a fixture's mark: one lower-case letter, maybe in parentheses
/// (`a`, `(a)`).
pub(super) fn leg_letter(v: &str) -> Option<String> {
    let v = v.trim();
    let inner = v.strip_prefix('(').and_then(|x| x.strip_suffix(')')).unwrap_or(v);
    let mut cs = inner.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if c.is_ascii_lowercase() => Some(c.to_string()),
        _ => None,
    }
}
/// The casework luminaires among `groups` (devices placed on their level's plan, `upi` drawing
/// units per inch) laid out by the casework details on the job's architectural and interiors
/// sheets ([`super::caseworklights`]).
pub(super) fn casework_luminaires(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    groups: &mut [&mut [super::readers::ReadDevice]],
    upi: f64,
) -> super::caseworklights::Laid {
    let mut marks: Vec<String> = groups
        .iter()
        .flat_map(|g| g.iter())
        .filter(|dv| !dv.connection.trim().is_empty() && dv.kind.contains("luminaire"))
        .map(|dv| dv.tag.trim().to_ascii_uppercase())
        .collect();
    marks.sort();
    marks.dedup();
    if marks.is_empty() {
        return super::caseworklights::Laid::default();
    }
    let architecture = |number: &str| {
        let n = number.split('/').next().unwrap_or(number).trim();
        let discipline = job
            .sheet_regions
            .iter()
            .find(|r| r.number.eq_ignore_ascii_case(n))
            .map_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(n), |r| r.discipline.clone());
        cadaddy_mepfix::wordrules::words("casework.detail_disciplines").iter().any(|w| discipline.trim().eq_ignore_ascii_case(w))
    };
    let sheets: Vec<(String, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| architecture(&sp.sheet)).map(|sp| (sp.sheet.clone(), sp.lo, sp.hi)).collect();
    let reads = super::caseworklights::read_details(d, &sheets, &marks);
    let mut total = super::caseworklights::Laid::default();
    for g in groups.iter_mut() {
        let laid = super::caseworklights::lay_out(g, &reads, upi);
        total.luminaires += laid.luminaires;
        total.heights += laid.heights;
        total.moved += laid.moved;
        for m in laid.undimensioned {
            if !total.undimensioned.contains(&m) {
                total.undimensioned.push(m);
            }
        }
    }
    total
}

/// A junction box's lettering (`J` in its circle) within this many of a symbol's label heights
/// of it is that symbol's: the symbol is the box.
pub(super) const JUNCTION_LETTER_H: f64 = 1.0;
/// How far from a junction box its luminaire's type mark and label are printed, in the label's
/// heights (beside or over the box, as a luminaire's mark is by its symbol).
pub(super) const JUNCTION_MARK_REACH_H: f64 = 4.0;

/// Whether `text` is a junction box's lettering: a mark the rules data names a junction box
/// (`devices.kind_by_mark`: `J`, `JB`).
pub(super) fn junction_lettering(text: &str) -> bool {
    super::readers::device_kind(text).contains("junction")
}

/// What a luminaire built at a junction box says of it: the box its plan draws, the type and
/// circuit printed by it, and the rule.
pub(super) fn junction_connection(sheet: &str, mark: &str, luminaire: &str, circuit: &str) -> String {
    let on = if circuit.trim().is_empty() { String::new() } else { format!(" on {}", circuit.trim()) };
    format!(
        "{sheet} draws a junction box ({}) tagged with luminaire type {}{on}: the connection of a luminaire built into casework or millwork, built as that luminaire there",
        mark.trim(),
        luminaire.trim()
    )
}

/// The luminaire a junction box at `at` is the connection of: the luminaire type mark printed by
/// it (within [`JUNCTION_MARK_REACH_H`] of its label height `h`, no other symbol nearer), as its
/// own text (`X3` over `K-4,b`) or the first word of one text with its label (`X3 K-4,b`), with
/// that circuit label (circuit and switch leg) when one is printed with the mark. None when no
/// luminaire mark is printed by it.
pub(super) fn junction_luminaire(
    at: cadaddy_geom::Vec2,
    h: f64,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    luminaire: &dyn Fn(&str) -> bool,
    sheet_numbers: &BTreeSet<String>,
    others: &[cadaddy_geom::Vec2],
) -> Option<(String, Option<String>)> {
    let h = if h.is_finite() && h > 0.0 { h } else { DEFAULT_MARK_HEIGHT };
    let reach = JUNCTION_MARK_REACH_H * h;
    let mine = |p: cadaddy_geom::Vec2| p.dist(at) <= reach && !others.iter().any(|o| o.dist(p) < p.dist(at));
    let mut best: Option<(f64, String, Option<String>)> = None;
    for t in texts.iter().filter(|t| mine(t.at)) {
        let v = t.value.trim();
        let found = if luminaire(v) {
            // Its label: a circuit printed under the mark, lettered alike.
            let label = texts
                .iter()
                .filter(|o| {
                    let dy = t.at.y - o.at.y;
                    circuit_text(&o.value, sheet_numbers)
                        && dy > 0.3 * t.height
                        && dy <= MARK_OVER_LABEL_H * t.height.max(o.height)
                        && (o.at.x - t.at.x).abs() <= 2.0 * t.height.max(o.height)
                        && t.height <= LONE_MARK_SIZE * o.height
                        && o.height <= LONE_MARK_SIZE * t.height
                })
                .min_by(|a, b| a.at.dist(t.at).total_cmp(&b.at.dist(t.at)))
                .map(|o| label_circuit(&o.value));
            Some((cadaddy_walk3d::marks::bare_mark(v).to_ascii_uppercase(), label))
        } else {
            // One text holding the mark and its label.
            let mut words = v.split(|c: char| c.is_whitespace() || c == '/').filter(|w| !w.is_empty());
            match (words.next(), words.collect::<Vec<_>>().join(" ")) {
                (Some(m), rest) if luminaire(m) && circuit_text(&rest, sheet_numbers) => {
                    Some((cadaddy_walk3d::marks::bare_mark(m).to_ascii_uppercase(), Some(label_circuit(&rest))))
                }
                _ => None,
            }
        };
        if let Some((m, label)) = found {
            let d = t.at.dist(at);
            if best.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
                best = Some((d, m, label));
            }
        }
    }
    best.map(|(_, m, l)| (m, l))
}
/// A circuit label read by a low-voltage outlet is printed within this many of its heights of the
/// outlet's symbol.
pub(super) const FUSED_LABEL_REACH_H: f64 = 10.0;
/// A label's letters are about this share of its height wide.
pub(super) const LABEL_CHAR_W_H: f64 = 0.8;

/// Where the device a label names is drawn, from the label and a point of the symbol the import
/// made of it with its neighbours (one symbol of a TV outlet, the receptacle beside it and the
/// furniture round them): a label is printed beside its device, so the device is a label height
/// past the label's end that faces the symbol's point, or a label height and a half over or under
/// it when the point is.
pub(super) fn beside_label(label: &cadaddy_mepfix::sheet_facts::TextItem, toward: cadaddy_geom::Vec2) -> cadaddy_geom::Vec2 {
    let h = label.height;
    let r = if label.rotation.is_finite() { label.rotation } else { 0.0 };
    let (u, v) = (cadaddy_geom::Vec2::new(r.cos(), r.sin()), cadaddy_geom::Vec2::new(-r.sin(), r.cos()));
    let w = label.value.trim().chars().count().min(64) as f64 * LABEL_CHAR_W_H * h;
    let mid = label.at + u * (0.5 * w) + v * (0.5 * h);
    let rel = toward - mid;
    let (along, across) = (rel.dot(u), rel.dot(v));
    if along.abs() > 0.5 * w { mid + u * (along.signum() * (0.5 * w + h)) } else { mid + v * (if across < 0.0 { -1.5 * h } else { 1.5 * h }) }
}

/// A symbol's lettering inside its drawing is lettered at most this share of the plan's type
/// marks' height (an emergency unit's `EB` under the `E` beside it, Q6886).
pub(super) const INNER_LABEL_SHARE: f64 = 0.8;
/// A type mark printed by a symbol: its lettering within this many of its heights of the
/// symbol's drawing (Q6886).
pub(super) const INNER_MARK_REACH_H: f64 = 1.5;
/// A symbol the import made round a type mark is over the same drawing as the symbol the mark
/// types when their extents come this close (in the mark's heights) or overlap (Q6886).
pub(super) const INNER_COPY_GAP_H: f64 = 0.25;

/// A symbol whose tag may be lettering inside its drawing (Q6886): the tag, where it is printed
/// and how tall, and the drawing's extent.
pub(super) struct InnerLabelSymbol {
    pub(super) handle: cadaddy_doc::Handle,
    pub(super) label: String,
    pub(super) label_at: cadaddy_geom::Vec2,
    pub(super) label_h: f64,
    pub(super) extent: [f64; 4],
}

/// A luminaire schedule mark printed on a plan (Q6886): plain lettering, or a symbol's tag (the
/// symbol and its extent).
pub(super) struct PrintedMark {
    pub(super) value: String,
    pub(super) at: cadaddy_geom::Vec2,
    pub(super) height: f64,
    pub(super) block: Option<(cadaddy_doc::Handle, [f64; 4])>,
}

/// How far apart two extents (`[x0, y0, x1, y1]`) are: 0 where they touch or overlap.
pub(super) fn rect_gap(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dx = (a[0].min(a[2]) - b[0].max(b[2])).max(b[0].min(b[2]) - a[0].max(a[2])).max(0.0);
    let dy = (a[1].min(a[3]) - b[1].max(b[3])).max(b[1].min(b[3]) - a[1].max(a[3])).max(0.0);
    dx.hypot(dy)
}

/// A mark's lettering as an extent: from where it is printed, its characters wide, one height tall.
fn mark_box(m: &PrintedMark) -> [f64; 4] {
    let w = m.value.chars().count().clamp(1, 64) as f64 * LABEL_CHAR_W_H * m.height;
    [m.at.x, m.at.y, m.at.x + w, m.at.y + m.height]
}

/// The luminaire schedule mark that types each symbol whose tag is lettering inside its drawing
/// (Q6886), as (symbol, mark) indices. A symbol's tag is such lettering when it is printed inside
/// the drawing, at most [`INNER_LABEL_SHARE`] of the plan's type marks' height (`type_h`) and of
/// the mark's. The mark is another one, printed within [`INNER_MARK_REACH_H`] of its heights of
/// the drawing, of another list than the lettering (`same_list`: one schedule's two rows are two
/// types, not a type and its attribute), and no nearer to a symbol of no type mark (`others`: an
/// untagged symbol, one tagged with a circuit). A mark that is a symbol's own tag types this one
/// only when that symbol is over the same drawing (the import made a symbol of the mark); else
/// it is that fixture's. Each mark types one symbol, the nearest.
pub(super) fn inner_label_marks(
    cands: &[InnerLabelSymbol],
    marks: &[PrintedMark],
    others: &[(cadaddy_doc::Handle, [f64; 4])],
    type_h: f64,
    same_list: &dyn Fn(&str, &str) -> bool,
) -> Vec<(usize, usize)> {
    if !(type_h.is_finite() && type_h > 0.0) {
        return Vec::new();
    }
    let inside = |p: cadaddy_geom::Vec2, e: &[f64; 4], pad: f64| {
        p.x >= e[0].min(e[2]) - pad && p.x <= e[0].max(e[2]) + pad && p.y >= e[1].min(e[3]) - pad && p.y <= e[1].max(e[3]) + pad
    };
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (ci, c) in cands.iter().enumerate().take(MAX_SHEET_TEXTS) {
        if !(c.label_h.is_finite() && c.label_h > 0.0) || c.label_h > INNER_LABEL_SHARE * type_h || !inside(c.label_at, &c.extent, 0.5 * c.label_h) {
            continue;
        }
        for (mi, m) in marks.iter().enumerate().take(MAX_SHEET_TEXTS) {
            if m.value.eq_ignore_ascii_case(&c.label)
                || !(m.height.is_finite() && m.height > 0.0)
                || c.label_h > INNER_LABEL_SHARE * m.height
                || m.block.is_some_and(|(h, _)| h == c.handle)
                || same_list(&c.label, &m.value)
            {
                continue;
            }
            let lettering = mark_box(m);
            let gap = rect_gap(&lettering, &c.extent);
            if gap > INNER_MARK_REACH_H * m.height {
                continue;
            }
            if m.block.is_some_and(|(_, e)| rect_gap(&e, &c.extent) > INNER_COPY_GAP_H * m.height) {
                continue;
            }
            if others.iter().any(|(h, e)| *h != c.handle && m.block.is_none_or(|(bh, _)| bh != *h) && rect_gap(&lettering, e) < gap) {
                continue;
            }
            pairs.push((gap, ci, mi));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let (mut used_c, mut used_m) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::new();
    for (_, ci, mi) in pairs {
        if !used_c.contains(&ci) && !used_m.contains(&mi) {
            used_c.insert(ci);
            used_m.insert(mi);
            out.push((ci, mi));
        }
    }
    out
}

/// A receptacle's designations among the texts printed by it, in a fixed order: `GFCI` (or
/// `GFI`), `WP` weatherproof, `WR` weather-resistant, `TR` tamper-resistant, `USB`.
pub(super) fn receptacle_designations(texts: &[&str]) -> Vec<&'static str> {
    let words: BTreeSet<String> =
        texts.iter().flat_map(|t| t.split(|c: char| !c.is_ascii_alphanumeric())).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    cadaddy_mepfix::wordrules::groups("devices.receptacle_designations")
        .iter()
        .filter(|(_, said)| said.iter().any(|w| words.contains(*w)))
        .map(|(d, _)| *d)
        .collect()
}

/// Run the devices stage: detect devices, symbols and counts (MUST 1, 4, 9-11).
/// MUST 9: count then "anything not counted?" with leftover clusters.
/// MUST 10: learn foreign symbols. MUST 11: recount after learning.
/// Leave out of `devices` the switches read on plans of a trade whose plans draw no switches (a
/// sheet whose discipline is not one of the electrical plans' disciplines, the shared symbol
/// library's `plan_disciplines`): the switches only a lighting or power plan draws (Q6707). A
/// device on a sheet of no known discipline stays. Returns how many were left out.
pub(super) fn drop_other_trade_switches(job: &GuidedJob, devices: &mut Vec<super::readers::ReadDevice>) -> usize {
    let electrical = super::symtable::plan_disciplines();
    // A sheet's trade as the devices stage takes it: its region's discipline, else classify's.
    let mut disciplines: BTreeMap<String, String> =
        job_sheet_refs(job).iter().map(|r| (sheet_key(&r.number), r.discipline.trim().to_ascii_uppercase())).filter(|(_, d)| !d.is_empty()).collect();
    for r in job.sheet_regions.iter().filter(|r| !r.discipline.trim().is_empty()) {
        disciplines.insert(sheet_key(&r.number), r.discipline.trim().to_ascii_uppercase());
    }
    let before = devices.len();
    devices.retain(|dv| {
        let kind = if dv.kind.trim().is_empty() { super::readers::device_kind(&dv.tag) } else { dv.kind.trim() };
        let sheet = sheet_key(dv.sheet.split('/').next().unwrap_or(&dv.sheet));
        kind != "switch" || disciplines.get(&sheet).or_else(|| disciplines.get(&sheet_key(&dv.sheet))).is_none_or(|d| electrical.contains(d))
    });
    before.saturating_sub(devices.len())
}

pub(super) fn run_devices(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    // Load sheets so the drawing has PDF-SYM block inserts from pdfnative symbol detection.
    ensure_sheets_loaded(s, job)?;

    let mut results = json!({});
    let mut total_items = 0usize;
    let mut reader_errors = Vec::new();

    // ── Primary source: PDF-SYM block inserts (pdfnative-rw2 symbol detection) ──
    // After pdfimport, repeated symbol clusters become block inserts named PDF-SYM-N
    // with a TAG attribute holding the nearby device-mark text.
    // Device types come from the sheets' legends and schedules (plus the marks every set
    // uses); notes, sheet numbers, keynotes, switch legs and dimensions never count.
    // The submittals' product types, read once: device types too.
    if !job.submittals.is_empty() && job.submittal_types.is_empty() {
        let started = web_time::Instant::now();
        let marks = super::submittals::product_marks(s, &job.submittals);
        (job.submittal_types, job.luminaire_types, job.wall_luminaire_types) = (marks.types, marks.ceiling, marks.wall);
        progress_line(&format!(
            "  submittal product types (device types too): {} in {:.1} s",
            job.submittal_types.join(", "),
            started.elapsed().as_secs_f64()
        ));
    }
    // The sheet map: what the sheets' callouts point at, where the enlarged plans sit. Its bubbles
    // are no devices (a bubble's sheet reference reads like a circuit).
    let links = job_links(s, job);
    // The census reads which enlarged views have a level off the job's sheet map (Q6700).
    if let Some(l) = &links {
        job.links = Some(super::printset::links_summary(l));
    }
    let bubbles: Vec<([f64; 2], f64, String, String)> =
        links.iter().flat_map(|l| l.callouts.iter()).map(|c| (c.at, c.radius, c.detail.clone(), c.target_sheet.clone())).collect();
    let mut census = device_census(s, job, &bubbles, &[]);
    census_questions(s, job, &mut census, links, &bubbles, &mut results)?;
    // Tags are identities: a device another sheet of its level shows at the same spot (once the
    // sheets are put onto the level's plan by the door and room numbers they share) is counted
    // once.
    let merged = device_identity(s, job, &mut census);
    if merged > 0 {
        results["identity"] = json!({"devices_merged": merged});
    }
    // The plumbing plans' fixture tags no schedule row lists, built by their letters (Q6878):
    // devices this stage reads and counts like the rest (Q6916), so the model's fixtures and the
    // stage's count are one reading. Not a mark the set's read schedules, legends or equipment
    // name, nor one read as a device already.
    let plan_tags = plan_tag_devices(s, job, &census)?;
    if !plan_tags.fixtures.is_empty() || !plan_tags.left.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for r in &plan_tags.rows.rows {
            *by.entry(r.fixture.to_ascii_lowercase()).or_default() += 1;
        }
        progress_line(&format!(
            "  plumbing fixture tags no schedule row is read for, named by their letters ({TAG_PREFIX_BASIS}; inferred): {} tags {by:?}; letters a plan's note names: {:?}; fixtures {}, tags left out {}",
            plan_tags.rows.rows.len(),
            plan_tags.rows.noted,
            plan_tags.fixtures.len(),
            plan_tags.left.len()
        ));
        results["plan_tag_fixtures"] = json!({
            "tags": plan_tags.rows.rows.iter().map(|r| json!({"tag": r.tag, "fixture": r.fixture})).collect::<Vec<_>>(),
            "fixtures": plan_tags.fixtures.len(),
            "left_out": plan_tags.left.len(),
            "made": "inferred",
        });
    }
    for dv in &plan_tags.fixtures {
        *census.by_type.entry(dv.tag.clone()).or_default() += 1;
    }
    census.placed.extend(plan_tags.fixtures);
    job.plan_tag_fixtures = plan_tags.rows.to_job();
    job.plan_tag_left = plan_tags.left;
    results["circuit_tagged_symbols"] = json!(census.circuit);
    results["circuit_tagged_retyped"] = json!(census.retyped);
    results["luminaires_by_mark_alone"] = json!(census.lone_marks);
    results["luminaires_by_bare_mark"] = json!(census.bare_marks);
    if !census.inner_labels.is_empty() {
        results["luminaires_by_mark_beside_inner_lettering"] =
            json!({"by_lettering": census.inner_labels, "mark_symbols_left_out_as_copies": census.inner_label_copies});
        progress_line(&format!(
            "  luminaires typed by the schedule mark printed by their symbol, the lettering inside it an attribute: {:?}; symbols made of those marks over the same drawing left out as copies: {}",
            census.inner_labels, census.inner_label_copies
        ));
    }
    let not_devices: usize = census.not_device.values().sum();
    results["non_device_tags"] = json!(not_devices);
    results["device_types"] = json!({
        "legend_tables": census.legend_tables,
        "legend_types": census.legend_types,
        "legend_samples": census.legend_samples,
        "untagged_symbols": census.untagged,
        "not_devices": census.not_device,
        "unlisted_repeated": census.unlisted.iter().map(|(t, u)| (t.clone(), json!(u.count))).collect::<serde_json::Map<String, Value>>(),
    });
    let sym_count: usize = census.by_type.values().sum();
    if sym_count > 0 || !census.unlisted.is_empty() {
        total_items += sym_count;
        let items: Vec<Value> =
            census.by_type.iter().map(|(tag, &count)| json!({"tag": tag, "type": tag, "count": count, "source": "pdf_symbol"})).collect();
        let by_type: serde_json::Map<String, Value> = census.by_type.iter().map(|(k, v)| (k.clone(), json!(*v))).collect();
        // Unlisted tags printed again and again: ask which device each is, with a crop.
        let mut unlisted: Vec<(&String, &UnlistedTag)> = census.unlisted.iter().collect();
        unlisted.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(b.0)));
        let crop_dir = super::jobtemp::dir(&job.id).join("device-tags");
        let unknowns: Vec<Value> = unlisted
            .iter()
            .enumerate()
            .map(|(i, (tag, u))| {
                let crop =
                    if i < MAX_TAG_CROPS { tag_crop(s, u.at, u.span, u.handles.first().map(String::as_str), &crop_dir, tag, &u.sheet) } else { None };
                json!({"description": tag, "tag": tag, "count": u.count, "at": u.at, "sheet": u.sheet, "handles": u.handles, "crop_path": crop})
            })
            .collect();
        results["devices"] = json!({
            "items": items,
            "count": sym_count,
            "by_type": by_type,
            "unknowns": unknowns,
            "source": "pdf_symbol_blocks",
        });
    }

    // A switch is a lighting or power plan's (Q6707): an `S` printed on another trade's plan (a
    // mechanical or plumbing plan's supply, sensor or note mark) is no switch.
    let other_trade_switches = drop_other_trade_switches(job, &mut census.placed);
    if other_trade_switches > 0 {
        results["switch_marks_on_other_trades_plans"] = json!(other_trade_switches);
        progress_line(&format!("  switch marks on other trades' plans (not electrical plans: no switch there), left out: {other_trade_switches}"));
    }
    // Every confirmed device goes in the model on its sheet's level (MUST 1): now when there is
    // a building model, and again by the bim_build stage after it drafts the spec.
    job.devices = census.placed.clone();
    // The devices each sheet gave, by kind (Q6885): a lighting plan that yields receptacles shows.
    let by_sheet = devices_by_sheet(&job.devices);
    if !by_sheet.is_empty() {
        progress_line(&format!("  devices read by sheet and kind: {}", Value::Object(by_sheet.clone())));
        results["devices_by_sheet"] = Value::Object(by_sheet);
    }
    job.enlarged_left_out = std::mem::take(&mut census.enlarged_left_out);
    // Read again: the last build's placement of the devices no longer holds (Q6645).
    job.device_placement = None;
    let has_model = s.doc().is_ok_and(|d| d.building_spec.as_deref().is_some_and(|t| !t.trim().is_empty()));
    results["model"] = if job.devices.is_empty() {
        json!({"inserted": 0})
    } else if has_model {
        super::readers::place_devices(s, &job.devices, "guided job").unwrap_or_else(|e| json!({"inserted": 0, "why_not": e.to_string()}))
    } else {
        json!({"inserted": 0, "pending": job.devices.len(), "why_not": "no building model yet: the bim_build stage puts them in after drafting it"})
    };
    devices_schedules_and_readers(s, job, &mut results, &mut total_items, &mut reader_errors, &census, sym_count)?;
    device_class_checks(job, &mut results, &census)?;

    job.audit(
        "stage_run",
        "pipeline",
        None,
        Some(StageName::Devices),
        Some(json!({"total_items": total_items, "reader_errors": reader_errors.len()})),
    );
    Ok(results)
}

/// The marks no legend lists asked about (with crops), the sheets' links' bubbles read again (a step
/// of [`run_devices`]).
fn census_questions(
    s: &mut Session,
    job: &mut GuidedJob,
    census: &mut DeviceCensus,
    links: Option<cadaddy_mepfix::printlinks::SheetLinks>,
    bubbles: &[([f64; 2], f64, String, String)],
    results: &mut Value,
) -> Result<()> {
    // Marks the loaded sheets' legends don't list may be a luminaire schedule's on a sheet the
    // drawing doesn't hold (the set's electrical schedules sheet): read those, and count again
    // when they list any. The marks are a symbol's tag, or lettering the electrical plans print
    // again and again by plain linework (`LA-1` over `P1-6` by a rectangle drawn loose, Q6639).
    let unread: Vec<&String> = census.unread_marks.iter().filter(|(_, n)| **n >= MIN_UNREAD_MARK_REPEATS).map(|(t, _)| t).collect();
    if !census.unlisted.is_empty() || !unread.is_empty() || !census.stray.is_empty() {
        let plan_tags: BTreeSet<String> = census
            .by_type
            .keys()
            .chain(census.unlisted.keys())
            .chain(census.stray.iter())
            .chain(unread.iter().copied())
            .map(|t| t.trim().to_ascii_uppercase())
            .collect();
        let unloaded = schedule_legends_on(&unloaded_schedule_pages(job), &plan_tags);
        let listed: Vec<&String> = census
            .unlisted
            .keys()
            .chain(census.stray.iter())
            .chain(unread.iter().copied())
            .filter(|t| unloaded.iter().any(|(_, l)| l.types.contains(t.trim().to_ascii_uppercase().as_str())))
            .collect();
        if !unloaded.is_empty() {
            progress_line(&format!(
                "  luminaire schedules and legends on sheets not loaded: {} on {:?}; the plans' unlisted marks they list: {:?}",
                unloaded.len(),
                unloaded.iter().map(|(n, _)| n.as_str()).collect::<BTreeSet<_>>(),
                listed
            ));
        }
        if !listed.is_empty() {
            results["schedules_not_loaded"] = schedule_legends_json(&unloaded);
            *census = device_census(s, job, &bubbles, &unloaded);
        }
    }
    // Inside a registered enlarged plan's boundary its sheet is the authority: its devices move
    // onto the overall plan there, and the overall plan's own copies there are left out.
    if let Some(links) = links {
        let summary = super::printset::links_summary(&links);
        results["links"] = summary.clone();
        job.links = Some(summary);
        let registered: Vec<String> = links
            .enlarged
            .iter()
            .filter(|e| e.registered)
            .take(MAX_UNREGISTERED_LISTED)
            .map(|e| {
                let scale = e.scale.map(|k| format!(" at {k}x")).unwrap_or_default();
                format!("{} view {} \"{}\" onto {} by {}{scale}", e.sheet, e.detail, e.title.trim(), e.overall_sheet, e.method)
            })
            .collect();
        if !registered.is_empty() {
            progress_line(&format!("  enlarged views registered onto their overall plans: {}", registered.join("; ")));
        }
        let (moved, dropped) = enlarged_authority(job, &links, census);
        if moved + dropped > 0 {
            results["enlarged_devices"] = json!({"moved_onto_overall_plans": moved, "overall_copies_left_out": dropped});
        }
        let unplaced = unregistered_enlarged(job, &links);
        if !unplaced.is_empty() {
            results["enlarged_unregistered"] = json!(unplaced);
        }
    }
    Ok(())
}

/// The schedules read for device marks, the window types off the sheets, the MEP, conduit and gear
/// readers run, and the finding when the electrical plans gave no devices (a step of
/// [`run_devices`]).
fn devices_schedules_and_readers(
    s: &mut Session,
    job: &mut GuidedJob,
    results: &mut Value,
    total_items: &mut usize,
    reader_errors: &mut Vec<String>,
    census: &DeviceCensus,
    sym_count: usize,
) -> Result<()> {
    // ── Secondary: schedules.read for device marks in schedule tables ──
    // Each sheet's frame goes with it: its title block and border are never schedule rows.
    let frames: Vec<Value> = job.sheet_regions.iter().map(|r| json!({"rect": r.rect, "area": r.area, "title_block": r.title_block})).collect();
    let params = if frames.is_empty() { json!({}) } else { json!({"sheets": frames}) };
    match s.execute("schedules.read", &params) {
        Ok(v) => {
            if let Some(items) = v.get("items").and_then(Value::as_array) {
                *total_items += items.len();
            }
            results["schedules"] = v;
        }
        Err(e) => {
            reader_errors.push(format!("schedules.read: {e}"));
        }
    }
    // The window types on the sheets the drawing doesn't hold (Q6711): a window schedule sheet,
    // a graphical schedule or storefront elevations are no plans, so the job never loaded them
    // and every window took the default 5'-0" height. Each is read again off its file; its window
    // rows go after the plans' own (a mark a plan sheet's schedule types keeps that row).
    let typed = window_types_off_sheets(job, s.doc().ok());
    if !typed.is_empty() {
        let rows: usize = typed.iter().map(|t| t.get("rows").and_then(Value::as_array).map_or(0, Vec::len)).sum();
        let list: Vec<String> = typed
            .iter()
            .map(|t| {
                format!(
                    "{} ({}, {} rows)",
                    t.get("title").and_then(Value::as_str).unwrap_or(""),
                    t.get("from").and_then(Value::as_str).unwrap_or(""),
                    t.get("rows").and_then(Value::as_array).map_or(0, Vec::len)
                )
            })
            .collect();
        progress_line(&format!("  window types and door schedules read off sheets the drawing doesn't hold: {rows} rows: {}", list.join("; ")));
        if !results.get("schedules").is_some_and(Value::is_object) {
            results["schedules"] = json!({"schedules": [], "tags": []});
        }
        if let Some(a) = results.get_mut("schedules").and_then(|v| v.get_mut("schedules")).and_then(Value::as_array_mut) {
            a.extend(typed);
        } else {
            results["schedules"]["schedules"] = Value::Array(typed);
        }
    }

    // ── Tertiary: existing readers (may be stubs but call them for completeness) ──
    for (cmd, key) in [("mep.read_devices", "mep_devices"), ("conduit.read", "conduit"), ("gear.read", "gear")] {
        match s.execute(cmd, &json!({})) {
            Ok(v) => {
                if let Some(items) = v.get("items").and_then(Value::as_array) {
                    *total_items += items.len();
                }
                if results.get(key).is_none() {
                    results[key] = v;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                reader_errors.push(format!("{cmd}: {msg}"));
                results[key] = json!({"error": msg});
            }
        }
    }

    // MUST 1: No empty success — 0 devices found is a finding. On electrical plans no device
    // symbol at all is one too, and always asked.
    let e_plans = plan_sheets(job, "E");
    // The question is about devices: plumbing fixtures read off a plan (its schedule's tubs and
    // lavatories) are the plumbing trade's, and say nothing of the electrical devices (Q6829).
    let fixtures = census.placed.iter().filter(|dv| plumbing_kind(dv)).count().min(sym_count);
    let (device_syms, device_items) = (sym_count - fixtures, total_items.saturating_sub(fixtures));
    let no_symbols = device_syms == 0 && census.unlisted.is_empty() && !e_plans.is_empty();
    if device_items == 0 || no_symbols {
        let mut msg = if reader_errors.is_empty() {
            "Devices stage found 0 devices on all sheets".to_string()
        } else {
            format!("Devices stage found 0 devices; reader errors: {}", reader_errors.join("; "))
        };
        if fixtures > 0 {
            msg.push_str(&format!(" ({fixtures} plumbing fixtures read, no other device)"));
        }
        job.add_finding(
            StageName::Devices,
            &msg,
            "No E-sheets found in the project or readers returned empty; check that classify tagged electrical sheets",
            4,
            vec!["Check that classify identified E-discipline sheets".into(), "Try mep.read_devices directly".into()],
            None,
            false,
        );
        let qid = job.next_qid(StageName::Devices);
        if !e_plans.is_empty() {
            // Asked when someone is there; its default ("no devices") builds the model with no
            // devices, listed in the findings, so an unattended job assumes it (Q6668).
            job.always_ask.insert(qid.clone());
            job.assume_in_auto.insert(qid.clone());
        }
        let q = Question {
            id: qid,
            stage: StageName::Devices,
            question: if e_plans.is_empty() {
                "No devices detected. Are there device symbols on the electrical sheets?".into()
            } else {
                format!("No device symbols counted on the electrical plans ({}). Are there devices on them?", e_plans.join(", "))
            },
            why: "The device reader found 0 items; the takeoff needs device counts".into(),
            choices: vec!["There should be devices — re-check".into(), "No devices on these sheets".into()],
            evidence: zero_evidence(&e_plans),
            default: Some("No devices on these sheets".into()),
            answer_schema: Some(json!({"type": "string"})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Devices) {
            st.completeness.push(q);
        }
    }
    Ok(())
}

/// The devices' completeness by class (every class the plans should show, with the questions and
/// findings when one is missing), and samples of the devices read to verify (a step of
/// [`run_devices`]).
fn device_class_checks(job: &mut GuidedJob, results: &mut Value, census: &DeviceCensus) -> Result<()> {
    // MUST 9: Completeness checkpoints per device class.
    let device_classes = [
        ("duplex_receptacle", "duplex receptacles"),
        ("gfci", "GFCI receptacles"),
        ("ef", "exhaust fans"),
        ("light", "light fixtures"),
        ("switch", "switches"),
        ("data", "data outlets"),
        ("fire_alarm", "fire alarm devices"),
    ];

    if let Some(devices) = results.get("devices") {
        // Collect unlisted tag names for "they are drawn as <tag>" choices.
        let unlisted_tags: Vec<String> = census.unlisted.keys().take(10).cloned().collect();
        for (class_key, class_label) in &device_classes {
            let count = devices.get("by_type").and_then(|bt| bt.get(*class_key)).and_then(Value::as_u64).unwrap_or(0);
            // MUST 9: Always ask — even for 0 ("I counted 0 X — anything not counted?").
            // Build choices: "count is complete", "none on this sheet", or "they are drawn as <tag>"
            // for each unlisted tag, plus "there are uncounted devices".
            let mut choices = vec!["Count is complete".into()];
            if count == 0 {
                choices.push("None on these sheets".into());
            }
            for tag in &unlisted_tags {
                choices.push(format!("They are drawn as '{tag}'"));
            }
            choices.push("There are uncounted devices".into());
            let qid = job.next_qid(StageName::Devices);
            let q = Question {
                id: qid,
                stage: StageName::Devices,
                question: format!("I counted {count} {class_label}. Are there any {class_label} I did not count?",),
                why: format!("Completeness checkpoint for {class_label}"),
                choices,
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({
                        "class": class_key,
                        "count": count,
                        "legend_entry": census.legend_types.contains(*class_key),
                    })),
                    handles: Vec::new(),
                    // MUST 9: tiled_crops with every counted item boxed.
                    tiled_crops: devices
                        .get("tiled_crops")
                        .and_then(|tc| tc.get(*class_key))
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()),
                    // MUST 9: leftover clusters that might be uncounted.
                    leftovers: devices.get("unknowns").and_then(Value::as_array).map_or_else(Vec::new, |unknowns| {
                        unknowns
                            .iter()
                            .take(10)
                            .map(|u| LeftoverCandidate {
                                description: u.get("description").and_then(Value::as_str).unwrap_or("?").to_string(),
                                crop_path: u.get("crop_path").and_then(Value::as_str).map(String::from),
                                at: u.get("at").and_then(|a| {
                                    let arr = a.as_array()?;
                                    Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                                }),
                                sheet: u.get("sheet").and_then(Value::as_str).map(String::from),
                                count: u.get("count").and_then(Value::as_u64).unwrap_or(1) as usize,
                            })
                            .collect()
                    }),
                }),
                default: Some("Count is complete".into()),
                answer_schema: None,
                answer: None,
                answered_by: None,
                answered_at: None,
                kind: QuestionKind::Completeness,
            };
            job.add_question_to_worklist(&q);
            if let Some(st) = job.stage_mut(StageName::Devices) {
                st.completeness.push(q);
            }
        }

        // MUST 10: Unknown/foreign symbols — ask to learn them, with choices from the legend.
        // Q6021 MUST 2: never create a question with empty text; skip symbols with no tag.
        if let Some(unknowns) = devices.get("unknowns").and_then(Value::as_array) {
            for unk in unknowns.iter().take(MAX_QUESTIONS_PER_STAGE) {
                let desc = unk.get("description").and_then(Value::as_str).unwrap_or("");
                // Q6021 MUST 2: skip if the description/tag is empty or whitespace-only.
                if desc.trim().is_empty() {
                    continue;
                }
                let count = unk.get("count").and_then(Value::as_u64).unwrap_or(1);
                let tagged = unk.get("tag").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty());
                let sheet = unk.get("sheet").and_then(Value::as_str).map(String::from);
                // Build choices: legend device types (near-matching first, then the rest),
                // plus non-device and skip.
                let mut choices: Vec<String> = Vec::new();
                let desc_lower = desc.to_ascii_lowercase();
                // Near-matches first: types whose name shares a prefix or substring with the tag.
                let mut near: Vec<&String> = Vec::new();
                let mut rest: Vec<&String> = Vec::new();
                for lt in &census.legend_types {
                    let lt_lower = lt.to_ascii_lowercase();
                    if lt_lower.contains(&desc_lower) || desc_lower.contains(&lt_lower) {
                        near.push(lt);
                    } else {
                        rest.push(lt);
                    }
                }
                for lt in near.iter().take(8) {
                    choices.push(lt.to_string());
                }
                for lt in rest.iter().take(12usize.saturating_sub(choices.len())) {
                    choices.push(lt.to_string());
                }
                choices.push("a window/door/room/equipment tag (not a device)".into());
                choices.push("skip".into());
                let qid = job.next_qid(StageName::Devices);
                let q = Question {
                    id: qid,
                    stage: StageName::Devices,
                    question: if tagged {
                        format!("Unknown symbol tag '{desc}' printed by {count} symbols, but no legend or schedule lists it — which device is it?")
                    } else {
                        format!("Unknown symbol: '{desc}' found {count} time(s) — which device is it?")
                    },
                    why: if tagged {
                        "Device types come from the legend and schedules; answering adds this tag's symbols to the count".into()
                    } else {
                        "Foreign/unknown symbol not matched to any library entry; learning it adds to future counts".into()
                    },
                    choices,
                    evidence: Some(QuestionEvidence {
                        crop_png_path: unk.get("crop_path").and_then(Value::as_str).map(String::from),
                        // Q6021 MUST 2: always include the sheet reference.
                        sheet: sheet.clone(),
                        at: unk.get("at").and_then(|a| {
                            let arr = a.as_array()?;
                            Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                        }),
                        values: Some(json!({"description": desc, "count": count, "sheet": sheet})),
                        handles: unk
                            .get("handles")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                            .unwrap_or_default(),
                        tiled_crops: None,
                        leftovers: Vec::new(),
                    }),
                    default: Some("skip".into()),
                    answer_schema: Some(
                        json!({"type": "object", "properties": {"device_type": {"type": "string"}, "symbol_name": {"type": "string"}}}),
                    ),
                    answer: None,
                    answered_by: None,
                    answered_at: None,
                    kind: QuestionKind::Completeness,
                };
                job.add_question_to_worklist(&q);
                if let Some(st) = job.stage_mut(StageName::Devices) {
                    st.completeness.push(q);
                }
            }
        }
    }

    // Verify samples for detected devices.
    if let Some(devices) = results.get("devices")
        && let Some(items) = devices.get("items").and_then(Value::as_array)
    {
        for item in items.iter().take(MAX_VERIFY_SAMPLES) {
            let dev_type = item.get("type").and_then(Value::as_str).unwrap_or("?");
            let tag = item.get("tag").and_then(Value::as_str).unwrap_or("?");
            let qid = job.next_qid(StageName::Devices);
            let q = Question {
                id: qid,
                stage: StageName::Devices,
                question: format!("Device '{tag}' detected as {dev_type} — type right?"),
                why: "Verify sample: spot-checking device detection".into(),
                choices: vec!["Correct".into(), "Wrong type".into(), "Not a device".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: item.get("at").and_then(|a| {
                        let arr = a.as_array()?;
                        Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                    }),
                    values: Some(item.clone()),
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
            if let Some(st) = job.stage_mut(StageName::Devices) {
                st.verify.push(q);
            }
        }
    }
    Ok(())
}

/// What [`plan_symbols`] did (Q6484): the devices it found on the plans, the table's counts per
/// row and per sheet, the plans it searched, the plain outlines left out for want of a second
/// cue, the copies of devices read already, the legend rows no plan draws, the questions it
/// asked, the table's changes and size, and whether its time ran out.
#[derive(Default)]
pub(super) struct PlanSymbols {
    pub(super) added: Vec<super::readers::ReadDevice>,
    pub(super) report: super::symtable::Report,
    pub(super) sheets: usize,
    pub(super) uncued: usize,
    pub(super) read_already: usize,
    pub(super) known_not_devices: usize,
    /// Copies of power or fire alarm drawings on a low-voltage plan: its background, not devices.
    pub(super) other_trade: usize,
    /// Copies of a shared-library drawing with a luminaire schedule's mark printed by them:
    /// luminaires of that type, whatever the library calls the drawing (Q6701).
    pub(super) by_schedule_mark: usize,
    /// Copies on an overall plan inside a registered enlarged plan's boundary of a device the
    /// enlarged plan shows there: the enlarged plan is the authority there, its devices counted
    /// already (Q6767, [`enlarged_copies`]).
    pub(super) enlarged_authority: usize,
    /// Those copies by kind and overall plan (`receptacle on E-101`).
    pub(super) enlarged_by: BTreeMap<String, usize>,
    pub(super) zero_rows: Vec<String>,
    pub(super) asked: usize,
    pub(super) calibrated: usize,
    pub(super) entries: usize,
    pub(super) timed_out: bool,
    /// Copies typed by their legend's key printed by them (fix-lv-keyed-marks-beside-drawing).
    pub(super) keyed: usize,
    /// Copies whose circuit is the label a leader from it ends on them by, the copies whose
    /// circuit is the label nearest them (no leader), and the circuit labels on the plans searched
    /// that named no device: none of these copies took them, no leader of theirs ends on a device
    /// and no device read already carries their circuit (Q6884).
    pub(super) circuits_by_leader: usize,
    pub(super) circuits_by_distance: usize,
    pub(super) circuit_labels_unread: usize,
}

/// Whether a device read already is a copy's of a symbol table entry of `kind` by its kind: the
/// same kind, or receptacles both (a duplex and a quad, a GFCI).
fn same_symbol_kind(read: &str, kind: &str) -> bool {
    read.eq_ignore_ascii_case(kind) || (read.contains("receptacle") && kind.contains("receptacle"))
}

/// Enlarged views a sheet's symbol search takes in beside the part of the sheet it reads, at most.
const MAX_EXTRA_VIEWS: usize = 40;

/// How near an enlarged view's device of its kind an overall plan's copy found by its drawing is
/// to be that device, feet (Q6873: "about 1 ft", with the view's registration a little off).
pub(super) const ENLARGED_COPY_FT: f64 = 1.5;

/// The overall plans' copies of the devices a registered enlarged view shows (Q6767, Q6873): a
/// device [`plan_symbols`] found inside the view's boundary on its overall plan is dropped as a
/// copy only where the view shows a device of the same kind ([`copy_kinds`]: of its trade, as two
/// readers may name one symbol otherwise) within [`ENLARGED_COPY_FT`] of it
/// (one the devices stage moved there, or one found by its drawing on the view and put there by
/// its fit). A kind the view doesn't show, or a spot where it shows none, keeps the overall plan's
/// device: a plan registered as another's enlarged view never takes a whole sheet's devices with
/// it. Counted by sheet and kind.
pub(super) fn enlarged_copies(job: &mut GuidedJob, views: &[EnlargedCopyView], typical: &TypicalMarks, upf: f64, out: &mut PlanSymbols) {
    if views.is_empty() || out.added.is_empty() {
        return;
    }
    let tol = ENLARGED_COPY_FT * upf;
    let near = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= tol;
    // (the device left out: the one it is, its kind)
    let mut gone: BTreeMap<usize, (String, String)> = BTreeMap::new();
    // Each view's devices on its overall plan: (kind, where, handle).
    let mut shown: Vec<Vec<(String, [f64; 2], String)>> = vec![Vec::new(); views.len()];
    for (v, list) in views.iter().zip(shown.iter_mut()) {
        let own = |sheet: &str| cadaddy_mepfix::printlinks::norm_sheet(sheet.split('/').next().unwrap_or(sheet)) == v.sheet;
        // The view's devices the devices stage read and moved onto the overall plan.
        for dv in job.devices.iter().chain(typical.added.iter()).filter(|dv| own(&dv.sheet) && v.covers(&v.overall, dv.at)) {
            list.push((super::unitmarks::kind_of(dv), dv.at, dv.handle.clone()));
        }
        for dv in &out.added {
            if let Some(at) = v.place(&dv.sheet, dv.at) {
                list.push((super::unitmarks::kind_of(dv), at, dv.handle.clone()));
            }
        }
    }
    for (i, dv) in out.added.iter().enumerate() {
        let kind = super::unitmarks::kind_of(dv);
        let gap = |at: &[f64; 2]| (at[0] - dv.at[0]).hypot(at[1] - dv.at[1]);
        let of = views
            .iter()
            .zip(&shown)
            .filter(|(v, _)| v.covers(&dv.sheet, dv.at))
            .flat_map(|(_, list)| list.iter())
            .filter(|(k, at, h)| copy_kinds(k, &kind) && *h != dv.handle && near(at, &dv.at))
            .min_by(|a, b| gap(&a.1).total_cmp(&gap(&b.1)));
        if let Some((_, _, h)) = of {
            gone.insert(i, (h.clone(), kind));
        }
    }
    if gone.is_empty() {
        return;
    }
    for (i, (of, kind)) in &gone {
        let Some(dv) = out.added.get(*i) else { continue };
        let why = format!("an enlarged plan shows this {kind} at its spot: the overall plan's copy on {} is left out", dv.sheet);
        fate(job, &dv.handle, MarkFate::duplicate(kind, of, &why));
        out.enlarged_authority += 1;
        *out.enlarged_by.entry(format!("{kind} on {}", dv.sheet)).or_default() += 1;
        if let Some(c) = out.report.by_sheet.get_mut(&dv.sheet) {
            c[1] = c[1].saturating_sub(1);
        }
    }
    let mut i = 0usize;
    out.added.retain(|_| {
        let keep = !gone.contains_key(&i);
        i += 1;
        keep
    });
}

/// A device read already on a sheet, as [`plan_symbols`] matches its copies to it: where it is,
/// its mark, its kind, and whether a copy was taken for it.
pub(super) struct ReadMark {
    pub(super) at: [f64; 2],
    pub(super) tag: String,
    pub(super) kind: String,
    /// The circuit it was read with (a receptacle read from its circuit label: that label).
    pub(super) circuit: String,
    /// The symbol block it was read from (upper-case hex), if any.
    pub(super) handle: String,
    pub(super) taken: bool,
}

/// The device read already that a copy of `e` found at `at` (`size` big) is: the nearest one no
/// other copy took, of the entry's kind or marked with its lettering, within a tag's reach.
/// Whether a symbol table entry is a low-voltage device's: not a fire alarm device, and its legend
/// row is in a low-voltage table, its kind is a low-voltage outlet's
/// ([`super::keynotes::lv_kind`]), or it is a communications or audio-visual appliance (a camera,
/// an access point, a speaker).
pub(super) fn low_voltage_entry(e: &super::symtable::Entry) -> bool {
    // A fire alarm device (an alarm, a detector) is the fire alarm plans' even when a low-voltage
    // table lists it.
    let fire_alarm = matches!(e.ifc.as_str(), "IfcAlarm" | "IfcSensor");
    !fire_alarm
        && (e.low_voltage || super::keynotes::lv_kind(&e.kind) || matches!(e.ifc.as_str(), "IfcCommunicationsAppliance" | "IfcAudioVisualAppliance"))
}

pub(super) fn read_mark_for<'a>(marks: &'a mut [ReadMark], e: &super::symtable::Entry, at: [f64; 2], size: f64) -> Option<&'a mut ReadMark> {
    let reach = super::symtable::TAG_REACH * size;
    marks
        .iter_mut()
        .filter(|m| {
            !m.taken
                && (m.kind == e.kind
                    || e.letters.iter().any(|l| l.trim().eq_ignore_ascii_case(&m.tag))
                    || e.keys.iter().any(|k| k.mark.eq_ignore_ascii_case(&m.tag)))
        })
        .map(|m| ((m.at[0] - at[0]).hypot(m.at[1] - at[1]), m))
        .filter(|(d, _)| d.is_finite() && *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

/// The device read already from a circuit label that a copy of `e` found at `at` is (Q6707): the
/// nearest one no other copy took within `reach`, of the entry's kind (a receptacle of any kind
/// for a receptacle's copy), read with the label `label` the copy takes as its circuit; with
/// none (its label is printed farther off than the copy's own reach), read with any label.
pub(super) fn read_by_label<'a>(
    marks: &'a mut [ReadMark],
    e: &super::symtable::Entry,
    at: [f64; 2],
    label: Option<&str>,
    reach: f64,
) -> Option<&'a mut ReadMark> {
    let label = label.map(|l| l.trim().to_ascii_uppercase());
    let receptacle = |k: &str| k.contains("receptacle");
    marks
        .iter_mut()
        .filter(|m| {
            !m.taken
                && !m.circuit.is_empty()
                && label.as_ref().is_none_or(|l| m.circuit == *l)
                && (m.kind == e.kind || (receptacle(&m.kind) && receptacle(&e.kind)))
        })
        .map(|m| ((m.at[0] - at[0]).hypot(m.at[1] - at[1]), m))
        .filter(|(d, _)| d.is_finite() && *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

/// A device read from a circuit label is a copy's within this many of the copy's sizes (the label
/// is within three of them, and the device is put by its label).
pub(super) const LABEL_READ_REACH: f64 = 4.0;

/// A luminaire type a mark printed on a plan names: its kind (`luminaire`, `wall luminaire`) and
/// the document that lists it.
pub(super) struct ScheduledMark {
    pub(super) kind: &'static str,
    pub(super) source: String,
}

/// The luminaire types the set lists, by mark (upper case) (Q6701): its fixture schedules' rows
/// (on `pages`, the sheets its legends may be on) and its lighting submittals' types.
pub(super) fn scheduled_luminaire_marks(pages: &[(String, cadaddy_doc::Drawing)], job: &GuidedJob) -> BTreeMap<String, ScheduledMark> {
    let (types, _) = fixture_schedule(pages, &|_| true, &plan_device_tags(job));
    let wall = |m: &str| job.wall_luminaire_types.iter().any(|w| w.trim().eq_ignore_ascii_case(m));
    let kind_of = |m: &str| if wall(m) { "wall luminaire" } else { "luminaire" };
    let mut out: BTreeMap<String, ScheduledMark> = types
        .iter()
        .map(|t| t.tag.trim().to_ascii_uppercase())
        .zip(types.iter().map(|t| format!("{}: {} {}", t.source, t.tag.trim(), t.description.trim()).trim().to_string()))
        .filter(|(m, _)| !m.is_empty())
        .map(|(m, source)| (m.clone(), ScheduledMark { kind: kind_of(&m), source }))
        .collect();
    for m in job
        .luminaire_types
        .iter()
        .chain(&job.wall_luminaire_types)
        .map(|m| cadaddy_walk3d::marks::bare_mark(m).to_ascii_uppercase())
        .filter(|m| !m.is_empty())
    {
        let source = format!("lighting submittal: {m}");
        out.entry(m.clone()).or_insert(ScheduledMark { kind: kind_of(&m), source });
    }
    out
}

/// The luminaire schedule's mark a symbol's import gave it (Q6701): the `TAG` of the block the
/// PDF import made of its drawing, the mark printed by it.
pub(super) fn tagged_mark_of<'a>(
    d: &cadaddy_doc::Drawing,
    handles: &[u64],
    scheduled: &'a BTreeMap<String, ScheduledMark>,
) -> Option<(String, &'a ScheduledMark)> {
    handles.iter().take(MAX_TAGGED_HANDLES).find_map(|h| {
        let e = d.entity(cadaddy_doc::Handle(*h))?;
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { return None };
        ins.attribs.iter().filter(|a| a.tag.eq_ignore_ascii_case("TAG")).find_map(|a| {
            let mark = cadaddy_walk3d::marks::bare_mark(&a.text.value).to_ascii_uppercase();
            scheduled.get(&mark).map(|m| (mark, m))
        })
    })
}

/// The marks a sheet's symbol blocks carry as their `TAG` (the PDF import puts the mark printed by
/// a repeated drawing there, sometimes into a neighbour's block): each a text where it is printed,
/// with the handle of the symbol block carrying it (upper-case hex).
pub(super) fn tag_texts_of_blocks(d: &cadaddy_doc::Drawing) -> Vec<(cadaddy_mepfix::sheet_facts::TextItem, String)> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Insert(ins) => Some((ins, e.handle.hex().to_ascii_uppercase())),
            _ => None,
        })
        .flat_map(|(ins, h)| ins.attribs.iter().filter(|a| a.tag.eq_ignore_ascii_case("TAG") && !a.invisible).map(move |a| (a, h.clone())))
        .filter(|(a, _)| a.text.height.is_finite() && a.text.height > 0.0 && !a.text.value.trim().is_empty())
        .take(MAX_SHEET_TEXTS)
        .map(|(a, h)| {
            (
                cadaddy_mepfix::sheet_facts::TextItem {
                    value: a.text.value.trim().to_string(),
                    at: a.text.insert.xy(),
                    height: a.text.height,
                    rotation: a.text.rotation,
                },
                h,
            )
        })
        .collect()
}

/// A symbol's objects looked at for its import's tag, at most.
pub(super) const MAX_TAGGED_HANDLES: usize = 16;

/// The luminaire schedule's mark each shared-library copy on a sheet is printed with (Q6701), by
/// its place among `hits`: the mark its own symbol block carries (the import's `TAG`), else a
/// scheduled mark whose lettering is within a tag's reach of it, one mark to one copy, the
/// nearest pairs first (heads along a track each have their mark beside them, a neighbour's a
/// little further off); a copy left with no mark of its own takes the nearest one (a mark
/// printed once for a pair). An entry known by its lettering (a switch's `S`) is what its
/// lettering says, and the set's own legend drawings are what their rows say: neither looks.
/// With each mark, the symbol block whose `TAG` it is when it is one (Q6887: the copy is then
/// that block's device, which the devices stage may have read already).
pub(super) fn library_copy_marks<'a>(
    d: &cadaddy_doc::Drawing,
    hits: &[super::symtable::Hit],
    entries: &[super::symtable::Entry],
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    sheet: &cadaddy_doc::Drawing,
    scheduled: &'a BTreeMap<String, ScheduledMark>,
) -> BTreeMap<usize, CopyMark<'a>> {
    let mut out: BTreeMap<usize, CopyMark<'a>> = BTreeMap::new();
    if scheduled.is_empty() {
        return out;
    }
    let eligible: Vec<usize> = (0..hits.len())
        .filter(|i| {
            hits.get(*i)
                .and_then(|h| entries.get(h.entry))
                .is_some_and(|e| e.status() == "derived" && e.kind != "not_device" && e.letters.is_empty() && !e.strokes.is_empty())
        })
        .collect();
    let mut open: Vec<usize> = Vec::new();
    for i in eligible {
        match hits.get(i).and_then(|h| tagged_mark_of(d, &h.handles, scheduled)) {
            Some((mark, m)) => {
                out.insert(i, (mark, m, None));
            }
            None => open.push(i),
        }
    }
    if open.is_empty() {
        return out;
    }
    // The scheduled marks printed on the sheet: its lettering and its symbol blocks' tags.
    let tags = tag_texts_of_blocks(sheet);
    let marks: Vec<(String, (cadaddy_geom::Vec2, cadaddy_geom::Vec2), f64, Option<&String>)> = texts
        .iter()
        .map(|t| (t, None))
        .chain(tags.iter().map(|(t, h)| (t, Some(h))))
        .take(MAX_SHEET_TEXTS)
        .filter_map(|(t, block)| {
            // (A mark printed in quotes or brackets is the mark inside them, Q6745.)
            let mark = cadaddy_walk3d::marks::bare_mark(&t.value).to_ascii_uppercase();
            scheduled.contains_key(&mark).then(|| (mark, text_box(t), t.height, block))
        })
        .collect();
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for &i in &open {
        let Some(h) = hits.get(i) else { continue };
        for (j, (_, b, height, _)) in marks.iter().enumerate() {
            let gap = box_gap((h.at, h.at), *b);
            if gap.is_finite() && gap <= super::symtable::TAG_REACH * h.size.max(1e-9).max(*height) && pairs.len() < MAX_MARK_PAIRS {
                pairs.push((gap, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let take = |i: usize, j: usize, out: &mut BTreeMap<usize, CopyMark<'a>>| {
        if let Some((mark, _, _, block)) = marks.get(j)
            && let Some(m) = scheduled.get(mark)
        {
            out.insert(i, (mark.clone(), m, block.cloned()));
        }
    };
    for &(_, i, j) in &pairs {
        if !out.contains_key(&i) && used.insert(j) {
            take(i, j, &mut out);
        }
    }
    // No mark of its own left: the nearest (pairs are nearest first).
    for &(_, i, j) in &pairs {
        if !out.contains_key(&i) {
            take(i, j, &mut out);
        }
    }
    out
}

/// A shared-library copy's mark ([`library_copy_marks`]): the mark, its schedule's row, and the
/// symbol block whose `TAG` it is, if it is one.
pub(super) type CopyMark<'a> = (String, &'a ScheduledMark, Option<String>);

/// Copy-and-mark pairs within reach weighed on one sheet, at most.
pub(super) const MAX_MARK_PAIRS: usize = 200_000;

/// Plan sheets searched for the symbol table's drawings, at most, and for how long (the rest are
/// said); questions about drawings nothing explains, at most, each repeating this often or more.
pub(super) const MAX_SYMBOL_SHEETS: usize = 600;
pub(super) const SYMBOL_SEARCH_SECS: f64 = 300.0;
pub(super) const MAX_SYMBOL_QUESTIONS: usize = 8;
pub(super) const MIN_SYMBOL_REPEATS: usize = 3;
/// Pieces of one sheet looked at, at most; parts of one symbol block of a plan, at most.
pub(super) const MAX_SYMBOL_PIECES: usize = 200_000;
pub(super) const MAX_SYMBOL_INSERT_PARTS: usize = 2_048;
/// A view a plan sheet's detail or schedule takes up: less than this share of the sheet (more is
/// the sheet's plan whatever its title says).
pub(super) const NOT_PLAN_VIEW_SHARE: f64 = 0.5;
/// What a question about a drawing nothing explains begins with.
pub(super) const SYMBOL_QUESTION: &str = "Unexplained symbol: ";
/// The answer to one that makes its drawing no device.
pub(super) const NOT_A_DEVICE: &str = "not a device";
/// A learned rule's key for an answered drawing (its shape follows).
pub(super) const SYMBOL_RULE: &str = "symdraw:";

/// A sheet's drawing units per paper inch, when the import knows its scale.
pub(super) fn sheet_paper_unit(d: &cadaddy_doc::Drawing, job: &GuidedJob, sheet: &str) -> Option<f64> {
    let key = sheet_key(sheet);
    let k = super::perceive::units_per_inch(d);
    job.sheet_scales.iter().find(|sc| sheet_key(&sc.sheet) == key).map(|sc| sc.scale * k).filter(|u| u.is_finite() && *u > 0.0)
}

/// A sheet's width (its region's), drawing units.
pub(super) fn sheet_width(job: &GuidedJob, sheet: &str) -> Option<f64> {
    let key = sheet_key(sheet);
    job.sheet_regions.iter().find(|r| sheet_key(&r.number) == key).map(|r| r.rect[2] - r.rect[0]).filter(|w| w.is_finite() && *w > 0.0)
}

/// The answers' drawings, as table entries (`symdraw:` rules).
pub(super) fn answered_symbols(job: &GuidedJob) -> Vec<super::symtable::Entry> {
    job.rules
        .iter()
        .filter_map(|r| {
            let sig = r.key.strip_prefix(SYMBOL_RULE)?;
            let v: Value = serde_json::from_str(&r.value).ok()?;
            let kind = v.get("kind").and_then(Value::as_str)?.trim().to_string();
            let strokes: Vec<super::symtable::Stroke> = serde_json::from_value(v.get("strokes")?.clone()).ok()?;
            let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in sig.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            let name =
                v.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| kind.replace('_', " "), str::to_string);
            Some(super::symtable::Entry {
                id: format!("answer:{h:016x}"),
                name,
                kind,
                strokes,
                text_h: num("text_h").unwrap_or(0.0),
                upi: num("upi"),
                sheet_w: num("sheet_w"),
                origin: "answer".into(),
                source: format!("answer {}", r.from_question),
                confirmed: v.get("by").and_then(Value::as_str).filter(|b| *b == "user").map_or("agent", |_| "user").into(),
                ..super::symtable::Entry::default()
            })
        })
        .collect()
}

/// A symbol copy no entry explains: its signature, where, its size, its handles, its strokes, its
/// sheet's units and its span (for asking about it).
type SymbolCopy = (String, cadaddy_geom::Vec2, f64, Vec<u64>, Vec<super::symtable::Stroke>, super::symtable::SheetUnits, Option<(u64, u64)>);

/// The set's symbol table on every plan (Q6484). The table — the shared library `lib`, then the
/// set's legend rows (`pages`) and its answers — is made and kept in the drawing; an answer's
/// drawing not in the library yet goes into it (`promote_to`, the settings folder's). Then every
/// plan of the trades whose sheets draw devices (not its legend and schedule tables, its title
/// block, or its typical-room views, whose marks [`typical_view_marks`] reads) is searched for
/// every entry that is on: each copy is a device of the entry's kind at its sheet point, unless a
/// device was read there already. A drawing that repeats on the plans and that nothing explains
/// is asked about once (with a crop): its answer is learned and the build finds every copy.
pub(super) fn plan_symbols(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    typical: &TypicalMarks,
    lib: &[(super::symtable::LibSymbol, bool)],
    promote_to: Option<&std::path::Path>,
) -> Result<PlanSymbols> {
    let clock = web_time::Instant::now();
    let mut out = PlanSymbols::default();
    // The table: the library, the legends' rows, the answers.
    let (templates, _) = legend_templates(pages);
    let wrapped = wrapped_note_lines(pages);
    let keyed = legend_keyed_lines(pages);
    let legend: Vec<super::symtable::LegendDrawing> = {
        let d = s.doc()?;
        templates
            .iter()
            .filter(|tp| !wrapped.contains(&(tp.sheet.clone(), tp.row.trim().to_string())) && !super::symtable::line_type_row(&tp.row))
            .map(|tp| super::symtable::LegendDrawing {
                sheet: tp.sheet.clone(),
                row: tp.row.clone(),
                kind: tp.kind.clone(),
                ifc: tp.ifc.clone(),
                strokes: tp.pieces().iter().map(super::symtable::Stroke::of).collect(),
                letters: tp.letters.clone(),
                text_h: tp.text_h(),
                upi: sheet_paper_unit(d, job, &tp.sheet),
                sheet_w: sheet_width(job, &tp.sheet),
                low_voltage: tp.low_voltage,
                keys: row_keys(&keyed, &tp.sheet, &tp.row),
            })
            .collect()
    };
    let mut table = super::symtable::stored(s.doc()?);
    // The symbols' answers, and the legend symbols the sheet answers read off their pictures
    // (Q6836).
    let mut answers = answered_symbols(job);
    answers.extend(super::sheetanswers::symbol_entries(s.doc()?, job));
    out.calibrated = super::symtable::calibrate(&mut table, lib, &legend, &answers);
    if let Some(dir) = promote_to {
        let fresh: Vec<super::symtable::Entry> =
            table.entries.iter().filter(|e| e.origin == "answer" && !e.promoted && e.kind != "not_device").cloned().collect();
        for e in fresh {
            match super::symtable::promote(dir, &e) {
                Ok((path, _)) => super::symtable::promoted(&mut table, &e.id, super::symtable::JOB, &path),
                Err(why) => progress_line(&format!("  symbol table: {} not put into the shared library: {why}", e.id)),
            }
        }
    }
    out.entries = table.entries.len();
    super::symtable::keep(s.doc_mut()?, &table).map_err(|e| bad("bim_build", format!("symbol table: {e}")))?;
    // The luminaire types the set's fixture schedules and lighting submittals list, by mark.
    let scheduled = scheduled_luminaire_marks(pages, job);
    // The plans.
    let d = s.doc()?;
    let disciplines = super::symtable::plan_disciplines();
    let fire_alarm = fire_alarm_sheets(job);
    let sheet_numbers = job_sheet_numbers(job);
    // The devices stage's decisions stand (Q6920): the devices it kept and the overall plans'
    // copies of an enlarged view's it left out are read already, by their symbols and their spots.
    let read_handles: BTreeSet<String> =
        job.devices.iter().chain(&job.enlarged_left_out).map(|dv| dv.handle.to_ascii_uppercase()).filter(|h| !h.is_empty()).collect();
    let mut read: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
    for dv in &job.enlarged_left_out {
        read.entry(sheet_key(&dv.sheet)).or_default().push(dv.at);
    }
    // The devices read already, by sheet: where each is, its mark and its kind, and whether a
    // copy found by its drawing was taken for it.
    let mut read_marks: BTreeMap<String, Vec<ReadMark>> = BTreeMap::new();
    for dv in job.devices.iter().chain(typical.added.iter()) {
        read.entry(sheet_key(&dv.sheet)).or_default().push(dv.at);
        let kind = if dv.kind.trim().is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.trim().to_string() };
        read_marks.entry(sheet_key(&dv.sheet)).or_default().push(ReadMark {
            at: dv.at,
            tag: dv.tag.trim().to_ascii_uppercase(),
            kind,
            circuit: dv.circuit.trim().to_ascii_uppercase(),
            handle: dv.handle.trim().to_ascii_uppercase(),
            taken: false,
        });
    }
    // The luminaires put at their tags for want of a drawing (Q6906), by sheet: each one the
    // drawing this search finds typed by its tag is (moved onto it, once).
    let mut at_mark: BTreeMap<String, Vec<(usize, String, [f64; 2])>> = BTreeMap::new();
    for (i, dv) in job.devices.iter().enumerate() {
        if let Some(p) = dv.label_at.filter(|_| dv.spot.starts_with(AT_MARK_SPOT)) {
            at_mark.entry(sheet_key(&dv.sheet)).or_default().push((i, dv.tag.trim().to_ascii_uppercase(), p));
        }
    }
    let mut onto_drawing: BTreeMap<usize, ([f64; 2], String, String)> = BTreeMap::new();
    // Each drawing nothing explained: its copies (sheet, middle, size, handles, its pieces and
    // its sheet's units).
    type Copy = SymbolCopy;
    let mut unexplained: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
    let mut hits_by_entry: BTreeMap<usize, usize> = BTreeMap::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    let refs = job_sheet_refs(job);
    let authority = enlarged_copy_views(job);
    // The set's panel schedules, a stacked circuit label is checked by (Q6884): read when a plan
    // prints one.
    let mut panel_rows: Option<super::circuit_labels::PanelRows> = None;
    // Each sheet once, whole (a sheet of several views is a region per view).
    for sh in refs.iter().map(|r| super::printmep::SheetRef { view: None, ..r.clone() }) {
        let sh = &sh;
        let key = sheet_key(&sh.number);
        let number = sh.number.split('/').next().unwrap_or(&sh.number).trim().to_string();
        let discipline = sh.discipline.trim().to_ascii_uppercase();
        if !matches!(sh.kind.as_str(), "plan" | "enlarged_plan")
            || !disciplines.contains(&discipline)
            || fire_alarm.contains(&number.to_ascii_uppercase())
            || !done.insert(key.clone())
        {
            continue;
        }
        if out.sheets >= MAX_SYMBOL_SHEETS || clock.elapsed().as_secs_f64() > SYMBOL_SEARCH_SECS {
            out.timed_out = true;
            break;
        }
        plan_symbols_sheet(
            job,
            sh,
            key,
            number,
            discipline,
            &mut out,
            d,
            &table,
            &scheduled,
            &sheet_numbers,
            &read_handles,
            &mut read,
            &mut read_marks,
            &at_mark,
            &mut onto_drawing,
            &mut unexplained,
            &mut hits_by_entry,
            &authority,
            &mut panel_rows,
            typical,
        )?;
    }
    for (i, (at, name, mark)) in onto_drawing {
        if let Some(dv) = job.devices.get_mut(i) {
            dv.at = at;
            dv.notes.retain(|(k, v)| !(k == "confidence" && v == "unsure"));
            dv.spot = format!("at the {name} drawing the symbol table found on {} typed by its mark {mark} printed by it", dv.sheet);
        }
    }
    enlarged_copies(job, &authority, typical, 12.0 * super::perceive::units_per_inch(d), &mut out);
    // The legend rows no plan draws.
    for (i, e) in table.entries.iter().enumerate() {
        if e.origin == "legend" && !e.off && !hits_by_entry.contains_key(&i) {
            out.zero_rows.push(e.source.clone());
        }
    }
    // A drawing that repeats and that nothing explains: one question for all its copies.
    let known: BTreeSet<String> = table.entries.iter().map(|e| super::symtable::signature(&e.strokes)).filter(|sg| !sg.is_empty()).collect();
    let asked: BTreeSet<String> = job
        .stages
        .iter()
        .flat_map(|st| &st.questions)
        .filter(|q| q.question.starts_with(SYMBOL_QUESTION))
        .filter_map(|q| q.evidence.as_ref()?.values.as_ref()?.get("signature")?.as_str().map(str::to_string))
        .collect();
    let mut repeats: Vec<(&String, &Vec<Copy>)> = unexplained
        .iter()
        .filter(|(sig, v)| v.len() >= MIN_SYMBOL_REPEATS && !sig.is_empty() && !known.contains(*sig) && !asked.contains(*sig))
        .collect();
    repeats.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(b.0)));
    let mut kinds: Vec<String> = table.entries.iter().filter(|e| e.kind != "not_device").map(|e| e.kind.clone()).collect();
    kinds.sort();
    kinds.dedup();
    let crop_dir = super::jobtemp::dir(&job.id).join("symbols");
    for (sig, copies) in repeats.into_iter().take(MAX_SYMBOL_QUESTIONS) {
        let Some((sheet, at, _, handles, strokes, units, span)) = copies.first() else { continue };
        let mut sheets: BTreeMap<&str, usize> = BTreeMap::new();
        for c in copies {
            *sheets.entry(c.0.as_str()).or_default() += 1;
        }
        let on: Vec<String> = sheets.iter().map(|(sh, n)| format!("{n} on {sh}")).collect();
        let first = handles.first().map(|h| cadaddy_doc::Handle(*h).hex());
        let crop = span.and_then(|sp| tag_crop(s, [at.x, at.y], sp, first.as_deref(), &crop_dir, "symbol", sheet));
        let mut choices: Vec<String> = kinds.iter().take(20).cloned().collect();
        choices.push(NOT_A_DEVICE.into());
        choices.push("skip".into());
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "{SYMBOL_QUESTION}this drawing is on the plans {} times ({}) and no legend row or library symbol is it: which object is it? (answer a kind, or {{kind, name}}; \"{NOT_A_DEVICE}\" if it is none)",
                copies.len(),
                on.join(", ")
            ),
            why: "Every symbol on a plan is an object: one answer classifies all its copies on the set, and the drawing goes into the shared symbol library".into(),
            choices,
            evidence: Some(QuestionEvidence {
                crop_png_path: crop,
                sheet: Some(sheet.clone()),
                at: Some([at.x, at.y]),
                values: Some(json!({
                    "signature": sig,
                    "count": copies.len(),
                    "sheets": on,
                    "strokes": strokes,
                    "text_h": units.lettering_h,
                    "upi": units.upi,
                    "sheet_w": units.width,
                })),
                handles: handles.iter().map(|h| cadaddy_doc::Handle(*h).hex()).collect(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("skip".into()),
            answer_schema: Some(json!({"type": "object", "properties": {"kind": {"type": "string"}, "name": {"type": "string"}}})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::BimBuild) {
            st.questions.push(q);
        }
        out.asked += 1;
        if let Some(c) = out.report.by_sheet.get_mut(sheet) {
            c[2] += 1;
        }
    }
    Ok(out)
}

/// One plan sheet searched for the symbol table's symbols: its plan area (views not plans, the
/// tables and title block left out), its pieces and rings, the hits with their labels and leaders
/// made devices, the copies no entry explains kept for asking (a step of [`plan_symbols`]).
fn plan_symbols_sheet(
    job: &mut GuidedJob,
    sh: &super::printmep::SheetRef,
    key: String,
    number: String,
    discipline: String,
    out: &mut PlanSymbols,
    d: &cadaddy_doc::Drawing,
    table: &super::symtable::Table,
    scheduled: &BTreeMap<String, ScheduledMark>,
    sheet_numbers: &BTreeSet<String>,
    read_handles: &BTreeSet<String>,
    read: &mut BTreeMap<String, Vec<[f64; 2]>>,
    read_marks: &mut BTreeMap<String, Vec<ReadMark>>,
    at_mark: &BTreeMap<String, Vec<(usize, String, [f64; 2])>>,
    onto_drawing: &mut BTreeMap<usize, ([f64; 2], String, String)>,
    unexplained: &mut BTreeMap<String, Vec<SymbolCopy>>,
    hits_by_entry: &mut BTreeMap<usize, usize>,
    authority: &[super::registration::EnlargedCopyView],
    panel_rows: &mut Option<super::circuit_labels::PanelRows>,
    typical: &TypicalMarks,
) -> Result<()> {
    out.sheets += 1;
    let low_voltage_plan = super::doc_objects::trade_of_discipline(&discipline) == "low voltage";
    let here = cadaddy_mepfix::printlinks::norm_sheet(&number);
    let sub = super::printmep::sheet_drawing(d, sh);
    let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
    let region = job.sheet_regions.iter().find(|r| sheet_key(&r.number) == key);
    let area = region.map_or(sh.rect, |r| r.area.unwrap_or(r.rect));
    let mut exclude: Vec<[f64; 4]> = symbol_table_rects(&texts);
    exclude.extend(symbol_list_rects(&texts));
    exclude.extend(region.and_then(|r| r.title_block));
    exclude.extend(typical.views.get(&key).into_iter().flatten().copied());
    // Its views that draw no devices in the building (a detail, a schedule, a riser), when
    // they are a part of the sheet.
    let sheet_area = ((sh.rect[2] - sh.rect[0]) * (sh.rect[3] - sh.rect[1])).abs();
    let mut not_plan: Vec<[f64; 4]> = Vec::new();
    for v in cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts) {
        if let Some(r) = v.region
            && super::symtable::not_a_plan_view(&v.title)
            && ((r[2] - r[0]) * (r[3] - r[1])).abs() < NOT_PLAN_VIEW_SHARE * sheet_area
        {
            not_plan.push(r);
        }
    }
    // The registered enlarged views of this sheet outside the part of it read (Q6873: a plan
    // sheet read in its overall plan's view only, beside it a detail of a part of the floor at
    // a larger scale that the overall plan calls out): searched too, their copies placed by the
    // view's fit.
    let within = |r: &[f64; 4], a: &[f64; 4]| {
        let w = (r[2].min(a[2]) - r[0].max(a[0])).max(0.0) * (r[3].min(a[3]) - r[1].max(a[1])).max(0.0);
        w >= 0.5 * ((r[2] - r[0]) * (r[3] - r[1])).abs()
    };
    // (Its title may call it a detail: it is a plan of that part all the same.)
    let reaches: Vec<[f64; 4]> =
        authority.iter().filter(|v| v.sheet == here && v.fit.is_some()).filter_map(|v| v.reach).take(MAX_EXTRA_VIEWS).collect();
    let overlaps = |r: &[f64; 4], a: &[f64; 4]| r[0] < a[2] && a[0] < r[2] && r[1] < a[3] && a[1] < r[3];
    not_plan.retain(|r| !reaches.iter().any(|x| overlaps(r, x)));
    let extra: Vec<[f64; 4]> = reaches.iter().copied().filter(|r| !within(r, &area)).collect();
    let extra_exclude: Vec<[f64; 4]> = exclude.iter().chain(&not_plan).copied().collect();
    exclude.extend(not_plan);
    let mut pieces: Vec<(super::unitmarks::Piece, u64)> = Vec::new();
    // Its rings (a circle, or a round outline of short sides), for the library's forms (Q6707).
    let mut rings: Vec<(cadaddy_geom::Vec2, f64, u64)> = Vec::new();
    for e in sub.model.iter() {
        if pieces.len() >= MAX_SYMBOL_PIECES {
            break;
        }
        let mut mine = Vec::new();
        match &e.kind {
            cadaddy_doc::EntityKind::Insert(_) => {
                if read_handles.contains(&e.handle.hex().to_ascii_uppercase()) {
                    continue;
                }
                // Every part of a symbol block (the import groups a symbol with the linework round
                // it: a receptacle may be its 80th part, Q6707); the sheet's pieces stay capped.
                for part in super::modify::explode_kind(&sub, e).unwrap_or_default().iter().take(MAX_SYMBOL_INSERT_PARTS) {
                    super::unitmarks::pieces(&part.kind, &mut mine);
                    if let Some((c, r)) = super::symtable::ring_of(&part.kind)
                        && rings.len() < MAX_SYMBOL_PIECES
                    {
                        rings.push((c, r, e.handle.0));
                    }
                }
            }
            k => {
                super::unitmarks::pieces(k, &mut mine);
                if let Some((c, r)) = super::symtable::ring_of(k)
                    && rings.len() < MAX_SYMBOL_PIECES
                {
                    rings.push((c, r, e.handle.0));
                }
            }
        }
        pieces.extend(mine.into_iter().map(|p| (p, e.handle.0)));
    }
    let mut heights: Vec<f64> =
        texts.iter().filter(|t| t.value.trim().chars().count() <= 6).map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
    heights.sort_by(f64::total_cmp);
    let units = super::symtable::SheetUnits {
        upi: sheet_paper_unit(d, job, &number),
        lettering_h: heights.get(heights.len() / 2).copied(),
        width: sh.rect[2] - sh.rect[0],
    };
    let mut scene = super::symtable::SheetScene {
        pieces,
        rings,
        texts,
        area,
        exclude,
        units,
        sheet_numbers: sheet_numbers.clone(),
        low_voltage_plan,
        tags: symbol_lettering(sub.model.iter().map(|e| &**e)),
    };
    let lettering_h = scene.units.lettering_h.unwrap_or(DEFAULT_MARK_HEIGHT);
    let mut found = super::symtable::search(&table, &scene);
    if !extra.is_empty() {
        let (main_area, main_exclude) = (scene.area, std::mem::replace(&mut scene.exclude, extra_exclude));
        let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
        for r in &extra {
            scene.area = *r;
            let more = super::symtable::search(&table, &scene);
            out.uncued += more.uncued;
            found.hits.extend(more.hits.into_iter().filter(|h| !inside(&main_area, h.at)));
        }
        scene.area = main_area;
        scene.exclude = main_exclude;
    }
    out.uncued += found.uncued;
    let counts = out.report.by_sheet.entry(number.clone()).or_default();
    counts[0] += found.hits.len();
    // The luminaire schedule's marks printed with the shared library's copies (a low-voltage
    // plan draws low-voltage devices: a letter by its outlet is the outlet's).
    let marked = if low_voltage_plan { BTreeMap::new() } else { library_copy_marks(d, &found.hits, &table.entries, &scene.texts, &sub, &scheduled) };
    // The sheet's circuit labels (Q6884): a text that is one, a panel's name over its number
    // (checked by the set's panel schedules); each one a leader from it ends on a copy (or on a
    // device read already) is that one's, whatever is nearer; the others each the nearest
    // device's within its reach, one label to one device.
    let circuit_of = |v: &str| circuit_text(v, &sheet_numbers);
    let mut labels = super::circuit_labels::sheet_labels(&scene.texts, circuit_of, &sheet_numbers, &super::circuit_labels::PanelRows::default());
    if labels.iter().any(|l| l.stacked) {
        let rows =
            panel_rows.get_or_insert_with(|| super::circuit_labels::PanelRows::of(&with_answered_panels(job, panel_schedules(&panel_pages(d, job)))));
        if !rows.is_empty() {
            labels = super::circuit_labels::sheet_labels(&scene.texts, circuit_of, &sheet_numbers, rows);
        }
    }
    let read_on_sheet: Vec<&ReadMark> = read_marks.get(&key).into_iter().flatten().collect();
    let (by_leader, bound, by_distance) = if labels.is_empty() || found.hits.is_empty() {
        (BTreeMap::new(), BTreeSet::new(), BTreeMap::new())
    } else {
        let leaders = super::circuit_labels::sheet_leaders(&sub, &scene.texts, lettering_h);
        // The copies (by their index), then the devices read already. A copy that is no
        // powered device (a known non-device, a low-voltage outlet not typed a luminaire by a
        // schedule's mark, any copy on a low-voltage plan: its own devices carry no circuit,
        // another trade's drawings on it are background) names no circuit: left out (no spot).
        let powered = |i: usize, h: &super::symtable::Hit| {
            !low_voltage_plan && table.entries.get(h.entry).is_some_and(|e| e.kind != "not_device" && (!e.low_voltage || marked.contains_key(&i)))
        };
        let nowhere = cadaddy_geom::Vec2::new(f64::NAN, f64::NAN);
        let spots: Vec<super::circuit_labels::Spot> = found
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| super::circuit_labels::Spot { at: if powered(i, h) { h.at } else { nowhere }, reach: h.size, circuit: None })
            .chain(read_on_sheet.iter().map(|m| super::circuit_labels::Spot {
                at: cadaddy_geom::Vec2::new(m.at[0], m.at[1]),
                reach: 0.0,
                circuit: (!m.circuit.is_empty()).then(|| m.circuit.clone()),
            }))
            .collect();
        let (to, bound) = super::circuit_labels::by_leader(&labels, &scene.texts, &leaders, &spots);
        let near = super::circuit_labels::by_distance(&labels, &spots, &to, &bound);
        (to, bound, near)
    };
    let named: BTreeSet<usize> = by_leader.values().chain(by_distance.values()).copied().collect();
    let read_circuits: BTreeSet<String> = read_on_sheet.iter().map(|m| m.circuit.clone()).filter(|c| !c.is_empty()).collect();
    // The copies taken on this sheet so far: where, and the objects drawing them.
    let mut taken_here: Vec<([f64; 2], Vec<u64>)> = Vec::new();
    for (hit_i, hit) in found.hits.iter().enumerate() {
        plan_symbols_hit(
            job,
            sh,
            &key,
            &number,
            hit_i,
            hit,
            out,
            table,
            read,
            read_marks,
            at_mark,
            onto_drawing,
            hits_by_entry,
            &labels,
            &by_leader,
            &by_distance,
            &mut taken_here,
            &marked,
            lettering_h,
            low_voltage_plan,
            &reaches,
        );
    }
    // The plan's circuit labels that named no device (Q6884): in the part of it searched, none
    // of its copies took one, no leader of it ends on a device and no device read already
    // carries its circuit.
    let inside = |p: cadaddy_geom::Vec2, r: &[f64; 4]| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    out.circuit_labels_unread += labels
        .iter()
        .enumerate()
        .filter(|(li, l)| {
            inside(l.at, &scene.area)
                && !scene.exclude.iter().any(|r| inside(l.at, r))
                && !bound.contains(li)
                && !named.contains(li)
                && !read_circuits.contains(&l.circuit.to_ascii_uppercase())
        })
        .count();
    for c in found.clusters {
        let list = unexplained.entry(c.signature.clone()).or_default();
        if list.len() < 200 {
            list.push((number.clone(), c.at, c.size, c.handles, c.strokes, units, sh.span));
        }
    }
    Ok(())
}

/// One hit of the symbol table on a plan sheet: a device of its entry's kind with its label and
/// leader, unless it is no device, another trade's, read already or a library copy's (a step of
/// [`plan_symbols_sheet`]).
fn plan_symbols_hit<'a>(
    job: &mut GuidedJob,
    sh: &super::printmep::SheetRef,
    key: &str,
    number: &str,
    hit_i: usize,
    hit: &super::symtable::Hit,
    out: &mut PlanSymbols,
    table: &super::symtable::Table,
    read: &mut BTreeMap<String, Vec<[f64; 2]>>,
    read_marks: &mut BTreeMap<String, Vec<ReadMark>>,
    at_mark: &BTreeMap<String, Vec<(usize, String, [f64; 2])>>,
    onto_drawing: &mut BTreeMap<usize, ([f64; 2], String, String)>,
    hits_by_entry: &mut BTreeMap<usize, usize>,
    labels: &[super::circuit_labels::Label],
    by_leader: &BTreeMap<usize, usize>,
    by_distance: &BTreeMap<usize, usize>,
    taken_here: &mut Vec<([f64; 2], Vec<u64>)>,
    marked: &BTreeMap<usize, CopyMark<'a>>,
    lettering_h: f64,
    low_voltage_plan: bool,
    reaches: &[[f64; 4]],
) {
    let Some(e) = table.entries.get(hit.entry) else { return };
    *hits_by_entry.entry(hit.entry).or_default() += 1;
    *out.report.by_row.entry(e.id.clone()).or_default().entry(number.to_string()).or_default() += 1;
    if e.kind == "not_device" {
        out.known_not_devices += 1;
        return;
    }
    // A low-voltage plan draws the low-voltage devices; a power or fire alarm drawing on it
    // is its background (those plans count it).
    if low_voltage_plan && !low_voltage_entry(e) {
        out.other_trade += 1;
        return;
    }
    let at = [hit.at.x, hit.at.y];
    let reach = hit.size.max(1e-9);
    let near = |p: &[f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) <= reach;
    // Inside a registered enlarged view (Q6873) a device read there is this copy only when
    // it is of its kind (the view prints equipment tags and notes by its receptacles), and a
    // copy taken already is this one only when it is about here and drawn by the same
    // objects (the view draws two receptacles side by side, nearly touching; the import may
    // keep a few symbols in one block).
    let in_view = reaches.iter().any(|x| at[0] >= x[0] && at[0] <= x[2] && at[1] >= x[1] && at[1] <= x[3]);
    let read_here = if in_view {
        taken_here.iter().any(|(p, hs)| near(p) && hit.handles.iter().any(|h| hs.contains(h)))
            || read_marks.get(key).is_some_and(|v| v.iter().any(|m| same_symbol_kind(&m.kind, &e.kind) && near(&m.at)))
    } else {
        read.get(key).is_some_and(|v| v.iter().any(near))
    };
    if read_here {
        out.read_already += 1;
        return;
    }
    // A device read by its mark printed by this copy (a switch's `S`: the devices stage
    // puts it at its symbol, a tag's reach off its lettering): that device, once.
    if let Some(m) = read_marks.get_mut(key).and_then(|v| read_mark_for(v, e, at, reach)) {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    // A copy whose mark is a symbol block's tag the devices stage read as a device (Q6887: a
    // track head drawn beside its tagged symbol, the tag the head's mark): that device, once.
    if let Some((_, _, Some(block))) = marked.get(&hit_i)
        && let Some(m) = read_marks.get_mut(key).and_then(|v| v.iter_mut().find(|m| !m.taken && m.handle == *block))
    {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    // A shared-library drawing with a luminaire schedule's mark printed by it (Q6701): a
    // luminaire of that type. The library only says what the drawing looks like; the
    // printed mark and its schedule row say what it is (a track head drawn like the
    // library's data outlet is the schedule's track head).
    let typed = marked.get(&hit_i).map(|(mark, m, _)| (mark.clone(), *m));
    // A luminaire put at the mark that types this copy: this copy is its drawing.
    if let Some((mark, _)) = &typed
        && let Some(&(i, _, _)) = at_mark.get(key).into_iter().flatten().find(|(i, tag, p)| {
            tag == mark && !onto_drawing.contains_key(i) && (p[0] - at[0]).hypot(p[1] - at[1]) <= AT_MARK_DRAWING_H * reach.max(lettering_h)
        })
    {
        onto_drawing.insert(i, (at, e.name.clone(), mark.clone()));
        out.read_already += 1;
        return;
    }
    let low_voltage = e.low_voltage && typed.is_none();
    // Its circuit (Q6884): the label a leader from it ends on this copy by; else the label
    // nearest it within its reach no leader ties elsewhere, one label to one device
    // (`A-22`, `P1-22`; a panel's name printed over its circuit's number, `A` over `22`).
    let leader = if low_voltage { None } else { by_leader.get(&hit_i).and_then(|li| labels.get(*li)) };
    let near = if low_voltage || leader.is_some() { None } else { by_distance.get(&hit_i).and_then(|li| labels.get(*li)) };
    // A receptacle the devices stage read from the copy's circuit label (put by the label,
    // farther off than the symbol's reach); with no label by the copy, one read from a label
    // printed farther off: this copy, once (Q6707).
    let label: Option<(String, f64)> = leader.or(near).map(|l| (l.circuit.clone(), l.h));
    if !low_voltage
        && let Some(m) = read_marks.get_mut(key).and_then(|v| {
            read_by_label(v, e, at, label.as_ref().map(|l| l.0.as_str()), LABEL_READ_REACH * reach.max(label.as_ref().map_or(0.0, |l| l.1)))
        })
    {
        m.taken = true;
        out.read_already += 1;
        return;
    }
    read.entry(key.to_string()).or_default().push(at);
    taken_here.push((at, hit.handles.clone()));
    if typed.is_some() {
        out.by_schedule_mark += 1;
    }
    let circuit = match (leader, near) {
        (Some(l), _) => {
            out.circuits_by_leader += 1;
            Some(l.circuit.clone())
        }
        (None, Some(l)) => {
            out.circuits_by_distance += 1;
            Some(l.circuit.clone())
        }
        (None, None) => None,
    };
    let level = job.level_at(at).map_or_else(|| sh.level.clone(), |r| r.level.clone());
    let mut drawn_as = if e.origin == "legend" { e.name.clone() } else { format!("{} ({})", e.name, e.source) };
    let derived = (e.status() == "derived" && typed.is_none()).then(|| {
        format!("derived: the shared symbol library's {} drawing found on {number} ({}); no document of this set lists it", e.name, hit.cue)
    });
    // The key of its legend printed by it (`C`, `W/B`): its keyed line's type.
    // (A keyed row of its kind's, when its own row keys none.)
    let key = hit.key.as_ref().and_then(|m| {
        e.keys.iter().chain(table.entries.iter().filter(|o| o.kind.eq_ignore_ascii_case(&e.kind)).flat_map(|o| o.keys.iter())).find(|k| k.mark == *m)
    });
    if let Some(k) = key {
        drawn_as = format!("{drawn_as}, its type by the key {} printed by it", k.mark);
    }
    // What it is: the printed mark's type, else the table entry's kind.
    let (tag, kind, kind_source, ifc, status, shown_as, cue) = match &typed {
        Some((mark, m)) => {
            drawn_as = format!("{drawn_as}, its type by the mark {mark} printed by it");
            (
                mark.clone(),
                m.kind.to_string(),
                m.source.clone(),
                "IfcLightFixture".to_string(),
                "documented",
                String::new(),
                "a fixture schedule's mark by it",
            )
        }
        None => match key {
            Some(k) => (
                k.mark.clone(),
                e.kind.clone(),
                format!("{} {}: {} {}", k.sheet, k.table, k.mark, k.line).trim().to_string(),
                e.ifc.clone(),
                "documented",
                e.shown_as.clone(),
                hit.cue,
            ),
            None => (e.kind.to_ascii_uppercase(), e.kind.clone(), e.source.clone(), e.ifc.clone(), e.status(), e.shown_as.clone(), hit.cue),
        },
    };
    let handle = hit.handles.first().map(|h| cadaddy_doc::Handle(*h).hex()).unwrap_or_default();
    // Its first stroke is the object; the others are strokes of that one symbol.
    for (i, h) in hit.handles.iter().enumerate() {
        let f = if i == 0 {
            MarkFate::object(&kind, &format!("a copy of the symbol table's {} ({})", e.name, e.source))
        } else {
            MarkFate::duplicate(&kind, &handle, &format!("a stroke of the symbol {handle} draws (the symbol table's {})", e.name))
        };
        fate(job, &cadaddy_doc::Handle(*h).hex(), f);
    }
    out.added.push(super::readers::ReadDevice {
        tag,
        at,
        sheet: number.to_string(),
        level,
        circuit: circuit.unwrap_or_default(),
        handle,
        kind,
        kind_source,
        ifc_class: ifc,
        derived: derived.unwrap_or_default(),
        symbol: Some(super::readers::SymbolFacts {
            entry: e.id.clone(),
            status: status.into(),
            as_drawn: super::symtable::signature(&hit.drawn),
            drawn_as,
            shown_as,
            drawn_at: at,
            turn: hit.turn,
            cue: cue.into(),
        }),
        ..super::readers::ReadDevice::default()
    });
    // Its keyed line's mounting (`CEILING MOUNTED DOME`, `WALL MOUNTED 8' TO 10' AFF`).
    if let (Some(k), Some(dv)) = (key, out.added.last_mut()) {
        let row = cadaddy_mepfix::device_types::LegendRow { table: k.table.clone(), description: k.line.clone() };
        legend_mounting(dv, &k.sheet, &row);
        out.keyed += 1;
    }
    if let Some(c) = out.report.by_sheet.get_mut(number) {
        c[1] += 1;
    }
}

/// The legends' description lines that carry on a note from the line over them (a note no
/// device is: `LOWER CASE LETTERING INDICATES ... (I.E. CONNECT LIGHT` over `FIXTURE TO SWITCH
/// LEG "A")`): by sheet and words. Their words name no device of their own, whatever they say.
pub(super) fn wrapped_note_lines(pages: &[(String, cadaddy_doc::Drawing)]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for tb in legend_tables(&texts) {
            let mut rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = tb.rows.clone();
            rows.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            // Each line under a note (or under a line of one) within a line's spacing.
            let mut in_note = false;
            for w in rows.windows(2) {
                let [above, line] = w else { continue };
                let h = above.height.max(line.height).max(1e-9);
                let note = in_note || legend_kind(&above.value).is_none();
                in_note = note && (above.at.y - line.at.y) <= WRAPPED_LINE_H * h;
                if in_note {
                    out.insert((number.clone(), line.value.trim().to_string()));
                }
            }
        }
    }
    out
}

/// A description line this many of its heights under the one over it carries that one on.
pub(super) const WRAPPED_LINE_H: f64 = 1.7;

/// Learn a symbol question's answer: its drawing is that kind on this set (a `symdraw:` rule).
pub(super) fn learn_symbol_answer(job: &mut GuidedJob, q: &Question) {
    let Some(answer) = &q.answer else { return };
    let (kind, name) = match answer {
        Value::String(t) => (t.trim().to_string(), String::new()),
        Value::Object(o) => (
            o.get("kind").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            o.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        ),
        _ => return,
    };
    if kind.is_empty() || kind.eq_ignore_ascii_case("skip") {
        return;
    }
    let kind =
        if kind.eq_ignore_ascii_case(NOT_A_DEVICE) { "not_device".to_string() } else { kind.chars().take(120).collect::<String>().replace(' ', "_") };
    let Some(v) = q.evidence.as_ref().and_then(|e| e.values.as_ref()) else { return };
    let Some(sig) = v.get("signature").and_then(Value::as_str) else { return };
    let rule = json!({
        "kind": kind,
        "name": name,
        "strokes": v.get("strokes").cloned().unwrap_or(Value::Null),
        "text_h": v.get("text_h").cloned().unwrap_or(Value::Null),
        "upi": v.get("upi").cloned().unwrap_or(Value::Null),
        "sheet_w": v.get("sheet_w").cloned().unwrap_or(Value::Null),
        "by": q.answered_by.clone().unwrap_or_default(),
    });
    job.learn_rule(&format!("{SYMBOL_RULE}{sig}"), &rule.to_string(), &q.id, q.stage);
}

/// Two devices stamped into one room from different trades' plans within this of each other (feet)
/// and of one kind are one device.
pub(super) const TRADES_MERGE_FT: f64 = 2.0;

/// The keynotes the plans print by devices placed off the floor plans (each by its symbol): the
/// symbol nearest each marker on its sheet (within [`KEYNOTE_REACH`] of the list's numbers'
/// height) of a kind the note speaks of takes it:
/// - a note that makes a receptacle a piece of equipment's
///   ([`super::keynotes::equipment_receptacle`]) onto the receptacle (`keynote`);
/// - a note that asks something of the device at it ([`super::keynotes::device_requirements`])
///   onto the device (`keynotes`); a gang note onto every device within reach that shares a box,
///   with the key they share (`gang`).
///
/// How many devices took one, by sheet and note.
pub(super) fn keynoted_devices(
    d: &cadaddy_doc::Drawing,
    pages: &[(String, cadaddy_doc::Drawing)],
    lists: &mut [&mut [super::readers::ReadDevice]],
) -> BTreeMap<String, usize> {
    use super::keynotes;
    use cadaddy_geom::Vec2;
    let norm = |v: &str| cadaddy_mepfix::printlinks::norm_sheet(v.split('/').next().unwrap_or(v));
    // Each device's symbol: its sheet, its middle on the drawing (the sheets' own place), its kind.
    let mut symbols: BTreeMap<String, (String, Vec2, String)> = BTreeMap::new();
    for dv in lists.iter().flat_map(|l| l.iter()).take(MAX_STAMPED * 4) {
        if dv.handle.is_empty() || symbols.contains_key(&dv.handle) {
            continue;
        }
        let Some(e) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if !b.is_empty() {
            symbols.insert(dv.handle.clone(), (norm(&dv.sheet), b.center(), read_kind(dv)));
        }
    }
    let mut noted: BTreeMap<String, String> = BTreeMap::new();
    let mut asked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut gangs: BTreeMap<String, String> = BTreeMap::new();
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for (number, sub) in pages.iter().take(MAX_LEGEND_SHEETS * 2) {
        if symbols.is_empty() {
            break;
        }
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let lists_k = keynotes::lists(&texts);
        let speaks = |n: &keynotes::Note| keynotes::equipment_receptacle(&n.text).is_some() || device_note(&n.text).is_some();
        if !lists_k.iter().any(|l| l.notes.iter().any(speaks)) {
            continue;
        }
        let sheet = norm(number);
        let mine: Vec<(&String, Vec2, &String)> = symbols.iter().filter(|(_, (s, _, _))| *s == sheet).map(|(h, (_, c, k))| (h, *c, k)).collect();
        if mine.is_empty() {
            continue;
        }
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, &texts);
        for (li, list) in lists_k.iter().enumerate() {
            if !list.notes.iter().any(speaks) {
                continue;
            }
            let reach = KEYNOTE_REACH * list.number_h;
            for (num, at) in keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists_k, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
                let at = Vec2::new(at[0], at[1]);
                let cite = format!("{number} keynote {num}: {}", n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
                let mut near: Vec<(&String, f64, &String)> =
                    mine.iter().map(|(h, c, k)| (*h, (*c - at).len(), *k)).filter(|(_, dd, _)| *dd <= reach).collect();
                near.sort_by(|a, b| a.1.total_cmp(&b.1));
                if keynotes::equipment_receptacle(&n.text).is_some() {
                    if let Some((h, _, _)) = near.iter().find(|(_, _, k)| k.contains("receptacle")) {
                        noted.entry((*h).clone()).or_insert_with(|| cite.clone());
                    }
                    continue;
                }
                let Some(req) = device_note(&n.text) else { continue };
                let mut takers: Vec<(&String, &String)> = near.iter().filter(|(_, _, k)| takes_note(&req, k)).map(|(h, _, k)| (*h, *k)).collect();
                // A gang note gangs the devices of the nearest one's family (switches with
                // switches): devices at another height are no box of theirs.
                if req.ganged
                    && let Some(fam) = takers.first().map(|(_, k)| gang_family(k))
                {
                    takers.retain(|(_, k)| gang_family(k) == fam);
                }
                let takers: Vec<&String> = takers.into_iter().map(|(h, _)| h).collect();
                let n_take = if req.ganged { takers.len() } else { takers.len().min(1) };
                // A gang note speaks of two devices or more.
                if req.ganged && n_take < 2 {
                    continue;
                }
                for h in takers.into_iter().take(n_take) {
                    let v = asked.entry(h.clone()).or_default();
                    if !v.contains(&cite) {
                        v.push(cite.clone());
                    }
                    if req.ganged {
                        gangs.insert(h.clone(), gang_key(number, &num, at, "", &sheet));
                    }
                }
            }
        }
    }
    for dv in lists.iter_mut().flat_map(|l| l.iter_mut()) {
        if let Some(k) = noted.get(&dv.handle)
            && dv.keynote.is_empty()
        {
            dv.keynote.clone_from(k);
            *by.entry(k.split(':').next().unwrap_or_default().to_string()).or_default() += 1;
        }
        if let Some(v) = asked.get(&dv.handle) {
            for c in v {
                if !dv.keynotes.contains(c) {
                    dv.keynotes.push(c.clone());
                    *by.entry(c.split(':').next().unwrap_or_default().to_string()).or_default() += 1;
                }
            }
        }
        if let Some(g) = gangs.get(&dv.handle) {
            dv.gang.clone_from(g);
        }
    }
    by
}

/// Most electrical sheets read for keynotes that forbid a kind of device, and such notes kept
/// (hostile sets).
pub(super) const MAX_EXCLUSION_PAGES: usize = 400;
pub(super) const MAX_EXCLUSION_NOTES: usize = 200;

/// What [`keynote_exclusions`] did: each forbidding note read (its sheet, what it forbids, its
/// rooms), the devices it left out, and the notes no room was found for or a limit keeps off
/// their whole area.
#[derive(Debug, Default)]
pub(super) struct Exclusions {
    pub(super) notes: Vec<Value>,
    /// Each device left out: the device, the note (cited), its room, whether an electrical plan
    /// draws it as its own symbol there (a conflict of the documents), and what made it.
    pub(super) removed: Vec<(super::readers::ReadDevice, String, String, bool, String)>,
    pub(super) limited: Vec<String>,
    pub(super) no_area: Vec<String>,
}

/// What made a device (its sheet's discipline `electrical` or not), and whether an electrical
/// plan draws it as its own symbol where it is: not made by a check or copied from another room or
/// floor, not read off another trade's sheet, and not made from lettering alone (a label with no
/// symbol at its spot).
pub(super) fn device_source(dv: &super::readers::ReadDevice, electrical: bool) -> (bool, String) {
    let symbol = dv.label_at.is_none() || matches!(super::labelspot::Spot::key_of_basis(&dv.spot), "leader" | "symbol" | "linework");
    if !dv.made.is_empty() {
        (false, format!("{} from {}", dv.made, dv.sheet))
    } else if !dv.derived.is_empty() {
        (false, format!("copied ({})", dv.derived.chars().take(120).collect::<String>()))
    } else if !dv.template.is_empty() {
        (false, format!("a copy of {}", dv.template))
    } else if !dv.connection.is_empty() {
        (false, format!("made from what {} draws ({})", dv.sheet, dv.connection.chars().take(120).collect::<String>()))
    } else if !electrical {
        (false, format!("read off {}, no electrical sheet", dv.sheet))
    } else if !symbol {
        (false, format!("made from its lettering on {} ({})", dv.sheet, dv.spot))
    } else {
        (true, format!("drawn on {}", dv.sheet))
    }
}

/// The keynotes that forbid a kind of device in their area ([`super::keynotes::device_exclusions`]:
/// `CORRIDOR LIGHTING CONTROLLED BY OCCUPANCY SENSORS ONLY, NO MANUAL CONTROL`), applied to the
/// devices on the plans before they are built (Q6720): every device of a kind a note forbids in a
/// room of its area is left out, whatever proposed it (another trade's sheet, lettering, a
/// typical room's copy, a rule). A note's area: the rooms of its sheet's levels (its regions',
/// and the levels of the devices read off it) whose names hold a word of the note, else the rooms
/// its markers stand in (each marker put on its level's plan by `place`). `rooms` and the
/// devices are on the levels' plans already. A note limited to part of its area (`NO RECEPTACLE
/// WITHIN 3 FT OF RACKS`) leaves its devices, listed.
pub(super) fn keynote_exclusions(
    pages: &[(String, cadaddy_doc::Drawing)],
    job: &GuidedJob,
    rooms: &[JobRoom],
    place: &dyn Fn([f64; 2], &str) -> Option<[f64; 2]>,
    devices: &mut Vec<super::readers::ReadDevice>,
) -> Exclusions {
    use super::keynotes;
    use cadaddy_geom::Vec2;
    let mut out = Exclusions::default();
    // Each note's area: the note (cited), what it forbids, its rooms (indices into `rooms`).
    let mut areas: Vec<(String, keynotes::Exclusion, Vec<usize>)> = Vec::new();
    for (number, sub) in pages.iter().take(MAX_EXCLUSION_PAGES) {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let lists_k = keynotes::lists(&texts);
        let forbidding: Vec<(usize, &keynotes::Note, Vec<keynotes::Exclusion>)> = lists_k
            .iter()
            .enumerate()
            .flat_map(|(li, l)| l.notes.iter().map(move |n| (li, n)))
            .map(|(li, n)| (li, n, keynotes::device_exclusions(&n.text)))
            .filter(|(_, _, x)| !x.is_empty())
            .collect();
        if forbidding.is_empty() {
            continue;
        }
        let key = sheet_key(number);
        // The sheet's levels: its regions', and those of the devices read off it.
        let mut levels: BTreeSet<String> = BTreeSet::new();
        for r in job.sheet_regions.iter().filter(|r| sheet_key(&r.number) == key) {
            levels.extend(std::iter::once(&r.level).chain(r.levels.iter()).filter(|l| !l.trim().is_empty()).cloned());
        }
        levels.extend(devices.iter().filter(|dv| !dv.level.is_empty() && sheet_key(&dv.sheet) == key).map(|dv| dv.level.clone()));
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, &texts);
        let mut markers: BTreeMap<usize, Vec<(String, [f64; 2])>> = BTreeMap::new();
        for (li, n, found) in forbidding {
            let cite = format!("{number} keynote {}: {}", n.number, n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
            for x in found {
                if areas.len() + out.limited.len() + out.no_area.len() >= MAX_EXCLUSION_NOTES {
                    break;
                }
                if let Some(w) = &x.limited_by {
                    out.notes.push(json!({"keynote": cite, "forbids": x.say, "limited_by": w}));
                    out.limited.push(format!("{cite} (`{}` limited by `{w}`)", x.phrase));
                    continue;
                }
                // The rooms its words name, on its sheet's levels.
                let mine: Vec<usize> =
                    (0..rooms.len()).filter(|i| rooms.get(*i).is_some_and(|r| levels.iter().any(|l| same_storey(l, &r.1)))).collect();
                let names: Vec<&str> = mine.iter().filter_map(|i| rooms.get(*i)).map(|r| r.0.as_str()).collect();
                let named: Vec<usize> = x
                    .room_phrases
                    .iter()
                    .flat_map(|ph| keynotes::rooms_named(ph, &names))
                    .filter_map(|j| mine.get(j).copied())
                    .collect::<BTreeSet<usize>>()
                    .into_iter()
                    .collect();
                let (area, by) = if named.is_empty() {
                    let at_markers: BTreeSet<usize> = markers
                        .entry(li)
                        .or_insert_with(|| keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists_k, li))
                        .iter()
                        .filter(|(num, _)| *num == n.number)
                        .filter_map(|(_, at)| {
                            let level = job.level_at(*at)?.level.clone();
                            let p = place(*at, &level)?;
                            rooms.iter().position(|r| same_storey(&r.1, &level) && cadaddy_geom::point_in_polygon(&r.2, Vec2::new(p[0], p[1])))
                        })
                        .collect();
                    (at_markers.into_iter().collect::<Vec<_>>(), "its markers")
                } else {
                    (named, "the rooms its words name")
                };
                let names: Vec<String> = area.iter().filter_map(|i| rooms.get(*i)).map(|r| format!("{} {} ({})", r.0, r.3, r.1)).collect();
                out.notes.push(json!({"keynote": cite, "forbids": x.say, "phrase": x.phrase, "rooms": names, "rooms_by": by, "levels": levels}));
                if area.is_empty() {
                    out.no_area.push(cite.clone());
                    continue;
                }
                areas.push((cite.clone(), x, area));
            }
        }
    }
    if areas.is_empty() {
        return out;
    }
    let mut kept = Vec::with_capacity(devices.len());
    for dv in devices.drain(..) {
        let kind = read_kind(&dv);
        let p = Vec2::new(dv.at[0], dv.at[1]);
        let hit = areas.iter().filter(|(_, x, _)| x.forbids(&kind)).find_map(|(cite, _, area)| {
            area.iter()
                .filter_map(|i| rooms.get(*i))
                .find(|r| same_storey(&r.1, &dv.level) && cadaddy_geom::point_in_polygon(&r.2, p))
                .map(|r| (cite.clone(), format!("{} {}", r.0, r.3).trim().to_string()))
        });
        match hit {
            Some((cite, room)) => {
                let key = sheet_key(&dv.sheet);
                let electrical = job
                    .sheet_regions
                    .iter()
                    .find(|r| sheet_key(&r.number) == key)
                    .map_or_else(|| key.starts_with('E'), |r| r.discipline.eq_ignore_ascii_case("E"));
                let (drawn, src) = device_source(&dv, electrical);
                out.removed.push((dv, cite, room, drawn, src));
            }
            None => kept.push(dv),
        }
    }
    *devices = kept;
    out
}

/// Most devices a keynote left out listed in the job's findings and report.
pub(super) const EXCLUDED_LISTED: usize = 40;

/// The job's record of [`keynote_exclusions`]: each device left out takes its fate (left out,
/// the note and its room the reason), the build's findings say what went and why (a device an
/// electrical plan draws as its own symbol there is a conflict of the documents, listed apart
/// with where it is drawn) and which notes were not applied; the report for the stage's result.
pub(super) fn exclusions_record(job: &mut GuidedJob, ex: &Exclusions) -> Value {
    if ex.notes.is_empty() {
        return Value::Null;
    }
    let rules = super::keynotes::exclusion_rules();
    let line = |dv: &super::readers::ReadDevice, cite: &str, room: &str, src: &str| {
        format!(
            "{} {} in {room} at ({:.0}, {:.0}), {src}: {}",
            read_kind(dv),
            dv.tag.trim(),
            dv.at[0],
            dv.at[1],
            cite.split(':').next().unwrap_or(cite)
        )
    };
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for (dv, cite, room, drawn, _) in &ex.removed {
        *by.entry(cite.clone()).or_default() += 1;
        let why = format!(
            "left out: {cite} forbids it in {room}{} ({})",
            if *drawn { "; the plan draws it there, a conflict of the documents the note governs" } else { "" },
            rules.source
        );
        fate(job, &dv.handle, MarkFate::left_out(&read_kind(dv), super::inventory::NOT_BUILT, &why));
    }
    let (drawn, proposed): (Vec<_>, Vec<_>) = ex.removed.iter().partition(|(_, _, _, d, _)| *d);
    if !proposed.is_empty() {
        let list: Vec<String> = proposed.iter().take(EXCLUDED_LISTED).map(|(dv, c, r, _, src)| line(dv, c, r, src)).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{} devices a keynote forbids in its area left out", proposed.len()),
            &format!(
                "Each was proposed by a reading or a rule (another trade's sheet, lettering, a typical room's copy), in a room whose keynote forbids its kind ({}); the area's controls are the ones the note names. {}",
                by.keys().cloned().collect::<Vec<_>>().join("; "),
                list.join("; ")
            ),
            1,
            vec!["None needed: the keynotes govern their areas (check a note that should not reach a room so named)".into()],
            None,
            false,
        );
    }
    if !drawn.is_empty() {
        let list: Vec<String> = drawn.iter().take(EXCLUDED_LISTED).map(|(dv, c, r, _, src)| line(dv, c, r, src)).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{} devices an electrical plan draws where its keynote forbids them: left out by the note", drawn.len()),
            &format!("The plan draws its symbol in a room whose keynote forbids its kind: the documents conflict; the note, written for that area, governs. {}", list.join("; ")),
            2,
            vec!["Confirm with the engineer: the keynote (built), or the drawn device (put it back by hand)".into()],
            None,
            false,
        );
    }
    if !ex.limited.is_empty() || !ex.no_area.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} keynotes forbidding a kind of device not applied", ex.limited.len() + ex.no_area.len()),
            &format!(
                "limited to part of their area (what they measure from is not read): {}; no room their words name or their markers stand in: {}",
                if ex.limited.is_empty() { "none".to_string() } else { ex.limited.join("; ") },
                if ex.no_area.is_empty() { "none".to_string() } else { ex.no_area.join("; ") }
            ),
            1,
            vec!["Check those areas' devices against the notes".into()],
            None,
            false,
        );
    }
    if !ex.removed.is_empty() {
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for (dv, ..) in &ex.removed {
            *kinds.entry(read_kind(dv)).or_default() += 1;
        }
        progress_line(&format!(
            "  devices a keynote forbids in its area, left out: {} ({kinds:?}; drawn as symbols there: {})",
            ex.removed.len(),
            drawn.len()
        ));
    }
    json!({
        "notes": ex.notes,
        "left_out": ex.removed.len(),
        "drawn_left_out": drawn.len(),
        "by_note": by,
        "devices": ex.removed.iter().take(EXCLUDED_LISTED).map(|(dv, c, r, d, src)| json!({"line": line(dv, c, r, src), "drawn": d})).collect::<Vec<_>>(),
        "limited": ex.limited,
        "no_area": ex.no_area,
        "source": rules.source,
    })
}

/// Each unit room's equipment (PTAC, exhaust fan) that no device connects: a connection on the
/// circuit the typical panel's schedule names it on (`GUESTROOM PTAC-1` on 13, two poles:
/// `G-13,15`), placed at the equipment by [`connect_to_equipment`].
/// The storey a note limits what it describes to: `WET BAR (THIRD FLOOR ONLY)`, `5. RANGES
/// ARE PROVIDED ON 2ND FLOOR ONLY.`, `LEVEL 2 ONLY` give that storey (its
/// [`storey_key`]: `1`, `2`). `None`: the note sets no such limit (`FLOOR BOX ONLY`, `ONLY ONE
/// PER FLOOR`).
pub(super) fn floor_only(note: &str) -> Option<String> {
    let up: String = note.chars().take(400).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { ' ' }).collect();
    let w: Vec<&str> = up.split_whitespace().collect();
    for (i, x) in w.iter().enumerate() {
        let next = w.get(i + 1).copied().unwrap_or_default();
        let after = w.get(i + 2).copied().unwrap_or_default();
        // `<ordinal> FLOOR ONLY` / `FLOORS ONLY`; `LEVEL <n> ONLY`.
        let named = if matches!(*x, "FLOOR" | "FLOORS" | "FLR") && next == "ONLY" {
            i.checked_sub(1).and_then(|j| w.get(j)).map(|o| format!("{o} FLOOR"))
        } else if matches!(*x, "LEVEL" | "LVL") && after == "ONLY" && next.chars().all(|c| c.is_ascii_digit()) && !next.is_empty() {
            Some(format!("LEVEL {next}"))
        } else {
            None
        };
        if let Some((level, cadaddy_walk3d::levels::DatumKind::Floor)) = named.as_deref().and_then(cadaddy_walk3d::levels::canonical_level) {
            return Some(storey_key(&level));
        }
    }
    None
}

/// The typical rooms' devices (stamped into rooms on every floor) whose circuit's line in its
/// panel schedule limits it to one floor ([`floor_only`]), taken out of the rooms of the other
/// floors. How many went, by the circuit and its line.
pub(super) fn floor_limited(schedules: &[cadaddy_walk3d::PanelSchedule], stamped: &mut Vec<super::readers::ReadDevice>) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    if schedules.is_empty() {
        return out;
    }
    // A circuit's line: its panel's schedule, the line of its number (`G-7`, `G-13,15`: its first).
    let line = |circuit: &str| -> Option<(String, String)> {
        let (c, _) = super::propfill::split_switch_leg(circuit);
        let first = c.split(',').next().unwrap_or("").trim().to_string();
        let panel = super::propfill::panel_of(&first)?;
        let (_, number) = first.rsplit_once(['-', '/', '.'])?;
        let number = number.trim();
        let sch = schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(&panel))?;
        let row = sch.circuits.iter().find(|r| r.number.split([',', ' ', '/']).next().is_some_and(|n| n.trim() == number))?;
        Some((format!("{first} {}", row.description.trim()), row.description.clone()))
    };
    stamped.retain(|dv| {
        if dv.room.is_empty() || dv.circuit.trim().is_empty() {
            return true;
        }
        let Some((key, description)) = line(&dv.circuit) else { return true };
        let Some(storey) = floor_only(&description) else { return true };
        if storey_key(&dv.level) == storey {
            return true;
        }
        *out.entry(key).or_default() += 1;
        false
    });
    out
}

pub(super) fn scheduled_connections(
    schedules: &[cadaddy_walk3d::PanelSchedule],
    equipment: &[cadaddy_walk3d::MepEquipment],
    devices: &[super::readers::ReadDevice],
) -> Vec<super::readers::ReadDevice> {
    // The typical panel (one schedule for many rooms) when there is one.
    let typical: Vec<&cadaddy_walk3d::PanelSchedule> = schedules.iter().filter(|p| p.typical_of.is_some()).collect();
    let [panel] = typical.as_slice() else { return Vec::new() };
    let words = |kind: &str| -> &'static [&'static str] { cadaddy_mepfix::wordrules::group("equipment.typical_load_words", kind) };
    let mut out = Vec::new();
    for e in equipment.iter().take(MAX_STAMPED) {
        let Some(room) = e.properties.get("room").filter(|r| !r.is_empty()) else { continue };
        let Some(tag) = cadaddy_mepfix::wordrules::pairs("equipment.room_unit_tags").iter().find(|(_, kind)| *kind == e.kind).map(|(t, _)| *t) else {
            continue;
        };
        // Connected already: a connection of its kind in its room, or a receptacle its keynote
        // makes the unit's.
        let keyed = |dv: &super::readers::ReadDevice| super::keynotes::equipment_receptacle(&dv.keynote).is_some_and(|r| r.kind == e.kind);
        if devices.iter().chain(&out).any(|dv| dv.room == *room && (dv.tag.to_ascii_uppercase().starts_with(tag) || keyed(dv))) {
            continue;
        }
        let Some(c) = panel.circuits.iter().find(|c| {
            let up = c.description.to_ascii_uppercase();
            words(&e.kind).iter().any(|w| up.contains(w)) && !c.number.trim().is_empty()
        }) else {
            continue;
        };
        let Ok(n) = c.number.trim().parse::<u32>() else { continue };
        let poles: Vec<String> = (0..c.poles.clamp(1, 3)).map(|i| (n + 2 * i).to_string()).collect();
        // A device of the room on that circuit already is the unit's connection (its plan draws it).
        let circuit = format!("{}-{}", panel.panel, poles.join(","));
        let same = |a: &str| a.chars().filter(|c| !c.is_whitespace()).collect::<String>().eq_ignore_ascii_case(&circuit.replace(' ', ""));
        if devices.iter().any(|dv| dv.room == *room && same(&dv.circuit)) {
            continue;
        }
        out.push(super::readers::ReadDevice {
            tag: tag.into(),
            at: [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0],
            sheet: panel.source.clone(),
            level: e.level.clone(),
            circuit: format!("{}-{}", panel.panel, poles.join(",")),
            room: room.clone(),
            kind_source: format!("panel {} schedule circuit {}: {}", panel.panel, c.number, c.description),
            ..super::readers::ReadDevice::default()
        });
    }
    out
}

/// A stamped unit's footprint: level, room, the footprint, the room's own (label-traced) outline.
pub(super) type Footprint = (String, String, Vec<cadaddy_geom::Vec2>, Vec<cadaddy_geom::Vec2>);

/// Books each device in no room that stands in a unit's footprint to that unit, when it is a
/// plumbing fixture or fire alarm device (another system's plan of the unit) or a tag the unit's
/// own plans show (`own`: by room, the tags stamped into it)
/// (its level by the digits of its name: a device read off its sheet may carry the sheet's level
/// code); in two
/// footprints (units back to back, their plans' linework past the wall they share), the one whose
/// own room is nearer. How many.
pub(super) fn book_into_units(
    devices: &mut [super::readers::ReadDevice],
    footprints: &[Footprint],
    own: &BTreeMap<String, BTreeSet<String>>,
    panels: &BTreeMap<String, BTreeSet<String>>,
    types: &BTreeMap<String, BTreeSet<String>>,
    reach: f64,
) -> usize {
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut n = 0;
    let mut booked: BTreeSet<usize> = BTreeSet::new();
    // The tags each unit was booked so far, and those it holds already.
    let mut held: BTreeSet<(String, String)> = devices
        .iter()
        .filter(|dv| !dv.room.trim().is_empty())
        .map(|dv| (dv.room.clone(), format!("{}@{}", dv.tag.trim().to_ascii_uppercase(), units_trade(&dv.sheet))))
        .collect();
    // Devices in one unit's footprint first, then those where two overlap (at the wall they
    // share): by then each unit holds its own, and a fixture there goes to the one lacking it.
    for pass in 0..2 {
        for (i, dv) in devices.iter_mut().enumerate().filter(|(_, dv)| dv.room.trim().is_empty()) {
            // Another system's plan of the unit gives these: its plumbing, its fire alarm devices.
            let plumbing = dv.kind.starts_with("plumbing") || dv.kind.starts_with("fire alarm");
            // A tag the unit's plans show, off a sheet of their trade (an `F` on a mechanical plan is
            // not the electrical plan's wall light).
            let mine = format!("{}@{}", dv.tag.trim().to_ascii_uppercase(), units_trade(&dv.sheet));
            // On another panel's circuit than the unit's devices (a corridor's receptacle on a house
            // panel, across the unit's entry wall): not the unit's.
            let panel = super::propfill::panel_of(&dv.circuit).map(|p| p.to_ascii_uppercase());
            let fed_here = |room: &str| match (&panel, panels.get(room)) {
                (Some(p), Some(ps)) if !ps.is_empty() => ps.contains(p),
                _ => true,
            };
            let p = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
            let here = |l: &str| l == dv.level || (!digits(l).is_empty() && digits(l) == digits(&dv.level));
            // Two units' footprints overlap past the wall they share: the one it stands deepest in
            // (the bath on its side of the wall).
            let fits: Vec<&Footprint> = footprints
                .iter()
                .filter(|(l, room, poly, _)| {
                    here(l)
                        && (plumbing || own.get(room).is_some_and(|t| t.contains(&mine)))
                        && fed_here(room)
                        && cadaddy_geom::point_in_polygon(poly, p)
                })
                .collect();
            if pass == 0 && fits.len() != 1 {
                continue;
            }
            if let Some((_, room, _, _)) = fits.into_iter().max_by(|a, b| {
                // A plumbing fixture: a unit that has none of its tag yet first (two units' water
                // closets back to back are one each).
                let lacks = |room: &str| plumbing && !held.contains(&(room.to_string(), mine.clone()));
                lacks(&a.1).cmp(&lacks(&b.1)).then(edge_distance(&a.2, p).total_cmp(&edge_distance(&b.2, p)))
            }) {
                held.insert((room.clone(), mine.clone()));
                dv.room = room.clone();
                booked.insert(i);
                n += 1;
            }
        }
    }
    // A unit booked two of a fixture while the unit across the wall, its footprint fitted a
    // little short of its own bath, has none within `reach`: the one nearer that unit is its. (Only
    // a fixture another unit of that unit's type holds: an accessible unit's second sink is not
    // the standard unit's next door.)
    let key = |dv: &super::readers::ReadDevice| (dv.room.clone(), format!("{}@{}", dv.tag.trim().to_ascii_uppercase(), units_trade(&dv.sheet)));
    for _ in 0..devices.len().min(MAX_STAMPED) {
        let mut count: BTreeMap<(String, String), usize> = BTreeMap::new();
        for dv in devices.iter().filter(|dv| !dv.room.trim().is_empty()) {
            *count.entry(key(dv)).or_default() += 1;
        }
        let mut best: Option<(usize, String, f64)> = None;
        for &i in &booked {
            let Some(dv) = devices.get(i).filter(|dv| dv.kind.starts_with("plumbing")) else { continue };
            let (room, mine) = key(dv);
            if count.get(&(room.clone(), mine.clone())).copied().unwrap_or(0) < 2 {
                continue;
            }
            let p = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
            for (l, other, poly, _) in footprints {
                let level = *l == dv.level || (!digits(l).is_empty() && digits(l) == digits(&dv.level));
                if !level || *other == room || count.contains_key(&(other.clone(), mine.clone())) || poly.len() < 3 {
                    continue;
                }
                let Some(kind) = types.get(other).filter(|k| !k.is_empty()) else { continue };
                let its_type_has = count.keys().any(|(r, t)| r != other && *t == mine && types.get(r) == Some(kind));
                if !its_type_has {
                    continue;
                }
                let d = if cadaddy_geom::point_in_polygon(poly, p) { 0.0 } else { edge_distance(poly, p) };
                if d <= reach && best.as_ref().is_none_or(|b| d < b.2) {
                    best = Some((i, other.clone(), d));
                }
            }
        }
        let Some((i, other, _)) = best else { break };
        if let Some(dv) = devices.get_mut(i) {
            dv.room = other;
        }
    }
    n
}

/// The trade of the sheet a device was read from (its number's discipline letter: `E-6` E), for
/// what a unit's plans show; unknown: empty.
pub(super) fn units_trade(sheet: &str) -> String {
    cadaddy_mepfix::sheet_facts::discipline_of(sheet.split('/').next().unwrap_or(sheet)).to_ascii_uppercase()
}

/// Leaves one equipment connection (EF, PTAC) per room and tag, the first (stamped before placed),
/// where two plans tag one piece of equipment; how many went.
pub(super) fn one_connection_each(stamped: &mut Vec<super::readers::ReadDevice>, placed: &mut Vec<super::readers::ReadDevice>, eps: f64) -> usize {
    let connection = |dv: &super::readers::ReadDevice| {
        let t = dv.tag.trim().to_ascii_uppercase();
        cadaddy_mepfix::wordrules::pairs("equipment.room_unit_tags")
            .iter()
            .any(|(tag, _)| t == *tag || t.strip_prefix(tag).is_some_and(|r| r.starts_with('-')))
    };
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    // Where each kept one is: another plan's tag put at the same equipment (in no room) is it.
    let mut at: Vec<(String, String, [f64; 2])> = Vec::new();
    let before = stamped.len() + placed.len();
    for list in [&mut *stamped, &mut *placed] {
        list.retain(|dv| {
            if !connection(dv) {
                return true;
            }
            let tag = dv.tag.trim().to_ascii_uppercase();
            let here = at.iter().any(|(l, t, p)| *l == dv.level && *t == tag && (p[0] - dv.at[0]).hypot(p[1] - dv.at[1]) <= eps);
            let keep = if dv.room.trim().is_empty() { !here } else { seen.insert((dv.level.clone(), dv.room.clone(), tag.clone())) };
            if keep {
                at.push((dv.level.clone(), tag, dv.at));
            }
            keep
        });
    }
    before - stamped.len() - placed.len()
}

/// Two sheets' copies of one equipment connection this near (feet) are one (Q6880): an
/// architectural food-service plan and the electrical plan tag the same piece, and their
/// registrations onto the floor put the two a little apart.
pub(super) const SAME_CONNECTION_ACROSS_SHEETS_FT: f64 = 3.0;

/// Leaves one equipment connection per mark and spot where two sheets tag it (Q6880): copies of
/// one mark on one level from two sheets within `reach` (model units) are one connection, the
/// electrical sheet's kept (its place and its data; a circuit or an equipment tag only the other
/// carried is taken over). Copies on one sheet stay: a schedule's quantity of 2 is two drawn
/// side by side. Returns each copy left out with the one kept for it (their handles).
pub(super) fn one_connection_across_sheets(
    devices: &mut Vec<super::readers::ReadDevice>,
    reach: f64,
    electrical: &dyn Fn(&str) -> bool,
) -> Vec<(String, String, String)> {
    let connection = |dv: &super::readers::ReadDevice| dv.kind == "equipment connection" && !dv.tag.trim().is_empty();
    // Electrical sheets' copies first, so they are the ones kept.
    let mut order: Vec<usize> = (0..devices.len()).filter(|&i| devices.get(i).is_some_and(connection)).collect();
    order.sort_by_key(|&i| devices.get(i).map_or(1, |dv| u8::from(!electrical(&dv.sheet))));
    let mut kept: Vec<usize> = Vec::new();
    let mut gone: BTreeMap<usize, usize> = BTreeMap::new();
    for i in order {
        let Some(dv) = devices.get(i) else { continue };
        let tag = dv.tag.trim().to_ascii_uppercase();
        let same = |k: &usize| {
            devices.get(*k).is_some_and(|o| {
                o.tag.trim().eq_ignore_ascii_case(&tag)
                    && o.level == dv.level
                    && o.sheet != dv.sheet
                    && (o.at[0] - dv.at[0]).hypot(o.at[1] - dv.at[1]) <= reach
            })
        };
        // Each kept copy stands for one copy of each other sheet at most.
        let taken: BTreeSet<(usize, String)> = gone.iter().filter_map(|(g, k)| devices.get(*g).map(|o| (*k, o.sheet.clone()))).collect();
        match kept.iter().copied().filter(|k| same(k) && !taken.contains(&(*k, dv.sheet.clone()))).min_by(|a, b| {
            let d = |k: &usize| devices.get(*k).map_or(f64::INFINITY, |o| (o.at[0] - dv.at[0]).hypot(o.at[1] - dv.at[1]));
            d(a).total_cmp(&d(b))
        }) {
            Some(k) => {
                gone.insert(i, k);
            }
            None => kept.push(i),
        }
    }
    let mut out = Vec::new();
    for (g, k) in &gone {
        let (circuit, equipment, handle) = devices.get(*g).map(|o| (o.circuit.clone(), o.equipment.clone(), o.handle.clone())).unwrap_or_default();
        if let Some(d) = devices.get_mut(*k) {
            if d.circuit.trim().is_empty() && !circuit.trim().is_empty() {
                d.circuit = circuit;
            }
            if d.equipment.trim().is_empty() && !equipment.trim().is_empty() {
                d.equipment = equipment;
            }
            out.push((handle, d.handle.clone(), d.sheet.clone()));
        }
    }
    let mut i = 0usize;
    devices.retain(|_| {
        i += 1;
        !gone.contains_key(&(i - 1))
    });
    out
}

/// Leaves one device per room, tag and spot (within `eps`; a luminaire within `fixture_eps`:
/// two fixtures never stand closer than their own size, so two copies of one fixture's tag that
/// near are the one fixture read twice) of a room's stamped devices, unless their circuits differ
/// (two counter receptacles side by side on two circuits are two); the one kept takes a switch
/// leg only the other carried. A circuit is compared without its leg letter. How many went.
pub(super) fn one_per_spot(devices: &mut Vec<super::readers::ReadDevice>, eps: f64, fixture_eps: f64) -> usize {
    let mut kept: BTreeMap<(String, String, String), Vec<([f64; 2], (String, String), usize)>> = BTreeMap::new();
    let mut gone: Vec<(usize, usize)> = Vec::new();
    for (i, dv) in devices.iter().enumerate() {
        if dv.room.trim().is_empty() {
            continue;
        }
        let circuit = circuit_and_leg(&dv.circuit);
        let near = if is_fixture(dv) { eps.max(fixture_eps) } else { eps };
        let spots = kept.entry((dv.level.clone(), dv.room.clone(), dv.tag.trim().to_ascii_uppercase())).or_default();
        let same = |c: &(String, String)| {
            (c.0.is_empty() || circuit.0.is_empty() || c.0 == circuit.0) && (c.1.is_empty() || circuit.1.is_empty() || c.1 == circuit.1)
        };
        match spots.iter().find(|(p, c, _)| (p[0] - dv.at[0]).hypot(p[1] - dv.at[1]) <= near && same(c)) {
            Some((_, _, k)) => gone.push((i, *k)),
            None => spots.push((dv.at, circuit, i)),
        }
    }
    for (i, k) in &gone {
        let leg = devices.get(*i).map(|d| d.leg.trim().to_string()).unwrap_or_default();
        if let Some(d) = devices.get_mut(*k).filter(|d| d.leg.trim().is_empty() && !leg.is_empty()) {
            d.leg = leg;
        }
    }
    let drop: BTreeSet<usize> = gone.iter().map(|(i, _)| *i).collect();
    let mut i = 0usize;
    devices.retain(|_| {
        i += 1;
        !drop.contains(&(i - 1))
    });
    drop.len()
}

/// A circuit label's circuits and its switch leg apart (`LP1-3,a`: `LP1-3` and `A`; a trailing
/// single letter is the leg, never a circuit number), upper case. `LP1-3` and `LP1-3,a` are one circuit, the
/// leg read on one copy only; legs `a` and `b` are two.
pub(crate) fn circuit_and_leg(label: &str) -> (String, String) {
    let mut parts: Vec<&str> = label.split(',').map(str::trim).collect();
    let mut legs: Vec<&str> = Vec::new();
    while parts.len() > 1 && parts.last().is_some_and(|p| p.len() == 1 && p.chars().all(|c| c.is_ascii_alphabetic())) {
        legs.extend(parts.pop());
    }
    legs.reverse();
    (parts.join(",").to_ascii_uppercase(), legs.join(",").to_ascii_uppercase())
}

/// A luminaire: by its kind or its IFC class as read.
pub(crate) fn is_fixture(dv: &super::readers::ReadDevice) -> bool {
    dv.kind.to_ascii_lowercase().contains("luminaire") || dv.ifc_class.eq_ignore_ascii_case("IfcLightFixture")
}

/// Two copies of one luminaire's tag on one circuit in one room this near (feet) are one fixture
/// read twice: two fixtures never stand closer than their own size.
pub(crate) const SAME_FIXTURE_FT: f64 = 1.0;

/// A floor plan's device this near where a typical plan's copy of the same tag lands is that
/// device (feet).
pub(super) const STAND_IN_FT: f64 = 3.0;

/// A subscript letter's text at its base mark's lower right: this far right and below the base
/// mark's text, in its text heights.
pub(super) const SUBSCRIPT_REACH_H: (f64, f64) = (0.3, 2.0);

/// The fire alarm symbols whose mark is another's subscript (a single letter whose text is at
/// that mark's text's lower right, about its size: the `R` of a resident room's smoke detector
/// `S` with sounder base), and each base's mark with it (`SR`), by symbol.
#[allow(clippy::type_complexity)]
pub(super) fn fire_alarm_subscripts(
    syms: &[(String, cadaddy_geom::Vec2, cadaddy_doc::Handle, Option<(cadaddy_geom::Vec2, f64)>)],
    free: &[cadaddy_mepfix::sheet_facts::TextItem],
) -> (BTreeSet<cadaddy_doc::Handle>, BTreeMap<cadaddy_doc::Handle, String>) {
    let mut subs: BTreeSet<cadaddy_doc::Handle> = BTreeSet::new();
    let mut compound: BTreeMap<cadaddy_doc::Handle, String> = BTreeMap::new();
    let letters = |t: &str, n: usize| (1..=n).contains(&t.chars().count()) && t.chars().all(|c| c.is_ascii_uppercase());
    for (t, _, h, at) in syms.iter().take(MAX_STAMPED) {
        let Some((p, ht)) = at.filter(|(_, ht)| ht.is_finite() && *ht > 0.0) else { continue };
        if !letters(t, 1) {
            continue;
        }
        let base = syms
            .iter()
            .filter(|(bt, _, bh, _)| bh != h && letters(bt, 2) && !subs.contains(bh) && !compound.contains_key(bh))
            .filter_map(|(bt, _, bh, bat)| {
                let (q, bht) = (*bat)?;
                let (dx, dy) = ((p.x - q.x) / bht, (q.y - p.y) / bht);
                let size = ht / bht;
                ((SUBSCRIPT_REACH_H.0..=SUBSCRIPT_REACH_H.1).contains(&dx)
                    && (SUBSCRIPT_REACH_H.0..=SUBSCRIPT_REACH_H.1).contains(&dy)
                    && (0.6..=1.5).contains(&size))
                .then_some((bt, *bh, dx.hypot(dy)))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((bt, bh, _)) = base
            && !subs.contains(h)
            && !compound.contains_key(h)
        {
            subs.insert(*h);
            compound.insert(bh, format!("{bt}{t}"));
        }
    }
    // A subscript the import hung on no symbol is still printed there: a lone letter among the
    // sheet's texts at a base's lower right (each letter once).
    let at_subscript = |q: cadaddy_geom::Vec2, bht: f64, t: &cadaddy_mepfix::sheet_facts::TextItem| {
        let (dx, dy) = ((t.at.x - q.x) / bht, (q.y - t.at.y) / bht);
        (SUBSCRIPT_REACH_H.0..=SUBSCRIPT_REACH_H.1).contains(&dx)
            && (SUBSCRIPT_REACH_H.0..=SUBSCRIPT_REACH_H.1).contains(&dy)
            && (0.6..=1.5).contains(&(t.height / bht))
    };
    let mut used: BTreeSet<usize> = BTreeSet::new();
    for (bt, _, bh, bat) in syms.iter().take(MAX_STAMPED) {
        let Some((q, bht)) = bat.filter(|(_, ht)| ht.is_finite() && *ht > 0.0) else { continue };
        if !letters(bt, 2) || subs.contains(bh) || compound.contains_key(bh) {
            continue;
        }
        let lone = free
            .iter()
            .enumerate()
            .take(MAX_SHEET_TEXTS)
            .filter(|(i, t)| !used.contains(i) && letters(&t.value, 1) && at_subscript(q, bht, t))
            .min_by(|a, b| a.1.at.dist(q).total_cmp(&b.1.at.dist(q)));
        if let Some((i, t)) = lone {
            used.insert(i);
            compound.insert(*bh, format!("{bt}{}", t.value));
        }
    }
    (subs, compound)
}

/// The lighting step ([`super::lighting`]): each luminaire's product fields from its submittal,
/// else its fixture schedule row, else the specification's luminaire section, each with its
/// source; its controls (leg letters, 3-way mates, sensors; emergency and exit unswitched); and
/// every disagreement between the plans, the schedule, the submittal, the specification and the
/// energy code a review item of kind `conflict` citing both sides. The report: luminaires and
/// switches per level and per guest-room type against the plans' symbols, the conflicts by kind.
pub(super) fn lighting_step(s: &mut Session, job: &mut GuidedJob, pages: &[(String, cadaddy_doc::Drawing)], result: &mut Value) -> crate::Result<()> {
    use super::lighting::{self as lt, Conflict};
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (mut types, mut no_subs) = (sp.mep.fixture_schedule.clone(), result["fixture_schedule_no_substitutions"].as_bool().unwrap_or(false));
    if types.is_empty() {
        (types, no_subs) = fixture_schedule(pages, &|_| true, &plan_device_tags(job));
    }
    let (spec_light, control_lines, spec_says, submitted, submitted_qty, submittal_name) = lighting_documents(job, result, &types);
    let (on_plans, field_conflicts, lums, ctrls, others, handles, given_row, header_says) =
        lighting_fields_onto_elements(s, &types, &submittal_name, &spec_says, result)?;
    // The documents against each other: the types, each type's fields.
    let read = read_luminaires(job);
    let mut conflicts: Vec<Conflict> = lt::type_conflicts(&lt::TypeCheck {
        schedule: &types,
        submitted: &submitted,
        on_plans: &on_plans,
        read: &read,
        submitted_qty: &submitted_qty,
        submittal_name: &submittal_name,
    });
    for (ty, (named, why, doc, hs)) in &header_says {
        let Some(row) = types.iter().find(|t| &t.tag == ty) else { continue };
        conflicts.push(lt::header_conflict(ty, named, why, doc, row, hs));
    }
    for (ty, fcs) in &field_conflicts {
        let mut cs = lt::field_conflicts(ty, fcs, on_plans.get(ty).map_or(&[][..], Vec::as_slice));
        if no_subs {
            for c in cs.iter_mut().filter(|c| c.topic == "maker" || c.topic == "catalog number") {
                c.issue.push_str("; the schedule's notes allow no substitutions unless approved");
            }
        }
        conflicts.extend(cs);
    }
    // The controls.
    let mut codes: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for p in &sp.mep.panel_schedules {
        for c in &p.circuits {
            codes.insert((p.panel.to_ascii_uppercase(), c.number.clone()), c.protection.clone());
        }
    }
    let emergency: BTreeMap<String, lt::Emergency> = types.iter().filter_map(|t| Some((t.tag.clone(), lt::emergency_type(t)?))).collect();
    let plans = "the electrical plans";
    let emergency_circuits = lt::emergency_circuits(&sp);
    let links = lt::link_controls(
        &lums,
        &ctrls,
        &others,
        &lt::ControlDocs { codes: &codes, emergency: &emergency, emergency_circuits: &emergency_circuits, plans },
    );
    conflicts.extend(links.conflicts.iter().cloned());
    // Sensors the energy code or the specification asks for, and guest rooms' master controls.
    let rule = lt::sensor_rule();
    let year = {
        let d = s.doc()?;
        let mut texts: Vec<String> =
            pages.iter().flat_map(|(_, p)| cadaddy_mepfix::sheet_facts::texts(p).into_iter().map(|t| t.value)).take(500_000).collect();
        let mut y = lt::energy_code_year(texts.iter().map(String::as_str));
        if y.is_none() {
            texts = cadaddy_mepfix::sheet_facts::texts(d).into_iter().map(|t| t.value).take(2_000_000).collect();
            y = lt::energy_code_year(texts.iter().map(String::as_str));
        }
        if y.is_none() {
            for disc in ["G", "A"] {
                let pg = non_plan_pages(job, disc);
                y = lt::energy_code_year(
                    pg.iter()
                        .flat_map(|(_, p)| cadaddy_mepfix::sheet_facts::texts(p).into_iter().map(|t| t.value))
                        .collect::<Vec<_>>()
                        .iter()
                        .map(String::as_str),
                );
                if y.is_some() {
                    break;
                }
            }
        }
        y
    };
    let units: BTreeMap<String, String> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some((i.get("number")?.as_str()?.trim().to_ascii_uppercase(), i.get("type").and_then(Value::as_str).unwrap_or_default().to_string()))
        })
        .collect();
    let rooms: Vec<lt::SensorRoom> = job_rooms(job)
        .into_iter()
        .filter(|(_, _, _, n)| !n.is_empty())
        .map(|(name, level, _, number)| {
            let unit_type = units.get(&number.to_ascii_uppercase()).cloned().filter(|t| !t.is_empty());
            lt::SensorRoom { number: number.to_ascii_uppercase(), name, level: level_key(&level), unit_type }
        })
        .collect();
    let spec_spaces = lt::spec_sensor_spaces(&rule, &control_lines);
    conflicts.extend(lt::sensor_conflicts(&rule, year.as_deref(), &spec_spaces, &rooms, &lums, &ctrls, plans));
    // The enlarged unit plans against the floor plans (read when the typical rooms were stamped).
    let diffs: Vec<lt::PlanDiff> =
        result["typical_plan_diffs"].as_array().into_iter().flatten().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
    conflicts.extend(lt::plan_diff_conflicts(&diffs));
    lighting_links_written(s, &links, &ctrls, &handles, &control_lines)?;
    // What the documents answer themselves (an approved substitution, a copied page header, a
    // code minimum exceeded, Q6653) is recorded, never asked.
    let (records, conflicts): (Vec<Conflict>, Vec<Conflict>) = conflicts.into_iter().partition(|c| c.record);
    let per_record = lt::by_topic(&records);
    for (topic, n) in &per_record {
        let mine: Vec<&Conflict> = records.iter().filter(|c| &c.topic == topic).collect();
        let shown: Vec<String> = mine.iter().take(6).map(|c| c.issue.clone()).collect();
        let more = if mine.len() > shown.len() { format!(" (and {} more)", mine.len() - shown.len()) } else { String::new() };
        job.add_finding(
            StageName::BimBuild,
            &format!("Lighting records, {topic}: {n}: {}{more}", shown.join("; ")),
            "the documents answer these themselves: recorded, not a question for the design team",
            1,
            Vec::new(),
            None,
            false,
        );
    }
    // Every conflict a review item (an RFI of kind `conflict`): this build's replace the last
    // build's open ones; answered ones stay.
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    sp.rfis.retain(|r| {
        let ours = r.kind == Some(cadaddy_walk3d::RfiKind::Lighting)
            || (r.kind == Some(cadaddy_walk3d::RfiKind::Conflict) && r.topic.starts_with("lighting:"));
        !(ours && r.status == cadaddy_walk3d::RfiStatus::Open)
    });
    let per_topic = lt::by_topic(&conflicts);
    let mut kept: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rfis = 0usize;
    for c in &conflicts {
        let n = kept.entry(c.topic.as_str()).or_default();
        *n += 1;
        if *n > lt::MAX_PER_TOPIC || sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
            continue;
        }
        let mut r = c.to_rfi("lighting");
        r.at = c.at.map_or([0.0, 0.0], |p| [p[0] * upf, p[1] * upf]);
        if !sp.rfis.iter().any(|x| x.id == r.id) {
            sp.rfis.push(r);
            rfis += 1;
        }
    }
    // One job finding per kind of conflict; a field the documents disagree on is built with the
    // approved submittal's value, the schedule's kept beside it (corrected for the field).
    let field_topics: BTreeSet<&str> = lt::FIELDS.iter().map(|(_, l)| *l).collect();
    for (topic, n) in &per_topic {
        let mine: Vec<&Conflict> = conflicts.iter().filter(|c| &c.topic == topic).collect();
        let shown: Vec<String> = mine.iter().take(6).map(|c| c.issue.clone()).collect();
        let more = if mine.len() > shown.len() { format!(" (and {} more)", mine.len() - shown.len()) } else { String::new() };
        let fix = mine.first().map(|c| c.fix.clone()).unwrap_or_default();
        let fixed = if field_topics.contains(topic.as_str()) { *n } else { 0 };
        job.add_conflict(
            StageName::BimBuild,
            &format!("Lighting conflicts, {topic}: {n}: {}{more}", shown.join("; ")),
            if fixed > 0 {
                "the lighting documents disagree: each luminaire is built with the approved submittal's value, the schedule's kept beside it as the design value (tradepractice.json G-DOC-ORDER)"
            } else {
                "the lighting documents disagree"
            },
            1,
            vec![fix],
            *n,
            fixed,
        );
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    s.touch();
    let (by_level, by_type) = lighting_counts(job, result, &lums, &ctrls, &units);
    let line = format!(
        "  lighting: fixture schedule {} types ({}){}; luminaires given their row {given_row}; on the plans {:?}; controls {:?}; unswitched {}; 3-way pairs {}; energy code {}; conflicts {} ({rfis} review items): {:?}",
        types.len(),
        types.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", "),
        if no_subs { ", no substitutions" } else { "" },
        on_plans.iter().map(|(k, v)| (k.clone(), v.len())).collect::<BTreeMap<_, _>>(),
        links.tally,
        links.unswitched.len(),
        links.three_way_with.len() / 2,
        year.as_deref().unwrap_or("not named"),
        conflicts.len(),
        per_topic
    );
    report_progress(s, json!({"step": "lighting"}), &line);
    s.echo(line);
    result["lighting"] = json!({
        "types": types.len(),
        "luminaires": given_row,
        "on_plans": on_plans.iter().map(|(k, v)| (k.clone(), v.len())).collect::<BTreeMap<_, _>>(),
        "spec_section": spec_light.section,
        "energy_code": year,
        "controls": links.tally,
        "unswitched": links.unswitched.len(),
        "three_way": links.three_way_with.len(),
        "by_level": by_level,
        "by_unit_type": by_type,
        "conflicts": per_topic,
        "records": per_record,
        "review_items": rfis,
    });
    Ok(())
}

/// The specification's luminaire and lighting control sections read, and the luminaire submittals'
/// products by mark with their quantities (a step of [`lighting_step`]).
fn lighting_documents(
    job: &GuidedJob,
    result: &Value,
    types: &[cadaddy_walk3d::FixtureType],
) -> (
    super::lighting::SpecLighting,
    Vec<(String, String)>,
    BTreeMap<&'static str, super::lighting::Said>,
    BTreeMap<String, (String, String, String)>,
    BTreeMap<String, (u32, String)>,
    String,
) {
    use super::lighting as lt;
    // The specification's luminaire and lighting control sections (`26 51 xx`, `26 09 xx`).
    let specs = job_specs(job);
    let mut spec_light = lt::SpecLighting::default();
    let mut control_lines: Vec<(String, String)> = Vec::new();
    for f in super::products::spec_files(&specs, &[]).into_iter().take(400) {
        let name = std::path::Path::new(&f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        let digits: String = name.chars().filter(char::is_ascii_digit).take(6).collect();
        let (lum, ctl) = (digits.starts_with("2651"), digits.starts_with("2609"));
        if !lum && !ctl {
            continue;
        }
        let Ok(text) = crate::readfile::read(&f).map_err(|e| e.to_string()).and_then(|b| {
            if f.to_ascii_lowercase().ends_with(".pdf") {
                super::spec_import::pdf_text(&b, &f).map_err(|e| e.to_string())
            } else {
                String::from_utf8(b).map_err(|e| e.to_string())
            }
        }) else {
            continue;
        };
        if lum && spec_light.said.is_empty() {
            spec_light = lt::read_spec_lighting(&text, &name);
        }
        if ctl {
            control_lines.extend(text.lines().map(str::trim).filter(|l| !l.is_empty()).take(20_000).map(|l| (l.to_string(), name.clone())));
        }
    }
    let spec_says = spec_light.says();
    // The submittal's products by type (every type it has, on a plan or not).
    let mut submitted: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut submitted_qty: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for (mark, p) in result["submittal_products"].as_object().into_iter().flatten() {
        let m = cadaddy_walk3d::marks::bare_mark(mark).to_ascii_uppercase();
        // A type is a short tag (`A`, `Q2`, `QX`); a word the reader took for one (a column's
        // heading, `QTY`) isn't (Q6745: the schedules' one rule).
        let word = cadaddy_mepfix::sheet_facts::no_schedule_mark(&m);
        if m.is_empty() || m.len() > 6 || m.contains(' ') || word {
            continue;
        }
        let g = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        // A luminaire's cut sheet, a scheduled type, or a product of a lighting package.
        let lighting = p.get("category").and_then(Value::as_str) == Some("luminaire")
            || types.iter().any(|t| t.tag == m)
            || g("doc").to_ascii_uppercase().contains("LIGHT");
        if !lighting {
            continue;
        }
        if let Some(q) = p.get("quantity").and_then(Value::as_u64).and_then(|q| u32::try_from(q).ok()) {
            submitted_qty.insert(m.clone(), (q, g("doc")));
        }
        submitted.insert(m, (g("manufacturer"), g("catalog_number"), g("doc")));
    }
    // The submittal the luminaires are in (its name without the page).
    let submittal_name = submitted
        .values()
        .map(|(_, _, doc)| doc.split(" p.").next().unwrap_or(doc).trim().to_string())
        .find(|d| !d.is_empty())
        .unwrap_or_else(|| "the submittals".to_string());
    (spec_light, control_lines, spec_says, submitted, submitted_qty, submittal_name)
}

/// Each luminaire and control element: its fields from the documents in order (schedule,
/// submittal, specification), with their sources, written onto it; the devices sorted for the
/// checks (a step of [`lighting_step`]).
fn lighting_fields_onto_elements(
    s: &mut Session,
    types: &[cadaddy_walk3d::FixtureType],
    submittal_name: &str,
    spec_says: &BTreeMap<&'static str, super::lighting::Said>,
    result: &mut Value,
) -> Result<(
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<super::lighting::FieldConflict>>,
    Vec<super::lighting::Dev>,
    Vec<super::lighting::Dev>,
    Vec<super::lighting::Dev>,
    BTreeMap<String, cadaddy_doc::Handle>,
    usize,
    BTreeMap<String, (String, String, String, Vec<String>)>,
)> {
    use super::lighting::{self as lt, Dev};
    use cadaddy_doc::props::{self, SourceKind};
    // Each luminaire: its fields from the documents in order, with their sources.
    let d = s.doc()?;
    let mut changes: Vec<(cadaddy_doc::Handle, props::Props)> = Vec::new();
    let doc_order = super::provenance::rule("G-DOC-ORDER");
    let mut on_plans: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut field_conflicts: BTreeMap<String, Vec<lt::FieldConflict>> = BTreeMap::new();
    let mut lums: Vec<Dev> = Vec::new();
    let mut ctrls: Vec<Dev> = Vec::new();
    let mut others: Vec<Dev> = Vec::new();
    let mut handles: BTreeMap<String, cadaddy_doc::Handle> = BTreeMap::new();
    let mut given_row = 0usize;
    // Each type's submittal page header its own cut sheet contradicts: (named, why, document,
    // its luminaires).
    let mut header_says: BTreeMap<String, (String, String, String, Vec<String>)> = BTreeMap::new();
    for (e, base) in super::elemprops::elements(d).take(2_000_000) {
        let kind = super::elemprops::reported_kind(e, base.clone());
        let is_lum = matches!(kind.as_str(), "luminaire" | "wall_luminaire" | "light_fixture");
        let is_ctl = matches!(kind.as_str(), "switch" | "3way_switch" | "dimmer" | "occupancy_sensor");
        let way_out = matches!(kind.as_str(), "exit_sign" | "emergency_light");
        if !is_lum && !is_ctl && !way_out && !super::elemprops::is_device_kind(&base) && base != "equipment" {
            continue;
        }
        let mut store = props::read(&e.common.xdata);
        let text = |st: &props::Props, k: &str| st.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).unwrap_or_default();
        let mark = {
            let m = text(&store, "type_mark");
            lt_type(if m.is_empty() { text(&store, "type") } else { m })
        };
        // An exit sign or emergency unit built by its own kind whose mark the fixture schedule
        // lists is one of the schedule's luminaires (Q6906): in the count, unswitched by its row,
        // never a scheduled type on no plan.
        let is_lum = is_lum || (way_out && !mark.is_empty() && types.iter().any(|t| t.tag == mark));
        let circuit = text(&store, "circuit");
        let number = circuit.rsplit_once(['-', '/', '.']).map_or(String::new(), |(_, n)| n.trim().to_string());
        let hex = e.handle.hex();
        let dv = Dev {
            h: hex.clone(),
            room: text(&store, "room").to_ascii_uppercase(),
            leg: text(&store, "switch_leg").to_ascii_lowercase(),
            mark: mark.clone(),
            kind: kind.clone(),
            dimming: text(&store, "dimming"),
            product: format!(
                "{} {} {} {} {}",
                text(&store, "product"),
                text(&store, "configuration"),
                text(&store, "required_features"),
                text(&store, "device_type"),
                text(&store, "catalog_number")
            )
            .to_ascii_uppercase(),
            circuit: (text(&store, "panel").to_ascii_uppercase(), number),
            // Its level (a built device's is the level it was made on).
            level: level_key(&{
                let l = text(&store, "level");
                if l.is_empty() { super::bspec::made_level(e).unwrap_or_default() } else { l }
            }),
            at: {
                let v: Vec<f64> = text(&store, "location").split(',').filter_map(|x| x.trim().parse::<f64>().ok()).collect();
                (v.len() >= 2).then(|| [v[0], v[1]])
            },
        };
        handles.insert(hex.clone(), e.handle);
        if is_ctl {
            ctrls.push(dv);
            continue;
        }
        if !is_lum {
            if !dv.leg.is_empty() {
                others.push(dv);
            }
            continue;
        }
        if mark.is_empty() {
            lums.push(dv);
            continue;
        }
        on_plans.entry(mark.clone()).or_default().push(hex.clone());
        lums.push(dv);
        let Some(row) = types.iter().find(|t| t.tag == mark) else { continue };
        given_row += 1;
        // A submittal page header its own cut sheet contradicts (Q6336): not built, a conflict.
        if let Some(h) = store.get("submittal_header").filter(|p| p.has_value() && p.source.kind == SourceKind::Submittal) {
            let entry = header_says.entry(mark.clone()).or_insert_with(|| {
                (h.text().trim().to_string(), h.note.clone().unwrap_or_default(), h.source.doc.clone().unwrap_or_default(), Vec::new())
            });
            entry.3.push(hex.clone());
        }
        let before = store.clone();
        // Its documents' fields, its schedule row's own (shared with `bim.props.fill`, Q6590).
        let fcs = lt::apply_row(&mut store, row, &spec_says, &submittal_name, &doc_order.id);
        if store != before {
            changes.push((e.handle, store));
        }
        if !fcs.is_empty() {
            field_conflicts.entry(mark).or_insert(fcs);
        }
    }
    let d = s.doc_mut()?;
    for (h, store) in &changes {
        let _ = d.modify_entity(*h, |e| e.common.xdata = props::write(&e.common.xdata, store).into());
    }
    // The luminaires' boxes follow what their rows and submittals now say of how they mount (a
    // recessed or canless type has its own junction box).
    if !changes.is_empty() && d.embedded.contains_key(super::mepatoms::INDEX_FILE) {
        let (gone, needed) = super::mepatoms::build::sync_luminaire_boxes(d);
        result["luminaire_boxes_removed"] = json!(gone);
        result["luminaire_boxes_needed"] = json!(needed);
    }
    Ok((on_plans, field_conflicts, lums, ctrls, others, handles, given_row, header_says))
}

/// The controls' links onto the elements, both ways: each luminaire's controls and each control's
/// luminaires, with the power pack the specification calls for (a step of [`lighting_step`]).
fn lighting_links_written(
    s: &mut Session,
    links: &super::lighting::Links,
    ctrls: &[super::lighting::Dev],
    handles: &BTreeMap<String, cadaddy_doc::Handle>,
    control_lines: &[(String, String)],
) -> Result<()> {
    use super::lighting as lt;
    use cadaddy_doc::props::{self, Prop, Source, SourceKind};
    // The links onto the elements: both ways.
    let d = s.doc()?;
    let mut writes: Vec<(cadaddy_doc::Handle, props::Props)> = Vec::new();
    let joined = |v: &[String]| v.iter().take(60).cloned().collect::<Vec<_>>().join(", ");
    let ctrl_hexes: BTreeSet<&String> = ctrls.iter().map(|c| &c.h).collect();
    // What the specification's lighting control section says powers its sensors (a separate
    // power pack, Q6352): on each sensor, for the power pack rule.
    let spec_pack = super::powerpacks::spec_says(&super::powerpacks::rule(), &control_lines);
    let sensor_hexes: BTreeSet<&String> =
        ctrls.iter().filter(|c| matches!(c.kind.as_str(), "occupancy_sensor" | "vacancy_sensor")).map(|c| &c.h).collect();
    let linked: BTreeSet<&String> =
        links.control.keys().chain(links.controls.keys()).chain(links.three_way_with.keys()).chain(ctrl_hexes.iter().copied()).collect();
    for hex in linked {
        let Some(h) = handles.get(hex) else { continue };
        let Some(e) = d.model.get(*h) else { continue };
        let mut st = props::read(&e.common.xdata);
        let before = st.clone();
        let put = |st: &mut props::Props, k: &str, v: String, src: Source| {
            if !v.is_empty() && !st.get(k).is_some_and(|o| o.source.kind == SourceKind::User) {
                st.set(k, Prop::new(v, src));
            }
        };
        if let Some((text, kind, doc, _)) = links.control.get(hex) {
            put(&mut st, "control", text.clone(), if doc.is_empty() { Source::computed() } else { Source::from_doc(*kind, doc) });
        }
        let by_plan = Source::from_doc(SourceKind::Print, "switch leg letters on the plans");
        if let Some(v) = links.controlled_by.get(hex) {
            put(&mut st, "controlled_by", joined(v), by_plan.clone());
        }
        if let Some(v) = links.controls.get(hex) {
            put(&mut st, "controls", joined(v), by_plan.clone());
        }
        if let Some(v) = links.three_way_with.get(hex) {
            put(&mut st, "three_way_with", joined(v), by_plan.clone());
        }
        if let Some(why) = links.unswitched.get(hex) {
            put(&mut st, "unswitched", "yes".into(), Source::from_doc(SourceKind::Schedule, why));
        }
        // A control's catalog number its legend line names (no submittal for it).
        if links.controls.contains_key(hex) || links.three_way_with.contains_key(hex) || ctrl_hexes.contains(hex) {
            let ty = st.get("type").filter(|p| p.has_value() && p.source.kind == SourceKind::Print).map(|p| p.text());
            if let Some(cat) = ty.as_deref().and_then(lt::legend_catalog)
                && st.get("catalog_number").is_none_or(|p| !p.has_value())
            {
                put(&mut st, "catalog_number", cat, Source::from_doc(SourceKind::Legend, &format!("the legend: {}", ty.unwrap_or_default())));
            }
        }
        if let Some(why) = links.emergency.get(hex) {
            put(&mut st, "emergency", "yes".into(), Source::from_doc(SourceKind::Schedule, why));
        }
        if let Some(line) = spec_pack.as_ref().filter(|_| sensor_hexes.contains(hex)) {
            put(&mut st, super::powerpacks::CONTROL_POWER, "power pack".into(), Source::from_doc(SourceKind::Spec, line));
        }
        if st != before {
            writes.push((*h, st));
        }
    }
    let d = s.doc_mut()?;
    for (h, st) in &writes {
        let _ = d.modify_entity(*h, |e| e.common.xdata = props::write(&e.common.xdata, st).into());
    }
    Ok(())
}

/// The luminaires and controls the plans' symbols give against the built ones, by level, by typical
/// room and by unit type (a step of [`lighting_step`]).
fn lighting_counts(
    job: &GuidedJob,
    result: &Value,
    lums: &[super::lighting::Dev],
    ctrls: &[super::lighting::Dev],
    units: &BTreeMap<String, String>,
) -> (BTreeMap<String, Value>, BTreeMap<String, Value>) {
    use super::lighting::Dev;
    // The report: luminaires and switches per level and per guest-room type against the plans'
    // symbols, and the conflicts by kind.
    let is_lum_kind = |k: &str| k.contains("luminaire") || k.contains("light fixture") || k == "light";
    let is_ctl_kind = |k: &str| k.contains("switch") || k.contains("dimmer") || k.contains("sensor");
    let mut symbols: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for dv in &job.devices {
        let k = device_kind_of(dv).to_ascii_lowercase();
        let e = symbols.entry(level_key(&dv.level)).or_default();
        if is_lum_kind(&k) {
            e.0 += 1;
        } else if is_ctl_kind(&k) {
            e.1 += 1;
        }
    }
    let mut built: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums {
        built.entry(l.level.clone()).or_default().0 += 1;
    }
    for c in ctrls {
        built.entry(c.level.clone()).or_default().1 += 1;
    }
    // Each guest-room type's enlarged views' luminaires and controls (the typical rooms' table),
    // and so what each level's typical rooms should hold.
    let mut views: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for t in result["devices"]["unit_devices"].as_array().into_iter().flatten() {
        let Some(name) = t.get("unit_type").and_then(Value::as_str) else { continue };
        let mut n = (0usize, 0usize);
        for (k, v) in t.get("kinds").and_then(Value::as_object).into_iter().flatten() {
            let c = v.get("sheets").and_then(Value::as_u64).map_or(0, |c| usize::try_from(c).unwrap_or(0));
            if is_lum_kind(k) {
                n.0 += c;
            } else if is_ctl_kind(k) {
                n.1 += c;
            }
        }
        views.insert(name.to_string(), n);
    }
    let room_level: BTreeMap<String, String> = job_rooms(job)
        .into_iter()
        .filter(|r| !r.3.is_empty())
        .map(|(_, level, _, number)| (number.to_ascii_uppercase(), level_key(&level)))
        .collect();
    let mut typical: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (number, t) in units {
        if let (Some(level), Some(v)) = (room_level.get(number), views.get(t)) {
            let e = typical.entry(level.clone()).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
    }
    let in_units = |d: &Dev| units.contains_key(&d.room);
    let mut built_units: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums.iter().filter(|d| in_units(d)) {
        built_units.entry(l.level.clone()).or_default().0 += 1;
    }
    for c in ctrls.iter().filter(|d| in_units(d)) {
        built_units.entry(c.level.clone()).or_default().1 += 1;
    }
    let levels: BTreeSet<&String> = symbols.keys().chain(built.keys()).collect();
    let by_level: BTreeMap<String, Value> = levels
        .into_iter()
        .map(|l| {
            let (sl, sc) = symbols.get(l).copied().unwrap_or_default();
            let (bl, bc) = built.get(l).copied().unwrap_or_default();
            let (tl, tc) = typical.get(l).copied().unwrap_or_default();
            let (ul, uc) = built_units.get(l).copied().unwrap_or_default();
            (
                l.clone(),
                json!({
                    "luminaires": bl, "switches": bc,
                    "plan_luminaire_symbols": sl, "plan_switch_symbols": sc,
                    "guest_rooms": {"luminaires": ul, "switches": uc, "enlarged_views_luminaires": tl, "enlarged_views_switches": tc},
                }),
            )
        })
        .collect();
    // Per guest-room type: each room's luminaires and controls (fewest..most), the rooms.
    let mut per_room: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums {
        if !l.room.is_empty() {
            per_room.entry(l.room.clone()).or_default().0 += 1;
        }
    }
    for c in ctrls {
        if !c.room.is_empty() {
            per_room.entry(c.room.clone()).or_default().1 += 1;
        }
    }
    let mut by_type: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (number, t) in units {
        by_type.entry(t.clone()).or_default().push(per_room.get(number).copied().unwrap_or_default());
    }
    let by_type: BTreeMap<String, Value> = by_type
        .into_iter()
        .map(|(t, v)| {
            let range = |f: fn(&(usize, usize)) -> usize| json!([v.iter().map(f).min().unwrap_or(0), v.iter().map(f).max().unwrap_or(0)]);
            let (vl, vc) = views.get(&t).copied().unwrap_or_default();
            (
                t,
                json!({
                    "rooms": v.len(), "luminaires": range(|x| x.0), "switches": range(|x| x.1),
                    "views_luminaires": vl, "views_switches": vc,
                    "rooms_without_luminaires": v.iter().filter(|x| x.0 == 0).count(),
                }),
            )
        })
        .collect();
    (by_level, by_type)
}

/// The luminaires the plans show of each type as the job read them, built or not.
pub(crate) fn read_luminaires(job: &GuidedJob) -> BTreeMap<String, u32> {
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for d in job.devices.iter().filter(|d| matches!(device_kind_of(d), "luminaire" | "wall luminaire")) {
        let n = out.entry(super::lightsched::type_of(&d.tag)).or_default();
        *n = n.saturating_add(1);
    }
    out
}

/// A luminaire's type from its mark (`luminaire QX` → `QX`), a control's mark as printed.
pub(super) fn lt_type(mark: String) -> String {
    super::lightsched::type_of(&mark)
}

/// `bim.coderules`' receptacle circuits in GFCI places on breakers that aren't: `A-13 RCPT - ELEVATOR PIT (NEC 620.6 …)`.
pub(super) fn gfci_places(v: &Value) -> Vec<String> {
    v.get("gfci_circuits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let g = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default();
            format!("{}-{} {} ({})", g("panel"), g("circuit"), g("description"), g("rule"))
        })
        .collect()
}

/// How far a keynote's tag may be from the symbol it points at (its leader), in its text heights.
pub(super) const KEYNOTE_REACH: f64 = 8.0;
/// Two levels' riser boxes this close in plan (feet) are one riser.
pub(super) const RISER_REACH_FT: f64 = 15.0;
/// How far a stub goes into the space it is stubbed into, feet.
pub(super) const STUB_INTO_FT: f64 = 1.5;
/// Buried conduit a keynote calls for runs this far under the slab to its top, feet, and comes up
/// this far in the wall it reaches.
pub(super) const UNDER_SLAB_FT: f64 = 1.5;
pub(super) const STUB_UP_FT: f64 = 1.5;
/// Most boxes the keynotes add.
pub(super) const MAX_KEYNOTE_BOXES: usize = 400;
/// A riser's top joins its box above by a jog when the box is this far off its line, feet.
pub(super) const RISER_JOG_FT: f64 = 0.5;
/// Most penetrations the keynotes' conduit lists, rated walls the job looks through.
pub(super) const MAX_KEYNOTE_PENETRATIONS: usize = 2_000;
pub(super) const MAX_RATED_WALLS: usize = 20_000;
/// The longest note text the job's keynote lists keep, characters.
pub(super) const KEYNOTE_TEXT_CHARS: usize = 400;

/// The fire alarm plans of the set: the sheets whose title says fire alarm.
pub(super) fn fire_alarm_sheets(job: &GuidedJob) -> BTreeSet<String> {
    job.index
        .as_ref()
        .or(job.sheets.as_ref())
        .and_then(|i| i.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|sh| sh.get("title").and_then(Value::as_str).is_some_and(|t| t.to_ascii_uppercase().contains("FIRE ALARM")))
        .filter_map(|sh| sh.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase()))
        .collect()
}

/// The fire alarm plans' pages read again from the PDFs with every stroke as drawn: no
/// lettering read off strokes, no repeated clusters made blocks (an import may read a symbol's
/// circle as a letter, or keep one copy of a symbol with its neighbours for all of them).
pub(super) fn fa_pages_as_drawn(job: &GuidedJob) -> (BTreeMap<String, cadaddy_doc::Drawing>, Vec<String>) {
    let (mut out, mut notes) = (BTreeMap::new(), Vec::new());
    let wanted = fire_alarm_sheets(job);
    if wanted.is_empty() {
        return (out, notes);
    }
    let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf) else {
        notes.push("no PDF reader in this build".into());
        return (out, notes);
    };
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for c in classified.iter().take(MAX_SHEETS_SCANNED) {
        let number = c.get("number").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if out.len() >= MAX_LEGEND_SHEETS || !wanted.contains(&number) || out.contains_key(&number) {
            continue;
        }
        match sheet_page_read(job, c, &mut files, read_pdf, true) {
            Ok(d) => {
                out.insert(number, d);
            }
            Err(e) => notes.push(format!("{number}: {e}")),
        }
    }
    // Else the set index's current copy (`file#page`, a one-sheet file alone).
    let index: Vec<Value> = job.index.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    for c in index.iter().take(MAX_SHEETS_SCANNED) {
        let number = c.get("number").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if out.len() >= MAX_LEGEND_SHEETS || !wanted.contains(&number) || out.contains_key(&number) {
            continue;
        }
        let Some(source) = c.get("sources").and_then(Value::as_array).and_then(|s| s.first()).and_then(Value::as_str) else { continue };
        let (file, page) = match source.rsplit_once('#') {
            Some((f, p)) => (f, p.trim().parse::<u64>().unwrap_or(1)),
            None => (source, 1),
        };
        match sheet_page_read(job, &json!({"file": file, "page": page}), &mut files, read_pdf, true) {
            Ok(d) => {
                notes.retain(|x| !x.starts_with(&format!("{number}:")));
                out.insert(number, d);
            }
            Err(e) => notes.push(format!("{number}: {e}")),
        }
    }
    let missing: Vec<String> = wanted
        .iter()
        .filter(|n| !out.contains_key(*n) && !notes.iter().any(|x| x.starts_with(&format!("{n}:"))))
        .map(|n| format!("{n}: no file and page in the print set or its index"))
        .collect();
    notes.extend(missing);
    (out, notes)
}

/// Where a page read again sits in the model: the scale and shift that put its lettering on the
/// model's copy of the sheet, from the words written once on each (three at least, agreeing).
pub(super) fn text_fit(
    page: &[cadaddy_mepfix::sheet_facts::TextItem],
    model: &[cadaddy_mepfix::sheet_facts::TextItem],
) -> std::result::Result<(f64, cadaddy_geom::Vec2), String> {
    let once = |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| {
        let mut by: BTreeMap<String, (usize, cadaddy_geom::Vec2)> = BTreeMap::new();
        for t in texts.iter().filter(|t| t.value.trim().chars().count() >= 6 && t.at.x.is_finite() && t.at.y.is_finite()) {
            let e = by.entry(t.value.trim().to_ascii_uppercase()).or_insert((0, t.at));
            e.0 += 1;
        }
        by.into_iter().filter(|(_, (n, _))| *n == 1).map(|(k, (_, p))| (k, p)).collect::<BTreeMap<_, _>>()
    };
    let m = once(model);
    let pairs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> =
        once(page).into_iter().filter_map(|(k, p)| m.get(&k).map(|q| (p, *q))).take(MAX_FIT_PAIRS).collect();
    if pairs.len() < 3 {
        return Err(format!("{} words written once on both (3 needed)", pairs.len()));
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let mut ratios = Vec::new();
    for (i, (p, q)) in pairs.iter().enumerate() {
        for (p2, q2) in pairs.iter().skip(i + 1).take(8) {
            let dp = (*p2 - *p).len();
            if dp > 1e-6 {
                ratios.push((*q2 - *q).len() / dp);
            }
        }
    }
    let k = median(ratios).filter(|k| k.is_finite() && *k > 0.0).ok_or("no scale between the words")?;
    let (Some(x), Some(y)) = (median(pairs.iter().map(|(p, q)| q.x - k * p.x).collect()), median(pairs.iter().map(|(p, q)| q.y - k * p.y).collect()))
    else {
        return Err("no shift between the words".into());
    };
    let off = cadaddy_geom::Vec2::new(x, y);
    let span = pairs.iter().map(|(_, q)| q.x.abs().max(q.y.abs())).fold(1.0, f64::max);
    let agree = pairs.iter().filter(|(p, q)| (*p * k + off - *q).len() <= 1e-3 * span).count();
    if agree >= 3 && 2 * agree >= pairs.len() { Ok((k, off)) } else { Err(format!("{agree} of {} words in common agree on one place", pairs.len())) }
}

/// The fire alarm rows of a page's symbol lists as samples to find piece by piece: rows drawn
/// with no letter (a lettered one, `P` in a box, is read by its letter).
pub(super) fn fa_templates(
    page: &cadaddy_doc::Drawing,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    number: &str,
    fa_row: &dyn Fn(&str, &str) -> bool,
) -> Vec<super::loosesym::Template> {
    let mut out = Vec::new();
    for tb in symbol_lists(texts) {
        for (row, cell) in tb.loose_cells(page, 3) {
            if !fa_row(&row.value, number) {
                continue;
            }
            let Some(b) = super::loosesym::bounds_of(&cell) else { continue };
            let pad = 0.1 * (b[2] - b[0]).max(b[3] - b[1]);
            let lettered = texts.iter().any(|t| {
                t.value.trim().chars().count() <= 3 && t.at.x >= b[0] - pad && t.at.x <= b[2] + pad && t.at.y >= b[1] - pad && t.at.y <= b[3] + pad
            });
            if !lettered && let Some(tm) = super::loosesym::Template::new(&cell, row.value.trim(), number) {
                out.push(tm);
            }
        }
    }
    out
}

/// The SYMBOL | DESCRIPTION tables of a sheet's lettering ([`legend_tables`]), and those whose
/// DESCRIPTION header is centred over a column of rows set flush left: the column the rows under
/// the header line up on, between the SYMBOL header and the DESCRIPTION header's end.
pub(super) fn symbol_lists(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<LegendTable<'_>> {
    let mut out = legend_tables(texts);
    for tb in &mut out {
        if !tb.rows.is_empty() {
            continue;
        }
        let h = tb.h();
        let right = tb.desc_x + tb.title.chars().count() as f64 * h;
        let under: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
            .iter()
            .filter(|t| {
                t.at.y < tb.head.at.y - 0.5 * h
                    && t.at.y > tb.below
                    && t.at.x > tb.head.at.x + 2.0 * h
                    && t.at.x <= right
                    && t.value.chars().count() > 3
            })
            .collect();
        // The left edge most of them share.
        let Some(x) = under.iter().map(|t| t.at.x).max_by_key(|x| under.iter().filter(|o| (o.at.x - x).abs() <= 0.5 * h).count()) else {
            continue;
        };
        tb.desc_x = x;
        tb.rows = texts.iter().filter(|t| (t.at.x - x).abs() <= 1.5 * h && t.at.y < tb.head.at.y - 0.5 * h && t.at.y > tb.below).collect();
    }
    out
}

/// The extents of the symbol lists on a sheet ([`symbol_lists`]): the header down to its last
/// row, and well right of it.
pub(super) fn symbol_list_rects(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<[f64; 4]> {
    symbol_lists(texts)
        .iter()
        .map(|tb| {
            let h = tb.h();
            let bottom = tb.rows.iter().map(|r| r.at.y).fold(tb.head.at.y, f64::min);
            [tb.head.at.x - 4.0 * h, bottom - 2.0 * h, tb.desc_x.max(tb.head.at.x) + 120.0 * h, tb.head.at.y + 2.0 * h]
        })
        .collect()
}

/// Words paired to place a page read again, at most; index entries looked through, at most.
pub(super) const MAX_FIT_PAIRS: usize = 400;
pub(super) const MAX_SHEETS_SCANNED: usize = 2_000;

/// The SYMBOL | DESCRIPTION tables' extents on a sheet's lettering: the header down its
/// description column while the rows run on, and well right of it.
pub(super) fn symbol_table_rects(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<[f64; 4]> {
    texts
        .iter()
        .filter(|t| t.value.eq_ignore_ascii_case("SYMBOL"))
        .take(20)
        .map(|head| {
            let th = head.height;
            // Its rows: down its DESCRIPTION column (else its own) while they run on.
            let desc_x = texts
                .iter()
                .filter(|t| t.value.to_ascii_uppercase().starts_with("DESCRIPTION") && (t.at.y - head.at.y).abs() <= th && t.at.x > head.at.x)
                .map(|t| t.at.x)
                .min_by(f64::total_cmp)
                .unwrap_or(head.at.x);
            let col: Vec<f64> = texts.iter().filter(|t| t.at.y < head.at.y && (t.at.x - desc_x).abs() <= 3.0 * th).map(|t| t.at.y).collect();
            let mut ys = col;
            ys.sort_by(|a, b| b.total_cmp(a));
            let mut bottom = head.at.y;
            for y in ys {
                if bottom - y > 6.0 * th {
                    break;
                }
                bottom = y;
            }
            [head.at.x - 4.0 * th, bottom - 2.0 * th, desc_x.max(head.at.x) + 120.0 * th, head.at.y + 2.0 * th]
        })
        .collect()
}

/// What [`fa_loose_devices`] looked at: the fire alarm plans, their legends' fire alarm rows,
/// the copies of a row's sample found, and those left out (off every level, or a device read there).
#[derive(Debug, Default)]
pub(super) struct LooseStats {
    pub(super) sheets: Vec<String>,
    /// The plans read again as drawn and placed by their lettering; why others weren't.
    pub(super) as_drawn: Vec<String>,
    pub(super) unplaced: Vec<String>,
    pub(super) rows: usize,
    pub(super) found: usize,
    pub(super) off_level: usize,
    pub(super) unplaceable: usize,
    pub(super) read_already: usize,
}

/// The symbols with no mark on the fire alarm plans (Q6167): the loose strokes of each copy of
/// a fire alarm legend row's drawn sample, outside the legend tables and away from the devices
/// already read, each a fire alarm device of its row (`STROBE`, `HORN/STROBE`), the row its source.
pub(super) fn fa_loose_devices(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    legend: &BTreeMap<Shape, (String, String)>,
    have: &[super::readers::ReadDevice],
    pages: &BTreeMap<String, cadaddy_doc::Drawing>,
    place: &dyn Fn([f64; 2], &str) -> Option<[f64; 2]>,
) -> (Vec<super::readers::ReadDevice>, LooseStats) {
    let r = super::scope::rules();
    let mut stats = LooseStats::default();
    let fire_alarm = fire_alarm_sheets(job);
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<super::readers::ReadDevice> = Vec::new();
    for span in job.sheet_spans.iter().filter(|sp| fire_alarm.contains(&sp.sheet.split('/').next().unwrap_or(&sp.sheet).trim().to_ascii_uppercase()))
    {
        stats.sheets.push(span.sheet.clone());
        // The sheet's text: its letters' height sizes a symbol; its legend tables are left out.
        let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = d
            .model
            .iter()
            .filter(|e| e.handle.0 >= span.lo && e.handle.0 < span.hi)
            .filter_map(|e| match &e.kind {
                cadaddy_doc::EntityKind::Text(t) if t.height.is_finite() && t.height > 0.0 => Some(cadaddy_mepfix::sheet_facts::TextItem {
                    value: t.value.trim().to_string(),
                    at: t.insert.xy(),
                    height: t.height,
                    rotation: t.rotation,
                }),
                _ => None,
            })
            .take(MAX_SHEET_TEXTS)
            .collect();
        let mut heights: Vec<f64> = texts.iter().filter(|t| t.value.chars().count() <= 3).map(|t| t.height).collect();
        heights.sort_by(f64::total_cmp);
        let Some(&h) = heights.get(heights.len() / 2) else { continue };
        let tables = symbol_table_rects(&texts);
        let max_size = 6.0 * h;
        // A fire alarm row: its words say so, or a fire alarm plan's legend holds it (an
        // electrical legend's `SPEAKER` or `AUDIO/VISUAL OUTLET` is a low voltage device).
        let fa_row = |w: &str, sheet: &str| {
            let u = w.to_ascii_uppercase();
            r.fa_kind_of(w).is_some()
                && (u.contains("FIRE ALARM")
                    || u.contains("F.A.")
                    || fire_alarm.contains(&sheet.split('/').next().unwrap_or(sheet).trim().to_ascii_uppercase()))
        };
        // The sheet as drawn (its page read again with every stroke kept), where it is in the
        // model by the lettering both carry: its legend rows' samples found piece by piece.
        let number = span.sheet.split('/').next().unwrap_or(&span.sheet).trim().to_ascii_uppercase();
        let raw = pages.get(&number).and_then(|page| {
            let ptexts = cadaddy_mepfix::sheet_facts::texts(page);
            match text_fit(&ptexts, &texts) {
                Ok(fit) => Some((page, ptexts, fit)),
                Err(why) => {
                    stats.unplaced.push(format!("{number}: {why}"));
                    None
                }
            }
        });
        let found = match raw {
            Some(_) if !done.insert(number.clone()) => Vec::new(),
            Some((page, ptexts, (k, off))) => {
                let templates = fa_templates(page, &ptexts, &number, &fa_row);
                stats.rows = stats.rows.max(templates.len());
                stats.as_drawn.push(number.clone());
                super::loosesym::find_by_parts(page, 0, u64::MAX, &templates, &symbol_list_rects(&ptexts))
                    .into_iter()
                    .map(|f| super::loosesym::Found { at: f.at * k + off, handles: Vec::new(), size: f.size * k, ..f })
                    .collect()
            }
            None => {
                stats.rows = stats.rows.max(legend.values().filter(|(w, sheet)| fa_row(w, sheet)).count());
                super::loosesym::find(d, span.lo, span.hi, legend, &fa_row, max_size, &tables)
            }
        };
        stats.found += found.len();
        for f in found {
            let on_sheet = [f.at.x, f.at.y];
            let Some(region) = job.level_at(on_sheet).filter(|g| super::printmep::building_level(&g.level)) else {
                stats.off_level += 1;
                continue;
            };
            // Onto its level's plan, as the devices read there were.
            let Some(at) = place(on_sheet, &region.level) else {
                stats.unplaceable += 1;
                continue;
            };
            let Some(kind) = r.fa_kind_of(&f.row) else { continue };
            let tag = kind.to_ascii_uppercase();
            // This symbol read there already (found before, or read with no mark): not twice. A
            // device another mark names beside it (a horn/strobe by its pull station's `P`) is
            // another device.
            let near = 0.5 * if f.size.is_finite() && f.size > 0.0 { f.size.min(max_size) } else { max_size };
            let same = |dv: &super::readers::ReadDevice| dv.tag.trim().is_empty() || dv.tag.eq_ignore_ascii_case(&tag);
            if have.iter().chain(out.iter()).any(|dv| same(dv) && (dv.at[0] - at[0]).hypot(dv.at[1] - at[1]) <= near) {
                stats.read_already += 1;
                continue;
            }
            out.push(super::readers::ReadDevice {
                tag,
                at,
                sheet: span.sheet.clone(),
                level: region.level.clone(),
                handle: f.handles.first().map(|x| x.hex()).unwrap_or_default(),
                kind: "fire alarm device".into(),
                kind_source: format!("{} legend: {}", f.legend_sheet, f.row),
                ..super::readers::ReadDevice::default()
            });
        }
    }
    (out, stats)
}

/// The electrical legends' designations (`3=3-WAY`, `OS2=WALL MOUNTED OCCUPANCY SENSOR …`) on the
/// job's electrical sheets (each imported sheet's objects: its legend and note sheets too).
pub(super) fn legend_designations(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> BTreeMap<String, String> {
    let spans: Vec<(u64, u64)> = job
        .sheet_spans
        .iter()
        .filter(|sp| cadaddy_mepfix::sheet_facts::discipline_of(sp.sheet.split('/').next().unwrap_or(&sp.sheet)).eq_ignore_ascii_case("E"))
        .map(|sp| (sp.lo, sp.hi))
        .collect();
    if spans.is_empty() {
        return BTreeMap::new();
    }
    let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = d
        .model
        .iter()
        .filter(|e| spans.iter().any(|(lo, hi)| (*lo..*hi).contains(&e.handle.0)))
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.value.contains('=') => Some(cadaddy_mepfix::sheet_facts::TextItem {
                value: t.value.trim().to_string(),
                at: t.insert.xy(),
                height: t.height,
                rotation: t.rotation,
            }),
            _ => None,
        })
        .take(MAX_LEGEND_TEXTS)
        .collect();
    cadaddy_mepfix::device_types::designations(&texts)
}

/// Most texts of one structural plan sheet looked at for its notes (Q6789).
pub(super) const MAX_SECTION_NOTE_TEXTS: usize = 50_000;
/// Most `KEY=MEANING` texts looked at for the legends' designations.
pub(super) const MAX_LEGEND_TEXTS: usize = 5_000;
/// Most electrical sheets read again for a legend the job's drawing doesn't hold.
pub(super) const MAX_LEGEND_SHEETS: usize = 6;
/// Most of a discipline's sheets (not its plans) read again from their files for their
/// schedules, diagrams and legends.
pub(super) const MAX_PAGES_READ_AGAIN: usize = 12;

/// The mounting heights the notes of the set's sheets that aren't plans list (`9. WIRING
/// DEVICE MOUNTED HEIGHTS: … RECEPTACLES 1'-4" CENTERLINE`, an accessibility sheet's `WATER
/// CLOSETS (TO TOP OF SEAT): STANDARD = …`), each with its sheet.
pub(super) fn mount_notes(job: &GuidedJob) -> Vec<cadaddy_walk3d::MountNote> {
    let mut out: Vec<cadaddy_walk3d::MountNote> = Vec::new();
    for disc in cadaddy_mepfix::wordrules::words("sheets.mount_note_disciplines") {
        for (number, d) in non_plan_pages(job, disc) {
            let texts = cadaddy_mepfix::sheet_facts::texts(&d);
            for l in super::mountlist::read_lists(&texts) {
                let n = l.to_note(&number);
                if out.len() < super::mountlist::MAX_ENTRIES && !out.iter().any(|o| o.subject == n.subject && o.text == n.text) {
                    out.push(n);
                }
            }
        }
    }
    out
}
