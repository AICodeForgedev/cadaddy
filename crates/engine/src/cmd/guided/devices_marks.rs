//! Devices and marks: the marks' readers the census and the build share (circuit labels, type marks,
//! fixture outlines, junctions, keynoted devices, exclusions, unit booking, the fire alarm sheets).

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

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
    dv.kind == Kind::PlumbingFixtureWords || dv.kind == Kind::PlumbingStackWords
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
            c.fates.push((h, MarkFate::duplicate(dv.kind.as_str(), kept_handle, &why)));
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
    dv.kind.as_str().contains("luminaire") || dv.ifc_class == "IfcLightFixture"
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
        |dv: &super::readers::ReadDevice| if dv.kind.is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.to_string() };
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

/// The buildings each sheet's title names (by [`sheet_key`]; [`cadaddy_mepfix::buildings::named_in`]):
/// only the sheets naming some.
pub(super) fn sheet_buildings(job: &GuidedJob) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let classified = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array);
    for c in classified.into_iter().flatten() {
        let (Some(n), Some(t)) = (c.get("number").and_then(Value::as_str), c.get("title").and_then(Value::as_str)) else { continue };
        let names = cadaddy_mepfix::buildings::named_in(t);
        if !names.is_empty() {
            out.entry(sheet_key(n)).or_default().extend(names);
        }
    }
    out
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
    let (mut drop, _) = super::identity::duplicate_devices(d, &sheets, upf, &census.placed);
    // Two sheets naming different buildings (`ELECTRICAL PLAN S. BLDG`, `... N. BLDG`: one plan
    // drawn for each of two buildings built alike) show two places, however alike their drawings:
    // a device on each is two devices (Q6952).
    let named = sheet_buildings(job);
    let apart = |a: &str, b: &str| match (named.get(&sheet_key(a)), named.get(&sheet_key(b))) {
        (Some(x), Some(y)) => x.is_disjoint(y),
        _ => false,
    };
    drop.retain(|i, k| match (census.placed.get(*i), census.placed.get(*k)) {
        (Some(dv), Some(kept)) => !apart(&dv.sheet, &kept.sheet),
        _ => true,
    });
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
pub(super) fn circuit_head(tag: &str) -> String {
    tag.trim().rsplit_once('-').map_or_else(String::new, |(head, _)| head.trim().to_ascii_uppercase())
}

/// The panels the electrical sheets letter circuits of (Q6887): the head of every circuit-shaped
/// word or tag that is no luminaire type. A head only scheduled types carry (`W7` of `W7-3` and
/// `W7-5`, the rows of a fixture schedule) is a type family, no panel.
pub(super) fn circuit_heads(words: &BTreeSet<String>, luminaire_mark: &dyn Fn(&str) -> bool) -> BTreeSet<String> {
    words.iter().filter(|w| is_circuit_tag(w) && !luminaire_mark(w)).map(|w| circuit_head(w)).filter(|h| !h.is_empty()).collect()
}

/// How far from an occupancy sensor its leg letter is printed, in the letter's heights.
pub(super) const SENSOR_LEG_H: f64 = 4.0;
/// The devices `devices` read on each sheet, by kind: `{sheet: {kind: count}}` (Q6885).
pub(super) fn devices_by_sheet(devices: &[super::readers::ReadDevice]) -> serde_json::Map<String, Value> {
    let mut by: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for d in devices {
        let sheet = d.sheet.split('/').next().unwrap_or(&d.sheet).trim();
        let kind = if d.kind.as_str().trim().is_empty() { Kind::Device.as_str() } else { d.kind.as_str().trim() };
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
        .filter(|dv| !dv.connection.trim().is_empty() && dv.kind.as_str().contains("luminaire"))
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
        let kind = if dv.kind.as_str().trim().is_empty() { super::readers::device_kind(&dv.tag) } else { dv.kind.as_str().trim() };
        let sheet = sheet_key(dv.sheet.split('/').next().unwrap_or(&dv.sheet));
        kind != "switch" || disciplines.get(&sheet).or_else(|| disciplines.get(&sheet_key(&dv.sheet))).is_none_or(|d| electrical.contains(d))
    });
    before.saturating_sub(devices.len())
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
                    out.notes.push(json!({key::KEYNOTE: cite, "forbids": x.say, "limited_by": w}));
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
                out.notes.push(json!({key::KEYNOTE: cite, "forbids": x.say, "phrase": x.phrase, "rooms": names, "rooms_by": by, "levels": levels}));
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
        let Some(room) = e.properties.get(key::ROOM).filter(|r| !r.is_empty()) else { continue };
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
            let plumbing = dv.kind.as_str().starts_with("plumbing") || dv.kind.as_str().starts_with("fire alarm");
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
            let Some(dv) = devices.get(i).filter(|dv| dv.kind.as_str().starts_with("plumbing")) else { continue };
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
    let connection = |dv: &super::readers::ReadDevice| dv.kind == Kind::EquipmentConnectionWords && !dv.tag.trim().is_empty();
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
    dv.kind.as_str().to_ascii_lowercase().contains("luminaire") || dv.ifc_class.eq_ignore_ascii_case("IfcLightFixture")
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
