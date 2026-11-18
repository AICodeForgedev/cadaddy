//! Floor/ceiling and roof/ceiling assembly layers (Q6779): every layer the type legend lists
//! under an assembly's deck is laid over the ceilings it is for. A made-up two-storey building:
//! a suite floor assembly (3 1/2" batt in the joist space, 1/2" resilient channel, two layers of
//! 5/8" Type X) over the guest rooms, a corridor floor assembly (two layers of 5/8" Type X under
//! the joists) over a corridor with a lay-in ceiling, and a roof assembly with a loose fill to
//! the depth of its framing over the top storey. Before: only the rooms' own ceiling board was
//! laid (one layer of the default board), no channel, batt, fill or corridor membrane.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], value: &str) {
    s.execute("text", &json!({"at": at, "text": value, "height": 6.0})).unwrap();
}

const T: f64 = 7.25;
const HALF: f64 = 4.875 / 2.0;

/// A 40' x 24' storey at `ox`: exterior walls, a partition at 26', a guest room and a corridor.
fn storey(s: &mut Session, ox: f64, n: u32) {
    layer(s, "A-WALL");
    rect(s, [ox, 0.0], [ox + 480.0, 288.0]);
    rect(s, [ox + T, T], [ox + 480.0 - T, 288.0 - T]);
    for dx in [-HALF, HALF] {
        line(s, [ox + 312.0 + dx, T], [ox + 312.0 + dx, 288.0 - T]);
    }
    layer(s, "A-ROOM-NAME");
    text(s, [ox + 150.0, 144.0], &format!("{n}01"));
    text(s, [ox + 400.0, 144.0], &format!("{n}02"));
}

fn l(material: &str, thickness_in: f64, category: &str) -> Value {
    json!({"material": material, "thickness_in": thickness_in, "category": category})
}

/// The legend's assemblies, top to bottom, as the type legend reader gives them.
fn floor_types() -> Value {
    let board = || l("5/8\" Type X gypsum board", 0.625, "board");
    let mut batt = l("3 1/2\" sound batt", 3.5, "insulation");
    batt["in_cavity"] = json!(true);
    let mut fill = l("blown loose fill, full depth of framing", 0.0, "fill");
    fill["in_cavity"] = json!(true);
    json!([
        {"name": "FC-2", "description": "TYPICAL SUITE FLOOR ASSEMBLY", "kind": "floor", "fire_rating": "1 HR", "uses": ["SUITE"], "source": "X-1",
         "layers": [l("carpet and pad", 0.0, "finish"), l("1\" gypsum concrete", 1.0, "topping"), l("plywood deck", 0.0, "sheathing"),
                    l("wood floor joists", 0.0, "framing"), batt, l("1/2\" resilient channel", 0.5, "furring"), board(), board()]},
        {"name": "FC-3", "description": "TYPICAL CORRIDOR FLOOR ASSEMBLY", "kind": "floor", "fire_rating": "1 HR", "uses": ["CORRIDOR"], "source": "X-1",
         "layers": [l("carpet", 0.0, "finish"), l("2x8 wood joists", 7.25, "framing"), board(), board()]},
        {"name": "RC-4", "description": "ROOF ASSEMBLY", "kind": "roof", "fire_rating": "1 HR", "source": "X-1",
         "layers": [l("single-ply roof membrane", 0.0, "roofing"), l("5/8\" plywood deck", 0.625, "sheathing"), l("2x10 rafters", 0.0, "framing"), fill,
                    l("1/2\" resilient channel", 0.5, "furring"), board(), board()]}
    ])
}

