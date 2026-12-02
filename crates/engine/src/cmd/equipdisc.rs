//! Each piece of equipment that carries its circuit gets its connection (Q6624,
//! `E-EQUIP-DISCONNECT`, trade practice rules data).
//!
//! A heat pump, a fan or an outdoor air unit whose plan tag (or record) names its circuit is a
//! load to route, whether or not the plans draw a device at it. Where no device of that circuit
//! stands at it:
//!
//! 1. a disconnect the plans draw beside it with no circuit of its own takes the circuit (drawn);
//! 2. else its connection is built beside its housing on the side toward its panel: a disconnect
//!    for a motor or air-conditioning load (NEC 440.14, 430.102(B)), a receptacle for a
//!    cord-and-plug unit (NEC 440.13), else an equipment connection, inferred, the rule's basis
//!    on it, its equipment named (`serves`, `serves_handle`).
//!
//! The router then routes the circuit to it, and on from it to the equipment's terminal box (its
//! whip). Worked out again before every routing: what an earlier pass built goes first, so a
//! connection follows its equipment and its circuit as they stand.

use cadaddy_mepfix::key;
use std::collections::BTreeMap;

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, RawTag, Space};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment};
use serde_json::{Value, json};

use super::propfill::WithNote;

/// The trade practice rule the connection comes from.
pub(crate) const RULE: &str = "E-EQUIP-DISCONNECT";
/// The property a connection this step built carries (its value the rule's id).
pub(crate) const PLACED_BY: &str = "placed_by";
/// The equipment a connection serves, by handle (hex): the router's whip ends there.
pub(crate) const SERVES_HANDLE: &str = "serves_handle";
/// The property that says where a built connection's disconnect is (Q6763).
pub(crate) const DISCONNECT: &str = "disconnect";
/// Its value for a unit that brings its own disconnect.
pub(crate) const INTEGRAL: &str = "integral with the unit (factory or unit mounted)";
/// Elements looked at, at most.
const MAX_ELEMENTS: usize = 2_000_000;
/// Pieces of equipment given a connection in one pass, at most.
const MAX_LOADS: usize = 20_000;
/// Rows listed in the report, at most.
const MAX_LISTED: usize = 200;
/// A note's characters cited, at most.
const MAX_NOTE_CHARS: usize = 240;
/// Notes looked at for one unit, at most.
const MAX_NOTES: usize = 64;

/// The rule's numbers and words, from its data.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    reach_ft: f64,
    at_ft: f64,
    drawn_reach_ft: f64,
    gap_in: f64,
    mount_in: f64,
    high_bottom_ft: f64,
    connection_kinds: Vec<String>,
    disconnect_words: Vec<String>,
    receptacle_words: Vec<String>,
    box_words: Vec<String>,
    electrical_columns: Vec<String>,
    sizes_in: BTreeMap<String, [f64; 3]>,
    basis: String,
    /// Q6763: the words that say a unit brings its own disconnect: whole phrases (the code
    /// rules' E-EQUIP-ELEC `unit_disconnect_words`), else a disconnect's word and a qualifier in
    /// one sentence; the words that say it does not; the properties read as notes; the drawn
    /// connection kinds that take a unit's circuit.
    integral_phrases: Vec<String>,
    integral_qualifiers: Vec<String>,
    disconnect_terms: Vec<String>,
    not_integral_words: Vec<String>,
    note_props: Vec<String>,
    adopt_kinds: Vec<String>,
}

/// Words as whole words: upper case, anything but letters and digits a space, a space each side.
fn spaced(s: &str) -> String {
    let w: Vec<String> = s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    format!(" {} ", w.join(" "))
}

/// Whether `text` holds any of `words` (each the start of a whole word: `REFRIGERAT` finds
/// `REFRIGERATION`).
fn has_any(text: &str, words: &[String]) -> bool {
    let t = spaced(text);
    words.iter().any(|w| {
        let w = spaced(w);
        let w = w.trim_end();
        !w.trim().is_empty() && t.contains(w)
    })
}

impl Rule {
    pub(crate) fn read() -> Self {
        let d = super::provenance::rule_data(RULE);
        let num = |k: &str, or: f64, most: f64| d.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(or).min(most);
        let words = |k: &str| -> Vec<String> {
            d.get(k)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(200)
                .filter_map(Value::as_str)
                .map(|w| w.trim().to_ascii_uppercase())
                .filter(|w| !w.is_empty())
                .collect()
        };
        let mut sizes_in: BTreeMap<String, [f64; 3]> = BTreeMap::new();
        if let Some(m) = d.get("sizes_in").and_then(Value::as_object) {
            for (k, v) in m.iter().take(20) {
                let n: Vec<f64> = v.as_array().into_iter().flatten().filter_map(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0).collect();
                if let [a, b, c] = n.as_slice() {
                    sizes_in.insert(k.to_ascii_lowercase(), [a.min(60.0), b.min(60.0), c.min(60.0)]);
                }
            }
        }
        Rule {
            reach_ft: num("reach_ft", 50.0, 500.0),
            at_ft: num("at_ft", 10.0, 100.0),
            drawn_reach_ft: num("drawn_reach_ft", 15.0, 100.0),
            gap_in: num("gap_in", 12.0, 120.0),
            mount_in: num("mount_in", 48.0, 240.0),
            high_bottom_ft: num("high_bottom_ft", 7.0, 100.0),
            connection_kinds: words("connection_kinds"),
            disconnect_words: words("disconnect_words"),
            receptacle_words: words("receptacle_words"),
            box_words: words("box_words"),
            electrical_columns: words("electrical_columns"),
            sizes_in,
            basis: super::provenance::rule(RULE).basis_for(""),
            integral_phrases: super::coderules::rules()
                .into_iter()
                .find(|r| r.id == "E-EQUIP-ELEC")
                .map(|r| r.unit_disconnect_words.into_iter().chain(r.unit_disconnect_more_words).map(|w| w.trim().to_ascii_uppercase()).collect())
                .unwrap_or_default(),
            integral_qualifiers: words("integral_qualifiers"),
            disconnect_terms: words("disconnect_terms"),
            not_integral_words: words("not_integral_words"),
            note_props: words("note_props").into_iter().map(|w| w.to_ascii_lowercase()).collect(),
            adopt_kinds: words("adopt_kinds"),
        }
    }