fn building(with_types: bool) -> (Session, Value) {
    let mut s = Session::new();
    storey(&mut s, 0.0, 1);
    storey(&mut s, 2000.0, 2);
    let mut spec = json!({
        "version": 1,
        "units_per_foot": 12,
        "levels": [
            {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]},
            {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [1900, -100, 3000, 1000]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall"}],
        "ceiling_types": [{"name": "ACT-1", "description": "2X2 LAY-IN ACOUSTICAL TILE", "kind": "grid", "grid_in": [24, 24]}],
        "rooms": [
            {"name": "GUEST ROOM", "number": "101", "level": "1"},
            {"name": "CORRIDOR", "number": "102", "level": "1", "ceiling_type": "ACT-1"},
            {"name": "GUEST ROOM", "number": "201", "level": "2"},
            {"name": "CORRIDOR", "number": "202", "level": "2"}
        ],
        "unit_instances": [
            {"number": "101", "level": "1", "type": "UNIT-A"},
            {"number": "201", "level": "2", "type": "UNIT-A"}
        ]
    });
    if with_types {
        spec["floor_types"] = floor_types();
    }
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    (s, r)
}

/// A trade piece as the model holds it: its kind and properties.
#[derive(Debug, Clone)]
struct Piece {
    kind: String,
    props: std::collections::BTreeMap<String, String>,
    z: (f64, f64),
}

impl Piece {
    fn get(&self, k: &str) -> &str {
        self.props.get(k).map_or("", String::as_str)
    }
    fn num(&self, k: &str) -> f64 {
        self.get(k).parse().unwrap_or(0.0)
    }
}

fn pieces(s: &Session) -> Vec<Piece> {
    let d = s.doc().unwrap();
    let mut out = Vec::new();
    for e in d.model.iter() {
        if cadaddy_engine::cmd::wallgen::made_as(e).as_deref() != Some("atom") {
            continue;
        }
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let Some(kind) = e.common.xdata.iter().find_map(|t| t.value.strip_prefix("part:atom:").map(str::to_string)) else { continue };
        let props = ["face", "room", "layer", "area_sf", "length_ft", "volume_cf", "item", "type", "assembly", "depth_in", "spacing_in", "trade"]
            .iter()
            .filter_map(|k| Some((k.to_string(), ps.get(k)?.text())))
            .collect();
        let z = match &e.kind {
            cadaddy_doc::EntityKind::Mesh(m) => m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z))),
            _ => (0.0, 0.0),
        };
        out.push(Piece { kind, props, z });
    }
    out
}

fn of<'a>(ps: &'a [Piece], kind: &str, room: &str) -> Vec<&'a Piece> {
    ps.iter().filter(|p| p.kind == kind && p.get("room").contains(room)).collect()
}

fn sum(ps: &[&Piece], k: &str) -> f64 {
    ps.iter().map(|p| p.num(k)).sum()
}

/// A room's ceiling area: its first board layer's, else its tiles'.
fn ceiling_sf(ps: &[Piece], room: &str) -> f64 {
    let tiles = of(ps, "tile", room);
    if !tiles.is_empty() {
        return sum(&tiles, "area_sf");
    }
    let sheets: Vec<&Piece> = of(ps, "sheet", room).into_iter().filter(|p| p.get("face") == "ceiling" && p.get("layer") == "1").collect();
    sum(&sheets, "area_sf")
}

fn near(a: f64, b: f64, pct: f64) -> bool {
    b > 0.0 && ((a - b) / b).abs() <= pct / 100.0
}