    /// Whether a note says the unit brings its own disconnect (factory or unit mounted, integral):
    /// one of its sentences has a whole phrase that says so, or a disconnect's word and a
    /// qualifier, and none of the words that say it does not (`NOT FACTORY MOUNTED`, `FIELD
    /// INSTALLED`).
    pub(crate) fn says_integral(&self, text: &str) -> bool {
        text.split(['.', ';', '|', '\n']).take(400).any(|sentence| {
            !has_any(sentence, &self.not_integral_words)
                && (has_any(sentence, &self.integral_phrases)
                    || (has_any(sentence, &self.disconnect_terms) && has_any(sentence, &self.integral_qualifiers)))
        })
    }

    /// The first of `notes` (where each is from, its text) that says the unit brings its own
    /// disconnect, cited: `<where>: <text>`.
    fn integral_in(&self, notes: &[(String, String)]) -> Option<String> {
        notes.iter().find(|(_, t)| self.says_integral(t)).map(|(w, t)| format!("{w}: {}", t.chars().take(MAX_NOTE_CHARS).collect::<String>().trim()))
    }

    /// The notes an element's properties hold (`keynote`, `remarks`…: the rule's `note_props`).
    fn notes_of(&self, ps: &Props) -> String {
        let mut out: Vec<String> = Vec::new();
        for k in &self.note_props {
            if let Some(v) = ps.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).filter(|v| !v.is_empty()) {
                out.push(v);
            }
        }
        out.join(" | ")
    }

    /// Whether a drawn device of `kind` with no circuit of its own beside a unit is its
    /// connection and takes its circuit (the rule's `adopt_kinds`; else a disconnect).
    fn adopts(&self, kind: &str) -> bool {
        if self.adopt_kinds.is_empty() { Self::is_disconnect(kind) } else { has_any(kind, &self.adopt_kinds) }
    }

    /// The box of a connection of `kind` (inches: along the housing, out from it, high).
    fn size_of(&self, kind: &str) -> [f64; 3] {
        self.sizes_in.get(kind).copied().unwrap_or(match kind {
            "disconnect" => [8.0, 5.0, 14.0],
            "receptacle" => [2.25, 2.0, 4.0],
            _ => [4.0, 4.0, 2.125],
        })
    }

    /// What connection equipment described by `words` takes: a disconnect, a receptacle or an
    /// equipment connection.
    pub(crate) fn connection_for(&self, words: &str) -> &'static str {
        if has_any(words, &self.receptacle_words) {
            "receptacle"
        } else if has_any(words, &self.disconnect_words) {
            "disconnect"
        } else {
            "equipment connection"
        }
    }

    /// Whether a device of `kind` is a connection (an equipment connection, a disconnect, a
    /// junction box at a motor).
    pub(crate) fn is_connection(&self, kind: &str) -> bool {
        has_any(kind, &self.connection_kinds)
    }

    /// Whether a schedule row is an electrical load's: one of its electrical columns (volts, MCA,
    /// MOCP) printed with a number.
    fn electrical_row(&self, properties: &BTreeMap<String, String>) -> bool {
        properties.iter().take(200).any(|(k, v)| v.chars().any(|c| c.is_ascii_digit()) && has_any(k, &self.electrical_columns))
    }

    /// Whether a device of `kind` is a disconnect.
    fn is_disconnect(kind: &str) -> bool {
        has_any(kind, &["DISCONNECT".to_string(), "SAFETY SWITCH".to_string()])
    }
}

/// A circuit label as one key (`LP1-2,4`): the panel and its numbers, else as written.
pub(crate) fn circuit_key(label: &str) -> String {
    match super::printcond::parse_circuit(label) {
        Some((p, n)) => format!("{p}-{n}"),
        None => label.split_whitespace().collect::<String>().to_ascii_uppercase(),
    }
}

/// The circuit (`LP1-2,4`) and panel a piece of equipment carries: its element's properties
/// (filled in or set), else its build record's (`prop:CIRCUIT`, `prop:PANEL`; a bare number with
/// its panel beside it; a whole schedule cell, Q6733, its schedule's circuit), and the typical
/// panel copy it names (its unit's own panel, empty when none). None: no circuit a router can name.
pub(crate) fn circuit_of(e: &Entity, cells: &super::circuitcell::Panels) -> Option<(String, String, String)> {
    let ps = props::read(&e.common.xdata);
    let text = |k: &str| ps.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).filter(|v| !v.is_empty());
    let made = |k: &str| super::bimlook::made_prop(e, k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let (circuit, panel) = match text(key::CIRCUIT) {
        Some(c) => (c, text(key::PANEL)),
        None => (made("CIRCUIT")?, made("PANEL")),
    };
    let unit = text(super::propfill::UNIT_PANEL).unwrap_or_default();
    if let Some(cell) = super::circuitcell::read(&circuit, panel.as_deref(), cells).filter(super::circuitcell::Cell::says_more) {
        let unit = if unit.is_empty() { cell.copy.clone().unwrap_or_default() } else { unit };
        return Some((cell.circuit(), cell.panel, unit));
    }
    let label = match super::printcond::parse_circuit(&circuit) {
        Some((p, n)) => format!("{p}-{n}"),
        None => {
            let p = panel.clone()?;
            let (p2, n) = super::printcond::parse_circuit(&format!("{}-{}", p.trim(), circuit.trim()))?;
            format!("{p2}-{n}")
        }
    };
    let panel = super::printcond::parse_circuit(&label).map(|(p, _)| p).or(panel).unwrap_or_default();
    Some((label, panel, unit))
}