#[test]
fn every_layer_of_the_assembly_over_a_ceiling_is_laid_over_it() {
    let (s, r) = building(true);
    let ps = pieces(&s);
    // The guest room under the unit floor: both Type X layers, the channel, the batts.
    let area = ceiling_sf(&ps, "101");
    assert!(area > 200.0, "the guest room's ceiling: {area} sf");
    let sheets: Vec<&Piece> = of(&ps, "sheet", "101").into_iter().filter(|p| p.get("face") == "ceiling").collect();
    for layer in ["1", "2"] {
        let sf = sum(&sheets.iter().copied().filter(|p| p.get("layer") == layer).collect::<Vec<_>>(), "area_sf");
        assert!(near(sf, area, 3.0), "board layer {layer}: {sf} sf of {area}");
    }
    assert!(sheets.iter().all(|p| p.get("item").contains("Type X")), "{:?}", sheets.first());
    let channel: Vec<&Piece> = of(&ps, "furring", "101").into_iter().filter(|p| p.get("face") == "ceiling").collect();
    let ch_ft = sum(&channel, "length_ft");
    assert!(near(ch_ft * 16.0 / 12.0, area, 10.0), "channel rows 16\" apart cover the ceiling: {ch_ft} ft over {area} sf");
    assert!(channel.iter().all(|p| p.get("assembly") == "FC-2" && p.get("item").contains("resilient channel")), "{:?}", channel.first());
    let batts: Vec<&Piece> = of(&ps, "batt", "101").into_iter().filter(|p| p.get("face") == "ceiling cavity").collect();
    assert!(batts.len() > 5, "a batt per joist bay: {}", batts.len());
    assert!(near(sum(&batts, "area_sf"), area, 3.0), "batts {} sf over {area} sf", sum(&batts, "area_sf"));
    assert!(batts.iter().all(|p| p.get("type") == "R-13"), "{:?}", batts.first());
    // The batts in the joist space over the channel, the channel over the boards.
    let top_board = sheets.iter().map(|p| p.z.1).fold(f64::NEG_INFINITY, f64::max);
    let ch_top = channel.iter().map(|p| p.z.1).fold(f64::NEG_INFINITY, f64::max);
    let batt_bottom = batts.iter().map(|p| p.z.0).fold(f64::INFINITY, f64::min);
    assert!(ch_top >= top_board - 1e-6 && batt_bottom >= ch_top - 1e-6, "board {top_board}, channel {ch_top}, batts {batt_bottom}");

    // The corridor's lay-in ceiling: the corridor floor's membrane is laid over it, both layers.
    let area = ceiling_sf(&ps, "102");
    assert!(area > 100.0, "the corridor's tiles: {area} sf");
    let membrane: Vec<&Piece> = of(&ps, "sheet", "102").into_iter().filter(|p| p.get("face") == "ceiling membrane").collect();
    for layer in ["1", "2"] {
        let sf = sum(&membrane.iter().copied().filter(|p| p.get("layer") == layer).collect::<Vec<_>>(), "area_sf");
        assert!(near(sf, area, 3.0), "corridor membrane layer {layer}: {sf} sf of {area}");
    }
    assert!(membrane.iter().all(|p| p.get("assembly") == "FC-3" && p.get("item").contains("Type X")), "{:?}", membrane.first());
    let tile_top = of(&ps, "tile", "102").iter().map(|p| p.z.1).fold(f64::NEG_INFINITY, f64::max);
    let membrane_bottom = membrane.iter().map(|p| p.z.0).fold(f64::INFINITY, f64::min);
    assert!(membrane_bottom > tile_top, "the membrane is over the lay-in ceiling: {membrane_bottom} vs {tile_top}");
    assert!(of(&ps, "batt", "102").iter().all(|p| p.get("face") != "ceiling cavity"), "the corridor assembly has no batt");

    // The top storey: the roof assembly's loose fill, as deep as the framing, over each ceiling.
    // The two rooms' ceilings are one plane with one sheet layout (a sheet across the line between
    // them is booked to one room), so the fill is checked against their boards together.
    let (mut boards_sf, mut fill_sf) = (0.0, 0.0);
    for room in ["201", "202"] {
        boards_sf += ceiling_sf(&ps, room);
        let fill = of(&ps, "fill", room);
        assert!(!fill.is_empty() && fill.iter().all(|p| p.get("assembly") == "RC-4"), "{room}: {fill:?}");
        let area = sum(&fill, "area_sf");
        fill_sf += area;
        let depth = fill.first().map_or(0.0, |p| p.num("depth_in"));
        assert!(depth >= 3.0, "{room}: the fill is as deep as the framing: {depth}");
        assert!(near(sum(&fill, "volume_cf"), area * depth / 12.0, 1.0), "{room}: {} cf", sum(&fill, "volume_cf"));
        assert!(of(&ps, "sheet", room).iter().filter(|p| p.get("face") == "ceiling").all(|p| p.get("item").contains("Type X")));
    }
    assert!(near(fill_sf, boards_sf, 3.0), "fill {fill_sf} sf over {boards_sf} sf of ceiling boards");
    // The report: each assembly's extent and what was laid over it.
    let check = &r["tradeChecks"]["floorTypes"]["byType"];
    for name in ["FC-2", "FC-3", "RC-4"] {
        assert!(check[name]["extentSf"].as_f64().unwrap_or(0.0) > 100.0, "{name}: {check}");
    }
}

#[test]
fn with_no_assemblies_in_the_legend_nothing_more_is_laid() {
    let (s, _) = building(false);
    let ps = pieces(&s);
    assert!(ps.iter().all(|p| p.get("assembly").is_empty()), "no assembly pieces");
    assert!(ps.iter().all(|p| p.get("face") != "ceiling cavity" && p.get("face") != "ceiling membrane"));
    // The guest room keeps the rules' one layer of ceiling board.
    let sheets: Vec<&Piece> = of(&ps, "sheet", "101").into_iter().filter(|p| p.get("face") == "ceiling").collect();
    assert!(!sheets.is_empty() && sheets.iter().all(|p| p.get("layer") == "1"), "{:?}", sheets.first());
}