/// A device of the model as this step sees it.
struct Device {
    handle: Handle,
    level: String,
    circuit: String,
    kind: String,
    at: Vec2,
    placed: bool,
    /// The equipment it names as the one it serves (`serves`, `equipment`), upper case.
    serves: String,
    /// Its notes (keynotes, remarks).
    notes: String,
}

/// A piece of equipment that carries its circuit.
struct Load {
    handle: Handle,
    tag: String,
    level: String,
    words: String,
    circuit: String,
    panel: String,
    /// The typical panel copy its circuit names (its unit's own panel); empty when none.
    unit: String,
    lo: Vec3,
    hi: Vec3,
    off: Vec2,
    /// What its own documents say of it: (where, the text): its schedule row, its element's
    /// notes, its panel schedule's line, its submittal.
    notes: Vec<(String, String)>,
}

impl Load {
    fn lo2(&self) -> Vec2 {
        Vec2::new(self.lo.x, self.lo.y)
    }
    fn hi2(&self) -> Vec2 {
        Vec2::new(self.hi.x, self.hi.y)
    }
    /// How far a plan point is from its housing (0 inside it).
    fn gap(&self, p: Vec2) -> f64 {
        let dx = (self.lo.x - p.x).max(p.x - self.hi.x).max(0.0);
        let dy = (self.lo.y - p.y).max(p.y - self.hi.y).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }
    /// How far another plan box is from its housing (0 where they overlap).
    fn box_gap(&self, lo: Vec2, hi: Vec2) -> f64 {
        let dx = (self.lo.x - hi.x).max(lo.x - self.hi.x).max(0.0);
        let dy = (self.lo.y - hi.y).max(lo.y - self.hi.y).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }
}

/// What a unit's own documents say of it, for its disconnect: its schedule row (each column),
/// its element's notes, the panel schedule lines that name it, its submittal's word that it
/// brings its own disconnect.
fn own_notes(rule: &Rule, sp: &BuildingSpec, rec: Option<&MepEquipment>, ps: &Props, tag: &str, panel: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some(q) = rec {
        let what = if q.title.trim().is_empty() { "its schedule row".to_string() } else { format!("its row of the {}", q.title.trim()) };
        for (k, v) in q.properties.iter().take(MAX_NOTES) {
            out.push((what.clone(), format!("{k}: {v}")));
        }
    }
    let own = rule.notes_of(ps);
    if !own.is_empty() {
        out.push(("its notes".to_string(), own));
    }
    let tag_up = tag.trim().to_ascii_uppercase();
    if !tag_up.is_empty() {
        for p in sp.mep.panel_schedules.iter().filter(|p| panel.trim().is_empty() || p.panel.trim().eq_ignore_ascii_case(panel.trim())).take(500) {
            for c in p.circuits.iter().take(500) {
                let names = c.description.to_ascii_uppercase().split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-').any(|w| w == tag_up);
                if names && out.len() < MAX_NOTES {
                    out.push((format!("panel {} circuit {}", p.panel, c.number), c.description.clone()));
                }
            }
        }
        if let Some(x) = sp.mep.equipment_electrical.iter().find(|x| x.unit_disconnect && x.tag.trim().eq_ignore_ascii_case(&tag_up)) {
            let from = if x.source.trim().is_empty() { "its submittal".to_string() } else { format!("its submittal ({})", x.source.trim()) };
            out.push((from, "unit-mounted disconnect".to_string()));
        }
    }
    out
}

/// Whether a unit's schedule row, its panel schedule line or its submittal says it brings its
/// own disconnect (factory or unit mounted, integral; Q6763), cited.
pub(crate) fn record_says_integral(rule: &Rule, sp: &BuildingSpec, q: &MepEquipment) -> Option<String> {
    let panel = q.properties.get("PANEL").map(String::as_str).unwrap_or_default();
    rule.integral_in(&own_notes(rule, sp, Some(q), &Props::default(), &q.tag, panel))
}

/// The record property a plan keynote by a unit's tag is kept in (Q6763).
pub(crate) const PLAN_KEYNOTE: &str = "PLAN KEYNOTE";

/// The units plan keynotes speak of: for each marker (its note as cited, where it is, how far
/// its unit's tag may be), the nearest text that is one of `tags` (a unit's tag as the plan
/// prints it, `EF-3`) within its reach. (The tag, the note.)
pub(crate) fn keyed_units(
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    markers: &[(String, [f64; 2], f64)],
    tags: &[String],
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let named: Vec<(&cadaddy_mepfix::sheet_facts::TextItem, String)> = texts
        .iter()
        .take(MAX_ELEMENTS)
        .filter_map(|t| {
            let v = t.value.trim().to_ascii_uppercase();
            tags.iter().find(|g| g.trim().eq_ignore_ascii_case(&v)).map(|g| (t, g.trim().to_string()))
        })
        .collect();
    for (note, at, reach) in markers.iter().take(MAX_LOADS) {
        let near = named
            .iter()
            .map(|(t, g)| (g, (t.at.x - at[0]).hypot(t.at.y - at[1])))
            .filter(|(_, d)| d.is_finite() && *d <= *reach)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((g, _)) = near
            && !out.iter().any(|(t, n)| t.as_str() == g.as_str() && n == note)
        {
            out.push((g.to_string(), note.clone()));
        }
    }
    out
}

/// Fields of a plan tag that name the equipment a device serves.
const SERVES_FIELDS: [&str; 2] = ["equipment", key::SERVES];
/// How far a device may stand from the plan tag it was built from, feet.
const TAG_SPOT_FT: f64 = 2.0;

/// Each device the equipment it serves and its notes from the plan tag it was built from (the
/// tag of its level at its spot, within [`TAG_SPOT_FT`]) where its own properties give none: a
/// tag's `equipment` / `serves` field and its notes are not all carried onto the element.
fn name_devices(devices: &mut [Device], tags_at: &[(&cadaddy_walk3d::tags::ElementTag, Vec2)], rule: &Rule, upf: f64) {
    let cell = (TAG_SPOT_FT * upf).max(1e-6);
    let key = |level: &str, p: Vec2| (level.trim().to_ascii_lowercase(), (p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: BTreeMap<(String, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, (t, at)) in tags_at.iter().enumerate() {
        let names = SERVES_FIELDS.iter().any(|k| t.fields.get(*k).is_some_and(|f| !f.value.trim().is_empty()));
        let noted = rule.note_props.iter().any(|k| t.fields.get(k.as_str()).is_some_and(|f| !f.value.trim().is_empty()));
        if (names || noted) && at.x.is_finite() && at.y.is_finite() {
            grid.entry(key(&t.level, *at)).or_default().push(i);
        }
    }
    if grid.is_empty() {
        return;
    }
    for dv in devices.iter_mut() {
        if !dv.serves.is_empty() && !dv.notes.is_empty() {
            continue;
        }
        let (l, cx, cy) = key(&dv.level, dv.at);
        let mut best: Option<(f64, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for i in grid.get(&(l.clone(), cx + dx, cy + dy)).into_iter().flatten() {
                    let Some((_, at)) = tags_at.get(*i) else { continue };
                    let d = (*at - dv.at).len();
                    if d <= cell && best.is_none_or(|b| d < b.0) {
                        best = Some((d, *i));
                    }
                }
            }
        }
        let Some((t, _)) = best.and_then(|(_, i)| tags_at.get(i)) else { continue };
        if dv.serves.is_empty() {
            dv.serves = SERVES_FIELDS
                .iter()
                .find_map(|k| t.fields.get(*k).map(|f| f.value.trim().to_ascii_uppercase()).filter(|v| !v.is_empty()))
                .unwrap_or_default();
        }
        if dv.notes.is_empty() {
            let notes: Vec<String> = rule
                .note_props
                .iter()
                .filter_map(|k| t.fields.get(k.as_str()).map(|f| f.value.trim().to_string()).filter(|v| !v.is_empty()))
                .collect();
            dv.notes = notes.join(" | ");
        }
    }
}

/// Whether two plan boxes overlap.
fn overlap(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> bool {
    a.0.x < b.1.x && b.0.x < a.1.x && a.0.y < b.1.y && b.0.y < a.1.y
}

/// The record of a built piece of equipment (its tag and level).
fn record<'a>(sp: &'a BuildingSpec, tag: &str, level: &str) -> Option<&'a MepEquipment> {
    sp.mep.equipment.iter().find(|q| q.tag.eq_ignore_ascii_case(tag) && q.level.trim().eq_ignore_ascii_case(level.trim()))
}

/// Whether a built element is a connection this step placed.
pub(crate) fn placed_here(e: &Entity) -> bool {
    props::read(&e.common.xdata).get(PLACED_BY).is_some_and(|p| p.text() == RULE)
}

/// Give each piece of equipment that carries its circuit its connection where no device of its
/// circuit stands at it (see the module docs). What an earlier pass placed goes first. The
/// report: how many loads, connected already, drawn disconnects that took their circuit, built,
/// and why any was left.
pub(crate) fn place(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    let rule = Rule::read();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let cells = super::circuitcell::Panels::of(sp);
    // An earlier pass's connections go; the drawn disconnects it gave a circuit keep theirs (set
    // again below, the same).
    // One placed or moved by hand stays as it stands (Q6722): its load is connected by it.
    let old: Vec<Handle> =
        d.model.iter().take(MAX_ELEMENTS).filter(|e| placed_here(e) && !super::overrides::hand_edited(e)).map(|e| e.handle).collect();
    for h in &old {
        d.model.remove(*h);
    }
    // The equipment an earlier pass found a device beside to be the connection of (Q6748): found
    // again below, so it follows its equipment as it stands.
    let found_before: Vec<Handle> = d
        .model
        .iter()
        .take(MAX_ELEMENTS)
        .filter(|e| props::read(&e.common.xdata).get(SERVES_HANDLE).is_some_and(|p| p.source.kind == SourceKind::Computed))
        .map(|e| e.handle)
        .collect();
    for h in &found_before {
        let _ = d.modify_entity(*h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.remove(SERVES_HANDLE);
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    let served_by_hand: std::collections::BTreeSet<Handle> = d
        .model
        .iter()
        .take(MAX_ELEMENTS)
        .filter(|e| super::overrides::hand_edited(e))
        .filter_map(|e| props::read(&e.common.xdata).get(SERVES_HANDLE).and_then(|p| Handle::parse_hex(p.text().trim())))
        .collect();
    let gear_words: Vec<String> = super::conduitroute::rules().gear.kinds.iter().map(|w| w.to_ascii_uppercase()).collect();
    let mut devices: Vec<Device> = Vec::new();
    let mut loads: Vec<Load> = Vec::new();
    let mut boxes = 0usize;
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if super::wallgen::made_as(e).as_deref() == Some("device") {
            let Some((lo, hi)) = super::conduitroute::mesh_box(e) else { continue };
            let off = super::bspec::stacked_by(e);
            let ps = props::read(&e.common.xdata);
            devices.push(Device {
                handle: e.handle,
                level: super::bspec::made_level(e).unwrap_or_default(),
                circuit: ps
                    .get(key::CIRCUIT)
                    .map(Prop::text)
                    .map(|c| circuit_key(&super::propfill::split_switch_leg(c.trim()).0))
                    .unwrap_or_default(),
                kind: ps.get(key::KIND).map(Prop::text).unwrap_or_default().replace('_', " "),
                at: Vec2::new((lo.x + hi.x) / 2.0 - off.x, (lo.y + hi.y) / 2.0 - off.y),
                placed: false,
                serves: ps.get(key::SERVES).or_else(|| ps.get("equipment")).map(|p| p.text().trim().to_ascii_uppercase()).unwrap_or_default(),
                notes: rule.notes_of(&ps),
            });
            continue;
        }
        if loads.len() >= MAX_LOADS || !super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment")) {
            continue;
        }
        let tag = super::bimlook::made_tag(e, "tag").unwrap_or_default().to_string();
        let level = super::bspec::made_level(e).unwrap_or_default();
        let rec = record(sp, &tag, &level);
        // Its circuit; else (Q6702) a unit its schedule prints electrical data for is a load
        // whose circuit no document names: it gets its connection all the same.
        let Some((circuit, panel, unit)) =
            circuit_of(e, &cells).or_else(|| rec.filter(|q| rule.electrical_row(&q.properties)).map(|_| Default::default()))
        else {
            continue;
        };
        let Some((lo, hi)) = super::conduitroute::mesh_box(e) else { continue };
        // Site work is fed by its buried runs, never through the building.
        if rec.is_some_and(super::utilityxfmr::is_site) || props::read(&e.common.xdata).get(super::sitework::MARK).is_some() {
            continue;
        }
        let kind = super::bimlook::made_tag(e, "part").and_then(|p| p.split_once(':')).map(|(_, k)| k.replace('_', " ")).unwrap_or_default();
        let words = format!("{kind} {} {tag}", rec.map(|q| q.title.as_str()).unwrap_or_default());
        // Gear's circuit is a feeder (the router's); a connection box is a connection itself.
        if has_any(&kind, &gear_words) {
            continue;
        }
        if has_any(&words, &rule.box_words) {
            boxes += 1;
            continue;
        }
        let off = super::bspec::stacked_by(e);
        let off3 = Vec3::new(off.x, off.y, 0.0);
        let notes = own_notes(&rule, sp, rec, &props::read(&e.common.xdata), &tag, &panel);
        loads.push(Load { handle: e.handle, tag, level, words, circuit, panel, unit, lo: lo - off3, hi: hi - off3, off, notes });
    }
    if loads.is_empty() {
        return json!({"loads": 0, "removed": old.len(), "connection_boxes": boxes});
    }
    // Plan tags of each level (sheet units), for the notes printed at a unit.
    let tags_at: Vec<(&cadaddy_walk3d::tags::ElementTag, Vec2)> =
        sp.tags.iter().take(MAX_ELEMENTS).map(|t| (t, Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf))).collect();
    name_devices(&mut devices, &tags_at, &rule, upf);
    // Where each panel is (its level's plan, carried to another level's by the stacking).
    let moves = super::conduitroute::level_moves(d, sp);
    let move_of = |l: &str| moves.get(&l.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
    let mut panels: Vec<(String, String, Vec2)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if !super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment")) {
            continue;
        }
        let kind = super::bimlook::made_tag(e, "part").and_then(|p| p.split_once(':')).map(|(_, k)| k.replace('_', " ")).unwrap_or_default();
        if !has_any(&kind, &gear_words) {
            continue;
        }
        let Some((lo, hi)) = super::conduitroute::mesh_box(e) else { continue };
        let off = super::bspec::stacked_by(e);
        let tag = super::bimlook::made_tag(e, "tag").unwrap_or_default().trim().to_ascii_uppercase();
        panels.push((tag, super::bspec::made_level(e).unwrap_or_default(), Vec2::new((lo.x + hi.x) / 2.0 - off.x, (lo.y + hi.y) / 2.0 - off.y)));
    }
    let elev = |l: &str| sp.level(l).map_or(0.0, |x| x.elevation_ft);
    let panel_at = |ld: &Load| -> Option<Vec2> {
        let p = ld.panel.trim().to_ascii_uppercase();
        if p.is_empty() {
            return None;
        }
        panels
            .iter()
            .filter(|(t, _, _)| *t == p)
            .min_by(|a, b| (elev(&a.1) - elev(&ld.level)).abs().total_cmp(&(elev(&b.1) - elev(&ld.level)).abs()))
            .map(|(_, l, at)| *at + move_of(l) - move_of(&ld.level))
    };
    // Every equipment box of each level (a built connection stands clear of them).
    let mut housings: Vec<(String, Vec2, Vec2)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if !super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment")) {
            continue;
        }
        if let Some((lo, hi)) = super::conduitroute::mesh_box(e) {
            let off = super::bspec::stacked_by(e);
            housings.push((
                super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase(),
                Vec2::new(lo.x - off.x, lo.y - off.y),
                Vec2::new(hi.x - off.x, hi.y - off.y),
            ));
        }
    }
    let layer = super::wallgen::layer_of(cadaddy_walk3d::Part::Device);
    if d.layer(layer).is_none() {
        d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(30), ..cadaddy_doc::Layer::default() });
    }
    let (reach, at_reach, drawn_reach) = (rule.reach_ft * upf, rule.at_ft * upf, rule.drawn_reach_ft * upf);
    let mut connected = 0usize;
    let mut took: Vec<Value> = Vec::new();
    let mut built: Vec<Value> = Vec::new();
    let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut adopted: Vec<(Handle, &Load)> = Vec::new();
    // The devices of a load's circuit beside its housing that are its connection (its
    // disconnect): the circuit goes on from each to the load's terminal box (Q6748).
    let mut beside: Vec<(Handle, &Load)> = Vec::new();
    // Connections built for loads whose circuit no document names.
    let mut no_circuit = 0usize;
    // Q6763: each unit once (tag, level, housing): the same unit read from two sheets (an
    // electrical detail and the mechanical plan) is one load.
    let mut units: Vec<(String, String, Vec2, Vec2)> = Vec::new();
    let mut same_unit = 0usize;
    let mut same_listed: Vec<Value> = Vec::new();
    // Units whose documents say their disconnect comes with them: their connection only.
    let mut integral: Vec<Value> = Vec::new();
    let mut integral_n = 0usize;
    // Devices that name the unit they serve: its connection.
    let mut named_n = 0usize;
    for ld in &loads {
        let same = |dv: &Device| dv.level.trim().eq_ignore_ascii_case(ld.level.trim());
        let tag_up = ld.tag.trim().to_ascii_uppercase();
        let level_l = ld.level.trim().to_ascii_lowercase();
        if !tag_up.is_empty() {
            if let Some((_, _, a, b)) = units.iter().find(|(t, l, a, b)| *t == tag_up && *l == level_l && ld.box_gap(*a, *b) <= at_reach) {
                same_unit += 1;
                if same_listed.len() < MAX_LISTED {
                    same_listed
                        .push(json!({"equipment": ld.tag, key::LEVEL: ld.level, "handle": ld.handle.hex(), "off_ft": ld.box_gap(*a, *b) / upf}));
                }
                continue;
            }
            units.push((tag_up.clone(), level_l.clone(), ld.lo2(), ld.hi2()));
        }
        // A device of its circuit at it, or within sight and a connection's kind: connected. A
        // load of no known circuit: any device at it, or a connection within sight.
        let have = served_by_hand.contains(&ld.handle)
            || devices
                .iter()
                .filter(|dv| same(dv) && (ld.circuit.is_empty() || dv.circuit == ld.circuit))
                .any(|dv| ld.gap(dv.at) <= at_reach || (ld.gap(dv.at) <= reach && rule.is_connection(&dv.kind)));
        if have {
            connected += 1;
            // Its connection standing apart from its housing: the whip goes on from it.
            let conn = devices
                .iter()
                .filter(|dv| same(dv) && !ld.circuit.is_empty() && dv.circuit == ld.circuit && rule.is_connection(&dv.kind))
                .map(|dv| (dv.handle, ld.gap(dv.at)))
                .filter(|(_, g)| *g > upf / 96.0 && *g <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((h, _)) = conn
                && !served_by_hand.contains(&ld.handle)
            {
                beside.push((h, ld));
            }
            continue;
        }
        // A device within sight that names it as the equipment it serves is its connection (Q6763):
        // one with no circuit of its own takes its circuit.
        let named = devices
            .iter_mut()
            .filter(|dv| !tag_up.is_empty() && same(dv) && dv.serves == tag_up && ld.gap(dv.at) <= reach)
            .min_by(|a, b| ld.gap(a.at).total_cmp(&ld.gap(b.at)));
        if let Some(dv) = named {
            named_n += 1;
            if dv.circuit.is_empty() && !ld.circuit.is_empty() && !dv.placed {
                dv.placed = true;
                dv.circuit = ld.circuit.clone();
                adopted.push((dv.handle, ld));
                if took.len() < MAX_LISTED {
                    took.push(
                        json!({"equipment": ld.tag, key::LEVEL: ld.level, key::CIRCUIT: ld.circuit, "disconnect": dv.handle.hex(), "named": true}),
                    );
                }
            } else {
                connected += 1;
            }
            continue;
        }
        // A connection drawn beside it with no circuit (a disconnect first): its connection.
        let drawn = devices
            .iter_mut()
            .filter(|dv| !dv.placed && same(dv) && dv.circuit.is_empty() && rule.adopts(&dv.kind) && ld.gap(dv.at) <= drawn_reach)
            .min_by(|a, b| (!Rule::is_disconnect(&a.kind)).cmp(&!Rule::is_disconnect(&b.kind)).then(ld.gap(a.at).total_cmp(&ld.gap(b.at))));
        if let Some(dv) = drawn {
            dv.placed = true;
            dv.circuit = ld.circuit.clone();
            adopted.push((dv.handle, ld));
            if took.len() < MAX_LISTED {
                took.push(json!({"equipment": ld.tag, key::LEVEL: ld.level, key::CIRCUIT: ld.circuit, "disconnect": dv.handle.hex()}));
            }
            continue;
        }
        // Else built beside its housing, toward its panel, clear of the other equipment. A unit
        // whose documents say its disconnect comes with it (factory or unit mounted, integral):
        // its connection only, no second disconnect in the field (Q6763).
        let kind = rule.connection_for(&ld.words);
        let says = if kind == "disconnect" {
            let mut notes: Vec<(String, String)> = ld.notes.clone();
            for dv in devices.iter().filter(|dv| same(dv) && !dv.notes.is_empty() && (ld.gap(dv.at) <= at_reach || dv.serves == tag_up)) {
                if notes.len() < MAX_NOTES {
                    notes.push((format!("the {} at it", dv.kind), dv.notes.clone()));
                }
            }
            for (t, at) in tags_at.iter().filter(|(t, _)| t.level.trim().eq_ignore_ascii_case(ld.level.trim())) {
                let names = SERVES_FIELDS.iter().any(|k| t.fields.get(*k).is_some_and(|f| f.value.trim().eq_ignore_ascii_case(&tag_up)));
                if notes.len() >= MAX_NOTES || !(names || ld.gap(*at) <= at_reach) {
                    continue;
                }
                for k in &rule.note_props {
                    if let Some(f) = t.fields.get(k.as_str()).filter(|f| !f.value.trim().is_empty()) {
                        let sheet = t.fields.get("sheet").map(|s| s.value.trim().to_string()).filter(|s| !s.is_empty());
                        let what = match sheet {
                            Some(sh) => format!("the {} by it on {sh} ({k})", t.kind.replace('_', " ")),
                            None => format!("the {} by it ({k})", t.kind.replace('_', " ")),
                        };
                        notes.push((what, f.value.clone()));
                    }
                }
            }
            rule.integral_in(&notes)
        } else {
            None
        };
        let kind = if says.is_some() { "equipment connection" } else { kind };
        let size = rule.size_of(kind);
        let inch = upf / 12.0;
        let (lo, hi) = (ld.lo2(), ld.hi2());
        let c = (lo + hi) * 0.5;
        let gap = rule.gap_in * inch;
        let depth = size[1] * inch;
        let half_w = size[0] * inch / 2.0;
        // Each side: the box's middle, its outward direction.
        let out = gap + depth / 2.0;
        let sides = [
            (Vec2::new(hi.x + out, c.y), Vec2::new(1.0, 0.0)),
            (Vec2::new(lo.x - out, c.y), Vec2::new(-1.0, 0.0)),
            (Vec2::new(c.x, hi.y + out), Vec2::new(0.0, 1.0)),
            (Vec2::new(c.x, lo.y - out), Vec2::new(0.0, -1.0)),
        ];
        let toward = panel_at(ld);
        let mut order: Vec<usize> = (0..sides.len()).collect();
        if let Some(p) = toward {
            order.sort_by(|a, b| {
                let dd = |i: usize| sides.get(i).map_or(f64::INFINITY, |(q, _)| (q.x - p.x).abs() + (q.y - p.y).abs());
                dd(*a).total_cmp(&dd(*b))
            });
        }
        let level_l = ld.level.to_ascii_lowercase();
        let footprint = |at: Vec2, dir: Vec2| {
            let along = Vec2::new(-dir.y, dir.x);
            let a = at - along * half_w - dir * (depth / 2.0);
            let b = at + along * half_w + dir * (depth / 2.0);
            (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)))
        };
        let clear = |at: Vec2, dir: Vec2| {
            let fp = footprint(at, dir);
            !housings.iter().any(|(l, a, b)| *l == level_l && overlap(fp, (*a, *b)) && !overlap((*a, *b), (lo, hi)))
        };
        let Some((at, dir)) = order
            .iter()
            .filter_map(|i| sides.get(*i).copied())
            .find(|(at, dir)| clear(*at, *dir))
            .or_else(|| order.first().and_then(|i| sides.get(*i).copied()))
        else {
            continue;
        };
        // Its middle: the rule's height over the floor; a unit hung high, at the unit's middle.
        let floor = elev(&ld.level) * upf;
        let bottom_ft = (ld.lo.z - floor) / upf;
        let mid = if bottom_ft >= rule.high_bottom_ft { (ld.lo.z + ld.hi.z) / 2.0 } else { floor + rule.mount_in * inch };
        let (z0, z1) = (mid - size[2] * inch / 2.0, mid + size[2] * inch / 2.0);
        let along = Vec2::new(-dir.y, dir.x);
        let mut m = super::wallgen::empty_mesh();
        let world = at + ld.off;
        super::wallgen::add_box(&mut m, world - along * half_w, world + along * half_w, depth, z0, z1);
        if m.faces.is_empty() {
            continue;
        }
        let why = if let Some(cite) = says.as_deref() {
            format!(
                "{} brings its own disconnect ({cite}): its {kind} beside its housing, no field disconnect added (on or within the unit, NEC 440.14){}",
                ld.tag,
                if ld.circuit.is_empty() { "; no document names its circuit".to_string() } else { format!(", circuit {}", ld.circuit) }
            )
        } else if ld.circuit.is_empty() {
            format!(
                "{}'s schedule gives its electrical data and no device stands at it: its {kind} beside its housing; no document names its circuit",
                ld.tag
            )
        } else {
            format!(
                "{} carries circuit {} and no device of that circuit stands at it: its {kind} beside its housing{}",
                ld.tag,
                ld.circuit,
                if toward.is_some() { format!(", on the side toward panel {}", ld.panel) } else { String::new() }
            )
        };
        let basis = super::provenance::rule(RULE).basis_for(&why);
        let mut xdata = super::wallgen::tag(cadaddy_walk3d::Part::Device, &ld.level, Handle(0));
        xdata.push(RawTag { code: 1000, value: format!("{}:{}", super::elemprops::ELEMENT_TAG, "device") });
        xdata.extend(super::provenance::tags(Made::Inferred, &basis));
        if ld.off.len() > 1e-9 {
            xdata = super::bspec::with_stacked(&xdata, ld.off);
        }
        let src = Source::from_doc(SourceKind::Rule, RULE);
        let mut store = Props::default();
        store.set(key::KIND, Prop::new(kind.replace(' ', "_"), src.clone()).with_note(&basis));
        if !ld.circuit.is_empty() {
            store.set(key::CIRCUIT, Prop::new(ld.circuit.clone(), Source::computed()).with_note(&format!("the circuit {} carries", ld.tag)));
        } else {
            no_circuit += 1;
        }
        if !ld.panel.is_empty() {
            store.set(key::PANEL, Prop::new(ld.panel.clone(), Source::computed()));
            store.set(key::FED_FROM, Prop::new(format!("panel {}, circuit {}", ld.panel, ld.circuit), Source::computed()));
        }
        if !ld.unit.is_empty() {
            store.set(
                super::propfill::UNIT_PANEL,
                Prop::new(ld.unit.clone(), Source::computed()).with_note(&format!("the unit panel {} is fed from", ld.tag)),
            );
        }
        store.set(key::SERVES, Prop::new(ld.tag.clone(), src.clone()));
        store.set(SERVES_HANDLE, Prop::new(ld.handle.hex(), src.clone()));
        if let Some(cite) = says.as_deref() {
            store.set(DISCONNECT, Prop::new(INTEGRAL, Source::from_doc(SourceKind::Note, cite)).with_note(&basis));
        }
        store.set(key::MOUNT_HEIGHT, Prop::new(((mid - floor) / inch * 100.0).round() / 100.0, src.clone()).with_unit("in"));
        store.set(key::MOUNTING, Prop::new("beside its equipment", src.clone()));
        store.set(PLACED_BY, Prop::new(RULE, src.clone()));
        let xdata = props::write(&xdata, &store);
        let common = Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() };
        let Ok(h) = d.add(&Space::Model, common, EntityKind::Mesh(m)) else { continue };
        *by_kind.entry(kind).or_default() += 1;
        if let Some(cite) = says.as_deref() {
            integral_n += 1;
            if integral.len() < MAX_LISTED {
                integral.push(json!({"equipment": ld.tag, key::LEVEL: ld.level, "handle": h.hex(), "said_by": cite}));
            }
        }
        if built.len() < MAX_LISTED {
            built.push(json!({"equipment": ld.tag, key::LEVEL: ld.level, key::CIRCUIT: ld.circuit, key::KIND: kind, "handle": h.hex(), "made": "inferred", "basis": basis}));
        }
    }
    // The drawn disconnects that took their equipment's circuit.
    for (h, ld) in &adopted {
        let why = format!("the disconnect drawn beside {} is its disconnect: the circuit {} it carries", ld.tag, ld.circuit);
        let src = Source::from_doc(SourceKind::Rule, RULE);
        let _ = d.modify_entity(*h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set(key::CIRCUIT, Prop::new(ld.circuit.clone(), src.clone()).with_note(&why));
            if !ld.panel.is_empty() {
                ps.set(key::PANEL, Prop::new(ld.panel.clone(), src.clone()).with_note(&why));
                ps.set(key::FED_FROM, Prop::new(format!("panel {}, circuit {}", ld.panel, ld.circuit), src.clone()));
            }
            if !ld.unit.is_empty() {
                ps.set(super::propfill::UNIT_PANEL, Prop::new(ld.unit.clone(), src.clone()).with_note(&why));
            }
            ps.set(key::SERVES, Prop::new(ld.tag.clone(), src.clone()).with_note(&why));
            ps.set(SERVES_HANDLE, Prop::new(ld.handle.hex(), src.clone()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    // Each connection found beside its load: the equipment it serves, for the whip on to it.
    let mut whips_from = 0usize;
    for (h, ld) in &beside {
        let why = format!("the connection of {} beside its housing: the circuit {} goes on from it to its terminal box", ld.tag, ld.circuit);
        let _ = d.modify_entity(*h, |e| {
            let mut ps = props::read(&e.common.xdata);
            if ps.get(SERVES_HANDLE).is_some() {
                return;
            }
            ps.set(SERVES_HANDLE, Prop::new(ld.handle.hex(), Source::computed()).with_note(&why));
            if ps.get(key::SERVES).is_none_or(|p| p.text().trim().is_empty()) {
                ps.set(key::SERVES, Prop::new(ld.tag.clone(), Source::computed()).with_note(&why));
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
            whips_from += 1;
        });
    }
    json!({
        "loads": loads.len(),
        "connected": connected,
        "connections_beside": whips_from,
        "drawn_disconnects": adopted.len(),
        "built": by_kind.values().sum::<usize>(),
        "built_by_kind": by_kind,
        "built_no_circuit": no_circuit,
        "removed": old.len(),
        "connection_boxes": boxes,
        "integral_disconnect": integral_n,
        "integral_list": integral,
        "named_connections": named_n,
        "same_unit_twice": same_unit,
        "same_unit_list": same_listed,
        "took_circuit": took,
        "built_list": built,
        "rule": rule.basis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_mepfix::sheet_facts::TextItem;

    /// Q6763: the words that say a unit brings its own disconnect, from the rule's data, in the
    /// ways notes put them; the words that say it does not.
    #[test]
    fn notes_that_say_the_disconnect_comes_with_the_unit() {
        let rule = Rule::read();
        for yes in [
            "PROVIDE POWER TO FACTORY MOUNTED DISCONNECT SWITCH",
            "Connect to factory-mounted disconnect.",
            "UNIT-MOUNTED DISCONNECT, SEE SPEC",
            "DISCONNECT IS INTEGRAL TO THE UNIT",
            "X-301 keynote 2: FURNISH CONDUIT ONLY | X-301 keynote 4: PROVIDE POWER TO UNIT; DISCONNECT FACTORY INSTALLED",
            "W/ BUILT-IN DISCONNECT",
        ] {
            assert!(rule.says_integral(yes), "{yes}");
        }
        for no in [
            "PROVIDE FUSED DISCONNECT SWITCH",
            "DISCONNECT FIELD INSTALLED, NOT FACTORY MOUNTED",
            "FACTORY MOUNTED CONTROLS",
            "PROVIDE NEMA 3R DISCONNECT IN LIEU OF FACTORY DISCONNECT",
            "DISCONNECT FURNISHED WITH UNIT, SHIPPED LOOSE",
            "",
        ] {
            assert!(!rule.says_integral(no), "{no}");
        }
    }

    /// A plan keynote's marker gives its note to the unit whose printed tag is nearest within
    /// its reach; a marker with no tag in reach gives none.
    #[test]
    fn a_keynote_marker_names_the_unit_whose_tag_stands_by_it() {
        let t = |v: &str, x: f64, y: f64| TextItem { value: v.into(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 };
        let texts = vec![t("EF-3", 10.0, 10.0), t("EF-4", 30.0, 10.0), t("NOTE", 11.0, 10.0), t("ef-5", 60.0, 10.0)];
        let tags: Vec<String> = ["EF-3", "EF-4", "EF-5"].iter().map(|s| s.to_string()).collect();
        let markers = vec![
            ("X-1 keynote 2: CONNECT TO FACTORY MOUNTED DISCONNECT".to_string(), [11.5, 10.5], 1.6),
            ("X-1 keynote 2: CONNECT TO FACTORY MOUNTED DISCONNECT".to_string(), [59.0, 10.0], 1.6),
            ("X-1 keynote 2: CONNECT TO FACTORY MOUNTED DISCONNECT".to_string(), [45.0, 10.0], 1.6),
        ];
        let got = keyed_units(&texts, &markers, &tags);
        let names: Vec<&str> = got.iter().map(|(g, _)| g.as_str()).collect();
        assert_eq!(names, ["EF-3", "EF-5"], "{got:?}");
    }
}
