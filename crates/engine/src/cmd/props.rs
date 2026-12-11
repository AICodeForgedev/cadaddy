//! Properties: per-object property edits, current properties, MATCHPROP, linetypes, units, RENAME.

mod chprop;
mod dash_units;
mod matchprop;
mod rename;

pub use matchprop::MatchProps;

use cadaddy_color::Color;
use cadaddy_doc::{EntityKind, Lineweight, Transparency};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("properties", "Properties", run_get).menu(&["Modify", "Properties"]).alias(&["pr", "props", "ch"]).params("{handles?} → properties of the selection").noundo(),
        CommandSpec::new("properties.set", "Set Properties", run_set).params("{handles?, type?: object type (only the selected objects of that type change: line, circle, text…), layer?, color?, linetype?, lineweight?, ltscale?, thickness?, transparency?: \"ByLayer\" | \"ByBlock\" | 0..90, visible?, background?: true | false | {color?, scale?} (MTEXT mask), geometry?: {fields of the object's geometry as properties.get shows it} (its type stays; e.g. a mesh's vertices and faces), <geometry fields: radius, center, centerX, centerY, start, end, startX, startY, endX, endY, text, height, rotation, or any field of its geometry such as a mesh's vertices, faces…>; dimensions: textOverride, dimStyle, textHeight, arrowSize, dimScale, precision (per-dimension overrides)} → {changed: the objects that take a property} (a property none of the objects takes is refused by name and nothing changes)"),
        CommandSpec::new("chprop", "Change Properties", run_set)
            .params("{handles?, layer?, color?, linetype?, lineweight?, ltscale?, transparency?, ...properties.set fields} (typed: AutoCAD's property prompts)")
            .interactive(|_| Ok(Box::new(chprop::ChpropM::new(false)))),
        CommandSpec::new("change", "Change", run_set)
            .alias(&["-ch"])
            .params("{handles?, ...properties.set fields} (typed: a change point, or Properties as CHPROP)")
            .interactive(|_| Ok(Box::new(chprop::ChpropM::new(true)))),
        CommandSpec::new("matchprop", "Match Properties", matchprop::run_matchprop)
            .menu(&["Modify", "Match Properties"])
            .alias(&["ma", "painter"])
            .params("{source, targets?: [hex] (default: selection), properties?: [name] | {name: bool} (default: all; names: color, layer, linetype, ltscale, lineweight, transparency, thickness, plotStyle, dimension, text, hatch, polyline, viewport, table, multileader)} → {changed}")
            .interactive(|_| Ok(Box::new(matchprop::MatchPropM::new()))),
        CommandSpec::new("color", "Color...", run_color).menu(&["Format", "Color..."]).alias(&["col", "colour"]).params("{color: \"ByLayer\" | \"red\" | 1..255 | \"r,g,b\"}").interactive(|_| {
            Ok(super::ask::machine("color", "COLOR", [super::ask::ask_or("color", "Enter default object color", super::ask::Kind::Text, |s| {
                // AutoCAD's spelling: BYLAYER, BYBLOCK, or the colour.
                Some(match var(s, "CECOLOR")?.trim_matches('"') {
                    "256" => "BYLAYER".to_string(),
                    "0" => "BYBLOCK".to_string(),
                    other => other.to_string(),
                })
            })]))
        }),
        CommandSpec::new("linetype", "Linetype...", run_linetype).menu(&["Format", "Linetype..."]).alias(&["lt", "ltype"]).params("{current?: name, load?: name | \"*\" (with a file: comma-separated names, wildcards), file?: path to a .lin file | text?: its contents, reload?: bool}"),
        CommandSpec::new("linetype.define", "Define Linetype", linfile::run_define)
            .params("{name, description?, elements: [{dash: len} | {gap: len} | {dot: true} | {text, style?, scale?, rotation?°, absolute?, x?, y?} | {shape: name, file? (cadaddy.shx), scale?, rotation?°, absolute?, x?, y?}] (a text or shape sits where the element before it ends), save?: .lin path, current?: bool} → {name, added, elements, patternLength, warnings}"),
        CommandSpec::new("hatch.pattern.define", "Define Hatch Pattern", super::hatch::run_define_pattern)
            .params("{name, description?, lines: [{angle°, x, y, dx, dy, dashes?: [len…]}], save?: .pat path} → {name, families}")
            .enabled(always)
            .noundo(),
        CommandSpec::new("hatch.patterns", "Hatch Patterns", super::hatch::run_patterns)
            .params("{file?: path to a .pat file | text?: its contents, clear?: bool} → {standard, user, added, warnings} (HATCH also takes patternFile | patternText)")
            .enabled(always)
            .noundo(),
        CommandSpec::new("-linetype", "Linetype", run_linetype).params("{current?, load?, file? | text?, reload?} (as LINETYPE)").interactive(|_| Ok(Box::new(linfile::DashLinetype::new()))),
        CommandSpec::new("lweight", "Lineweight...", run_lweight).menu(&["Format", "Lineweight..."]).alias(&["lw", "lineweight"]).params("{lineweight: mm | ByLayer}").interactive(|_| {
            Ok(super::ask::machine("lweight", "LWEIGHT", [super::ask::ask_or("lineweight", "Enter default lineweight for new objects", super::ask::Kind::Text, |s| {
                Some(match s.doc().ok()?.header.i64("CELWEIGHT", -1) {
                    -1 => "ByLayer".into(),
                    -2 => "ByBlock".into(),
                    -3 => "Default".into(),
                    n => format!("{:.2}", n as f64 / 100.0),
                })
            })]))
        }),
        CommandSpec::new("ltscale", "Linetype Scale", run_ltscale).alias(&["lts"]).params("{scale}").interactive(|_| {
            Ok(super::ask::machine("ltscale", "LTSCALE", [super::ask::ask_or("scale", "Enter new linetype scale factor", super::ask::Kind::Number, |s| var(s, "LTSCALE"))]))
        }),
        CommandSpec::new("units", "Units...", run_units).menu(&["Format", "Units..."]).alias(&["un"]).params("{lunits?: 1..5, luprec?: 0..8, aunits?: 0..4, auprec?: 0..8, insunits?}"),
        CommandSpec::new("-units", "Units", run_units).alias(&["-un"]).params("(as UNITS)").interactive(|_| Ok(Box::new(dash_units::DashUnits::default()))),
        CommandSpec::new("thickness", "Thickness", run_thickness)
            .menu(&["Format", "Thickness"])
            .params("{thickness} (THICKNESS: the 3D thickness given to new lines, arcs, circles, points and polylines; may be negative) → {thickness}")
            .transparent()
            .interactive(|_| {
                Ok(super::ask::machine(
                    "thickness",
                    "THICKNESS",
                    [super::ask::ask_or("thickness", "Enter new value for THICKNESS", super::ask::Kind::Bounded(MAX_THICKNESS), |s| {
                        Some(format!("{:.4}", s.doc().ok()?.header.f64("THICKNESS", 0.0)))
                    })],
                ))
            }),
        CommandSpec::new("limits", "Drawing Limits", run_limits).menu(&["Format", "Drawing Limits"]).params("{min: [x,y], max: [x,y]}").interactive(|_| {
            Ok(super::ask::machine(
                "limits",
                "LIMITS",
                [
                    super::ask::ask_or("min", "Specify lower left corner", super::ask::Kind::Point, |s| var(s, "LIMMIN")),
                    super::ask::ask_or("max", "Specify upper right corner", super::ask::Kind::Point, |s| var(s, "LIMMAX")),
                ],
            ))
        }),
        CommandSpec::new("style", "Text Style...", run_style)
            .menu(&["Format", "Text Style..."])
            .alias(&["st"])
            .params("{name, font?, bigFont?, height?, widthFactor?, oblique? (degrees), backwards?, upsideDown?, vertical?, annotative?, current?} → styles"),
        CommandSpec::new("style.list", "List Text Styles", run_style_list).params("{} → text styles").noundo(),
        CommandSpec::new("style.rename", "Rename Text Style", run_style_rename).params("{from, to}"),
        CommandSpec::new("style.delete", "Delete Text Style", run_style_delete).params("{name} (not Standard, the current style or one in use)"),
        CommandSpec::new("style.current", "Set Current Text Style", run_style_current).params("{name}"),
        CommandSpec::new("dimstyle", "Dimension Style...", run_dimstyle)
            .menu(&["Format", "Dimension Style..."])
            .alias(&["d", "dst", "ddim"])
            .params("{name, current?, <style fields or DIM* variables, e.g. arrowSize / DIMASZ, DIMTSZ, DIMBLK, DIMTAD, DIMLUNIT…>} → styles"),
        CommandSpec::new("dimstyle.dimension", "Dimension Style...", run_dimstyle).menu(&["Dimension", "Dimension Style..."]).params("same as `dimstyle`"),
        CommandSpec::new("dimstyle.list", "List Dimension Styles", run_dimstyle_list).params("{name?} → styles (with all variables for `name`)").noundo(),
        CommandSpec::new("dimstyle.rename", "Rename Dimension Style", run_dimstyle_rename).params("{from, to}"),
        CommandSpec::new("dimstyle.delete", "Delete Dimension Style", run_dimstyle_delete).params("{name} (not Standard, the current style or one in use)"),
        CommandSpec::new("dimstyle.current", "Set Current Dimension Style", run_dimstyle_current).params("{name}"),
        CommandSpec::new("dimstyle.override", "Dimension Style Override", dim_override)
            .params("{handles?, <style fields or DIM* variables: values>, clear?: bool} (per-dimension overrides)"),
        CommandSpec::new("tablestyle", "Table Style...", run_tablestyle)
            .menu(&["Format", "Table Style..."])
            .alias(&["ts"])
            .params("{name, textHeight?, margin?, title?, header?, current?, cellStyle?: {name, …} (see tablestyle.cellstyle)} → styles"),
        CommandSpec::new("mleaderstyle", "Multileader Style...", run_mleaderstyle)
            .menu(&["Format", "Multileader Style..."])
            .alias(&["mls"])
            .params("{name: string, arrowSize?: number, textHeight?: number, landingGap?: number, dogleg?: number, textStyle?: string, annotative?: bool, leaderType?: straight|spline|none, block?: block name (\"\" for text content), blockAttach?: center|insertion, current?} → styles"),
        CommandSpec::new("ddptype", "Point Style...", run_ptype)
            .menu(&["Format", "Point Style..."])
            .alias(&["ptype"])
            .params("{pdmode, pdsize}"),
        CommandSpec::new("rename", "Rename...", run_rename)
            .menu(&["Format", "Rename..."])
            .alias(&["ren", "-rename"])
            .params("{table: layer|linetype|style|dimstyle|block|mleaderstyle|tablestyle|view|ucs|plotstyle|vport, from, to} (materials: refused, the drawing keeps none)")
            .interactive(|_| Ok(Box::new(rename::RenameM::default()))),
    ]
}

pub(super) fn entity_props(d: &cadaddy_doc::Drawing, e: &cadaddy_doc::Entity) -> Value {
    entity_props_with(d, e, true)
}

/// [`entity_props`], with the object's `bounds` only when asked: measuring a block reference
/// measures its block, and Quick Select, which never shows bounds, measured every object of the
/// drawing (Q6574).
pub(super) fn entity_props_with(d: &cadaddy_doc::Drawing, e: &cadaddy_doc::Entity, bounds: bool) -> Value {
    let mut v = json!({
        "handle": e.handle.hex(),
        "type": e.kind.type_name(),
        "layer": e.common.layer,
        "color": e.common.color.name(),
        "linetype": e.common.linetype,
        "lineweight": e.common.lineweight.name(),
        "ltscale": e.common.ltscale,
        "transparency": transparency_value(e.common.transparency),
        "thickness": e.common.thickness,
        "visible": e.common.visible,
    });
    if cadaddy_doc::can_be_annotative(&e.kind)
        && let Some(o) = v.as_object_mut()
    {
        o.insert("annotative".into(), json!(cadaddy_doc::is_annotative(e)));
        o.insert("annotativeScales".into(), json!(e.common.anno_scales.iter().map(|s| s.name.clone()).collect::<Vec<_>>()));
    }
    let geo = serde_json::to_value(&e.kind).unwrap_or(Value::Null);
    if let (Some(o), Some(g)) = (v.as_object_mut(), geo.as_object()) {
        o.insert("geometry".into(), Value::Object(g.clone()));
        let b = if bounds { cadaddy_doc::entity_bounds(d, e, 0) } else { cadaddy_geom::Bounds2::EMPTY };
        if !b.is_empty() {
            o.insert("bounds".into(), json!([[b.min.x, b.min.y], [b.max.x, b.max.y]]));
        }
        match &e.kind {
            EntityKind::Line(l) => {
                o.insert("length".into(), json!(l.a.xy().dist(l.b.xy())));
                o.insert("angle".into(), json!(l.a.xy().angle_to(l.b.xy()).to_degrees()));
            }
            EntityKind::Circle(c) => {
                o.insert("diameter".into(), json!(c.radius * 2.0));
                o.insert("circumference".into(), json!(c.radius * cadaddy_geom::TAU));
                o.insert("area".into(), json!(c.radius * c.radius * cadaddy_geom::PI));
            }
            EntityKind::Arc(a) => {
                o.insert("arcLength".into(), json!(a.radius * cadaddy_geom::ccw_sweep(a.start, a.end)));
                o.insert("totalAngle".into(), json!(cadaddy_geom::ccw_sweep(a.start, a.end).to_degrees()));
            }
            EntityKind::Solid3d(so) => {
                if let Some(x) = super::solids::solid_props_json(so).as_object() {
                    o.extend(x.clone());
                }
            }
            EntityKind::LwPolyline(p) => {
                let pl = cadaddy_geom::Polyline { vertices: p.vertices.clone(), closed: p.closed };
                o.insert("length".into(), json!(pl.len()));
                if p.closed {
                    o.insert("area".into(), json!(pl.area().abs()));
                }
            }
            _ => {}
        }
    }
    v
}

fn run_get(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    let d = s.doc()?;
    if hs.is_empty() {
        let h = &d.header;
        return Ok(json!({
            "selection": "No selection",
            "color": Color::from_aci(h.i64("CECOLOR", 256) as i16).name(),
            "layer": h.str("CLAYER", "0"),
            "linetype": h.str("CELTYPE", "ByLayer"),
            "linetypeScale": h.f64("CELTSCALE", 1.0),
            "lineweight": Lineweight::from_dxf(h.i64("CELWEIGHT", -1) as i16).name(),
            "textStyle": h.str("TEXTSTYLE", "Standard"),
            "dimStyle": h.str("DIMSTYLE", "Standard"),
            "textHeight": h.f64("TEXTSIZE", 0.2),
        }));
    }
    let ents: Vec<Value> = hs.iter().filter_map(|h| d.entity(*h).map(|e| entity_props(d, e))).collect();
    Ok(json!({ "count": ents.len(), "objects": ents }))
}

pub(crate) fn parse_color(v: &Value) -> Option<Color> {
    v.as_str()
        .and_then(Color::parse)
        .or_else(|| v.as_i64().filter(|i| (0..=256).contains(i)).and_then(|i| i16::try_from(i).ok()).map(Color::from_aci))
}

/// A transparency as JSON, in the form `properties.set` takes: "ByLayer", "ByBlock" or a percentage.
pub(super) fn transparency_value(t: Transparency) -> Value {
    match t {
        Transparency::Percent(p) => json!(p),
        other => json!(other.name()),
    }
}

/// "ByLayer", "ByBlock" or a percentage 0..=90 (a number, or a string such as "50" or "50%").
fn parse_transparency(v: &Value) -> Option<Transparency> {
    let pct = match v.as_str() {
        Some(s) if s.trim().eq_ignore_ascii_case("bylayer") => return Some(Transparency::ByLayer),
        Some(s) if s.trim().eq_ignore_ascii_case("byblock") => return Some(Transparency::ByBlock),
        Some(s) => s.trim().trim_end_matches('%').trim_end().parse::<f64>().ok()?,
        None => v.as_f64()?,
    };
    (pct.is_finite() && (0.0..=90.0).contains(&pct)).then(|| Transparency::Percent(pct.round() as u8))
}

fn set_xy(p: &mut Vec3, v: &Value) {
    if let Some(q) = point_value(v) {
        p.x = q.x;
        p.y = q.y;
    }
}

fn run_set(s: &mut Session, p: &Value) -> Result<Value> {
    let mut hs = targets(s, p)?;
    if hs.is_empty() {
        return Err(bad("properties.set", "nothing selected"));
    }
    // Only the objects of one type (the Properties palette's and Quick Properties' type list).
    if let Some(ty) = str_param(p, "type").map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("all")) {
        let d = s.doc()?;
        hs.retain(|h| d.entity(*h).is_some_and(|e| e.kind.type_name().eq_ignore_ascii_case(ty)));
        if hs.is_empty() {
            return Err(crate::EngineError::Other(format!("No {ty} objects are selected.")));
        }
    }
    // Objects on a locked layer can't be changed, from the Properties palette either (AutoCAD).
    // (Looked for only when a layer is locked: a search per object was most of a large CHPROP.)
    let before = hs.len();
    {
        let d = s.doc()?;
        let locked: std::collections::HashSet<String> = d.layers.iter().filter(|l| l.locked).map(|l| l.name.to_ascii_lowercase()).collect();
        if !locked.is_empty() {
            hs.retain(|h| !d.entity(*h).is_some_and(|e| locked.contains(&e.common.layer.to_ascii_lowercase())));
        }
    }
    match before - hs.len() {
        0 => {}
        _ if hs.is_empty() => {
            return Err(crate::EngineError::Other(if before == 1 {
                "The object is on a locked layer.".into()
            } else {
                format!("All {before} objects are on locked layers.")
            }));
        }
        1 => s.echo("1 was on a locked layer."),
        k => s.echo(format!("{k} were on a locked layer.")),
    }
    // What each key sets, before anything changes (Q6990): a key no selected object takes is
    // refused by name, and a new `geometry` is checked whole.
    let taken = keys_taken(s.doc()?, &hs, p)?;
    let color = p.get("color").map(|c| parse_color(c).ok_or_else(|| bad("properties.set", "bad colour"))).transpose()?;
    let transparency = p
        .get("transparency")
        .map(|v| parse_transparency(v).ok_or_else(|| bad("properties.set", "transparency must be ByLayer, ByBlock or a percentage from 0 to 90")))
        .transpose()?;
    let thickness = p
        .get("thickness")
        .map(|v| v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad("properties.set", "thickness must be a finite number")))
        .transpose()?;
    let lw = p.get("lineweight").map(|v| super::layer::parse_lw(v).map_err(|m| bad("properties.set", m))).transpose()?;
    let d = s.doc_mut()?;
    // An explicit object linetype must be ByLayer, ByBlock or a loaded definition (as `linetype current` requires).
    let linetype = str_param(p, "linetype")
        .map(|n| {
            if n.eq_ignore_ascii_case("ByLayer") || n.eq_ignore_ascii_case("ByBlock") {
                Ok(n.to_string())
            } else {
                d.linetype(n).map(|t| t.name.clone()).ok_or_else(|| bad("properties.set", format!("linetype `{n}` is not loaded")))
            }
        })
        .transpose()?;
    if let Some(l) = str_param(p, "layer") {
        d.ensure_layer(l);
    }
    let dim_style = str_param(p, "dimStyle")
        .map(|n| d.dim_style(n).map(|st| st.name.clone()).ok_or_else(|| bad("properties.set", format!("dimension style `{n}` not found"))))
        .transpose()?;
    let dim_over = dim_overrides(p)?;
    // MTEXT background mask: true (the drawing's background colour), {color?, scale?}, or
    // false / null to remove it.
    let background: Option<Option<cadaddy_doc::MTextBackground>> = match p.get("background") {
        None => None,
        Some(Value::Null | Value::Bool(false)) => Some(None),
        Some(Value::Bool(true)) => Some(Some(cadaddy_doc::MTextBackground { color: None, scale: 1.5, transparency: 0 })),
        Some(Value::Object(o)) => {
            let color = match o.get("color") {
                None | Some(Value::Null) => None,
                Some(Value::String(c)) if c.eq_ignore_ascii_case("background") => None,
                Some(c) => Some(parse_color(c).ok_or_else(|| bad("properties.set", "bad background colour"))?),
            };
            let scale = o.get("scale").and_then(Value::as_f64).unwrap_or(1.5);
            if !(1.0..=5.0).contains(&scale) {
                return Err(bad("properties.set", "background `scale` must be from 1 to 5"));
            }
            Some(Some(cadaddy_doc::MTextBackground { color, scale, transparency: 0 }))
        }
        Some(_) => return Err(bad("properties.set", "`background` is true, false or {color?, scale?}")),
    };
    let anno_scale = d.current_anno_scale();
    let apply = |e: &mut cadaddy_doc::Entity| {
        // Annotative: Yes supports the current annotation scale; No drops every scale.
        if let Some(a) = p.get("annotative").and_then(Value::as_bool) {
            cadaddy_doc::set_annotative(e, a, &anno_scale);
        }
        if let Some(l) = str_param(p, "layer") {
            e.common.layer = l.into();
        }
        if let Some(c) = color {
            e.common.color = c;
        }
        if let Some(lt) = &linetype {
            e.common.linetype = lt.into();
        }
        if let Some(w) = lw {
            e.common.lineweight = w;
        }
        if let Some(x) = p.get("ltscale").and_then(Value::as_f64).filter(|x| *x > 0.0) {
            e.common.ltscale = x;
        }
        if let Some(t) = transparency {
            e.common.transparency = t;
        }
        if let Some(th) = thickness {
            e.common.thickness = th;
        }
        if let Some(v) = p.get("visible").and_then(Value::as_bool) {
            e.common.visible = v;
        }
        // The whole geometry, as `properties.get` shows it (checked above), then the named fields.
        if let Some(k) = taken.geometry.get(&e.handle) {
            e.kind = k.clone();
        }
        let num = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
        match &mut e.kind {
            EntityKind::Line(l) => {
                if let Some(v) = p.get("start") {
                    set_xy(&mut l.a, v);
                }
                if let Some(v) = p.get("end") {
                    set_xy(&mut l.b, v);
                }
                // One coordinate, each object keeping its other one (several objects at once).
                for (k, c) in [("startX", &mut l.a.x), ("startY", &mut l.a.y), ("endX", &mut l.b.x), ("endY", &mut l.b.y)] {
                    if let Some(x) = num(k) {
                        *c = x;
                    }
                }
                // Length / angle keep the start point and move the end point.
                let (a, b) = (l.a.xy(), l.b.xy());
                let len = num("length").filter(|x| *x > 0.0 && *x < 1e15).unwrap_or_else(|| a.dist(b));
                let ang = num("angle").map(f64::to_radians).unwrap_or_else(|| a.angle_to(b));
                if num("length").is_some() || num("angle").is_some() {
                    let e = cadaddy_geom::Vec2::polar(a, len, ang);
                    if e.is_finite() {
                        l.b.x = e.x;
                        l.b.y = e.y;
                    }
                }
            }
            EntityKind::Solid3d(so) => super::solids::set_solid_props(so, p),
            EntityKind::Circle(c) => {
                if let Some(v) = p.get("center") {
                    set_xy(&mut c.center, v);
                }
                if let Some(x) = num("centerX") {
                    c.center.x = x;
                }
                if let Some(y) = num("centerY") {
                    c.center.y = y;
                }
                if let Some(r) = num("radius").filter(|r| *r > 0.0) {
                    c.radius = r;
                }
                if let Some(dm) = num("diameter").filter(|r| *r > 0.0) {
                    c.radius = dm / 2.0;
                }
                if let Some(cf) = num("circumference").filter(|x| *x > 0.0) {
                    c.radius = cf / cadaddy_geom::TAU;
                }
                if let Some(a) = num("area").filter(|x| *x > 0.0) {
                    c.radius = (a / cadaddy_geom::PI).sqrt();
                }
            }
            EntityKind::Arc(a) => {
                if let Some(v) = p.get("center") {
                    set_xy(&mut a.center, v);
                }
                if let Some(x) = num("centerX") {
                    a.center.x = x;
                }
                if let Some(y) = num("centerY") {
                    a.center.y = y;
                }
                if let Some(r) = num("radius").filter(|r| *r > 0.0) {
                    a.radius = r;
                }
                if let Some(x) = num("startAngle") {
                    a.start = cadaddy_geom::norm_angle(x.to_radians());
                }
                if let Some(x) = num("endAngle") {
                    a.end = cadaddy_geom::norm_angle(x.to_radians());
                }
            }
            EntityKind::Text(t) => {
                if let Some(v) = str_param(p, "text") {
                    t.value = v.to_string();
                }
                if let Some(x) = num("height").filter(|x| *x > 0.0) {
                    t.height = x;
                }
                if let Some(x) = num("rotation") {
                    t.rotation = x.to_radians();
                }
                if let Some(x) = num("widthFactor").filter(|x| *x > 0.0) {
                    t.width_factor = x;
                }
                // The position is the point the text is placed by: moving it moves the text.
                if let Some(to) = p.get("position").and_then(point_value) {
                    let d = to - t.justify_point();
                    for q in std::iter::once(&mut t.insert).chain(t.align_pt.as_mut()) {
                        q.x += d.x;
                        q.y += d.y;
                    }
                }
            }
            EntityKind::MText(t) => {
                if let Some(v) = str_param(p, "text") {
                    t.contents = v.replace('\n', "\\P");
                }
                if let Some(x) = num("height").filter(|x| *x > 0.0) {
                    t.height = x;
                }
                if let Some(x) = num("width").filter(|x| *x >= 0.0) {
                    t.width = x;
                }
                if let Some(x) = num("rotation") {
                    t.rotation = x.to_radians();
                }
                if let Some(bg) = &background {
                    t.background = bg.clone().map(Box::new);
                }
            }
            EntityKind::LwPolyline(pl) => {
                if let Some(x) = num("width").filter(|x| *x >= 0.0) {
                    pl.const_width = x;
                }
                if let Some(c) = p.get("closed").and_then(Value::as_bool) {
                    pl.closed = c;
                }
            }
            EntityKind::Insert(i) => {
                if let Some(x) = num("rotation") {
                    let turn = x.to_radians() - i.rotation;
                    i.rotation = x.to_radians();
                    // The attached text turns with the reference, around its insertion point (as ROTATE does).
                    let base = i.insert.xy();
                    for a in &mut i.attribs {
                        let t = &mut a.text;
                        for q in std::iter::once(&mut t.insert).chain(t.align_pt.as_mut()) {
                            let r = q.xy().rotate_about(base, turn);
                            q.x = r.x;
                            q.y = r.y;
                        }
                        t.rotation = cadaddy_geom::norm_angle(t.rotation + turn);
                        if let Some(ml) = &mut a.multiline {
                            let r = ml.mtext.insert.xy().rotate_about(base, turn);
                            ml.mtext.insert.x = r.x;
                            ml.mtext.insert.y = r.y;
                            ml.mtext.rotation = cadaddy_geom::norm_angle(ml.mtext.rotation + turn);
                        }
                    }
                }
                if let Some(x) = num("scale").filter(|x| *x != 0.0) {
                    // A new positive scale carries the attached attribute text with it, like SCALE about the insertion point.
                    if x > 0.0 && i.scale.x > 0.0 {
                        let m = cadaddy_geom::Mat3::scale_about(i.insert.xy(), x / i.scale.x);
                        for a in &mut i.attribs {
                            let mut k = EntityKind::Text(a.text.clone());
                            k.transform(&m);
                            if let EntityKind::Text(t) = k {
                                a.text = t;
                            }
                            a.transform_multiline(&m);
                        }
                    }
                    i.scale = Vec3::new(x, x, x);
                }
            }
            EntityKind::Dimension(dm) => {
                if let Some(v) = str_param(p, "textOverride") {
                    dm.text = v.to_string();
                    dm.block = None;
                }
                if let Some(st) = &dim_style {
                    dm.style.clone_from(st);
                    dm.block = None;
                }
                if !dim_over.is_empty() {
                    dm.overrides.extend(dim_over.clone());
                    dm.block = None;
                }
            }
            EntityKind::Hatch(h) => {
                if let Some(v) = str_param(p, "pattern") {
                    if !h.pattern.eq_ignore_ascii_case(v) {
                        h.pattern_lines = super::hatch::lines_for(v);
                    }
                    h.pattern = v.to_ascii_uppercase();
                    // The old pattern's definition lines no longer apply.
                    h.pattern_lines.clear();
                    h.solid = h.pattern == "SOLID";
                    if !h.solid {
                        // A named pattern replaces the gradient fill; the renderer draws the gradient first when it is set.
                        h.gradient = None;
                    }
                }
                if let Some(x) = num("scale").filter(|x| *x > 0.0) {
                    h.scale = x;
                }
                if let Some(x) = num("angle") {
                    h.angle = x.to_radians();
                }
            }
            _ => {}
        }
    };
    // Many objects: one pass over the chunks holding them instead of a lookup each (the same
    // result; each object's change depends only on it).
    if hs.len() >= 64 {
        let set: std::collections::HashSet<Handle> = hs.iter().copied().collect();
        let mut found = std::collections::HashSet::new();
        let work = |items: &mut [std::sync::Arc<cadaddy_doc::Entity>]| {
            let mut done = Vec::new();
            for e in items.iter_mut().filter(|e| set.contains(&e.handle)) {
                done.push(e.handle);
                apply(std::sync::Arc::make_mut(e));
            }
            done
        };
        for store in std::iter::once(&mut d.model).chain(d.layouts.iter_mut().map(|l| &mut l.entities)) {
            let slices = store.chunks_mut_where(|h| set.contains(&h));
            #[cfg(not(target_arch = "wasm32"))]
            let done: Vec<Vec<Handle>> = {
                use rayon::prelude::*;
                slices.into_par_iter().map(work).collect()
            };
            #[cfg(target_arch = "wasm32")]
            let done: Vec<Vec<Handle>> = slices.into_iter().map(work).collect();
            found.extend(done.into_iter().flatten());
        }
        if let Some(missing) = hs.iter().find(|h| !found.contains(h)) {
            return Err(cadaddy_doc::DocError::NoEntity(*missing).into());
        }
    } else {
        for h in &hs {
            d.modify_entity(*h, apply)?;
        }
    }
    Ok(json!({ "changed": taken.objects }))
}

/// The keys of `properties.set` that pick the objects (or confirm the call) rather than set a property.
const PICK_KEYS: [&str; 4] = ["handles", "handle", "type", "confirmed"];

/// The properties every object takes (`geometry`: the object's whole geometry, as
/// `properties.get` shows it).
const COMMON_KEYS: &[&str] =
    &["annotative", "layer", "color", "linetype", "lineweight", "ltscale", "transparency", "thickness", "visible", "geometry"];

/// The geometry properties [`run_set`] sets by name on an object of this kind (beside the fields of
/// its `geometry`).
fn kind_keys(k: &EntityKind) -> &'static [&'static str] {
    match k {
        EntityKind::Line(_) => &["start", "end", "startX", "startY", "endX", "endY", "length", "angle"],
        EntityKind::Solid3d(so) => super::solids::solid_prop_keys(so),
        EntityKind::Circle(_) => &["center", "centerX", "centerY", "radius", "diameter", "circumference", "area"],
        EntityKind::Arc(_) => &["center", "centerX", "centerY", "radius", "startAngle", "endAngle"],
        EntityKind::Text(_) => &["text", "height", "rotation", "widthFactor", "position"],
        EntityKind::MText(_) => &["text", "height", "width", "rotation", "background"],
        EntityKind::LwPolyline(_) => &["width", "closed"],
        EntityKind::Insert(_) => &["rotation", "scale"],
        EntityKind::Dimension(_) => &["textOverride", "dimStyle", "textHeight", "arrowSize", "dimScale", "precision"],
        EntityKind::Hatch(_) => &["pattern", "scale", "angle"],
        _ => &[],
    }
}

/// What a `properties.set` call sets: how many of the objects take at least one of its
/// properties, and each object's new geometry (from `geometry` or its fields named on their own,
/// e.g. a mesh's `vertices` and `faces`).
struct Taken {
    objects: usize,
    geometry: std::collections::HashMap<cadaddy_doc::Handle, EntityKind>,
}

/// Q6990: every key of `p` must set something on at least one of the objects `hs`, or the call is
/// refused naming it (it was answered `changed` while changing nothing); a new geometry must be of
/// the object's own type and usable.
fn keys_taken(d: &cadaddy_doc::Drawing, hs: &[cadaddy_doc::Handle], p: &Value) -> Result<Taken> {
    let keys: Vec<&str> = p.as_object().map(|o| o.keys().map(String::as_str).filter(|k| !PICK_KEYS.contains(k)).collect()).unwrap_or_default();
    let given = match p.get("geometry") {
        None => None,
        Some(Value::Object(o)) => Some(o),
        Some(_) => return Err(bad("properties.set", "`geometry` is an object of geometry fields, as properties.get shows them")),
    };
    let mut taken = Taken { objects: 0, geometry: std::collections::HashMap::new() };
    // Only properties every object takes (a colour, a layer: CHPROP on a large selection): each
    // object takes them, with no search per object (that search was most of a large CHPROP).
    if given.is_none() && keys.iter().all(|k| COMMON_KEYS.contains(k)) {
        taken.objects = if keys.is_empty() { 0 } else { hs.len() };
        return Ok(taken);
    }
    let mut used = vec![false; keys.len()];
    let mut types: Vec<&str> = Vec::new();
    for h in hs {
        let Some(e) = d.entity(*h) else { continue };
        let ty = e.kind.type_name();
        if !types.contains(&ty) {
            types.push(ty);
        }
        let named = kind_keys(&e.kind);
        // The geometry as properties.get shows it, only when a key may be one of its fields.
        let by_field = given.is_some() || keys.iter().any(|k| !COMMON_KEYS.contains(k) && !named.contains(k));
        let mut geo = if by_field { serde_json::to_value(&e.kind).unwrap_or(Value::Null) } else { Value::Object(serde_json::Map::new()) };
        let Some(fields) = geo.as_object_mut() else { continue };
        let mut new_geo = false;
        if let Some(g) = given {
            // The type stays: a line can't be made a circle here (looked at before the fields,
            // which would otherwise be refused as not the line's).
            if let Some(v) = g.get("type")
                && !fields.get("type").is_some_and(|t| t.as_str().is_some_and(|t| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case(t))))
            {
                return Err(bad("properties.set", format!("`geometry` type {v} is not the type of {} ({ty}): an object keeps its type", h.hex())));
            }
            for (k, v) in g.iter().filter(|(k, _)| k.as_str() != "type") {
                if !fields.contains_key(k) {
                    return Err(bad("properties.set", format!("`geometry.{k}` is not a field of {} ({ty})", h.hex())));
                }
                fields.insert(k.clone(), v.clone());
                new_geo = true;
            }
        }
        let mut takes = false;
        for (i, k) in keys.iter().enumerate() {
            let by_name = COMMON_KEYS.contains(k) || named.contains(k);
            let field = !by_name && fields.contains_key(*k);
            if field && let Some(v) = p.get(*k) {
                fields.insert((*k).to_string(), v.clone());
                new_geo = true;
            }
            if by_name || field {
                used[i] = true;
                takes = true;
            }
        }
        taken.objects += usize::from(takes);
        if new_geo {
            let mut kind: EntityKind =
                serde_json::from_value(geo).map_err(|err| bad("properties.set", format!("the new geometry of {} ({ty}): {err}", h.hex())))?;
            usable_geometry(&kind).map_err(|why| bad("properties.set", format!("the new geometry of {} ({ty}): {why}", h.hex())))?;
            // A dimension's drawn block is made again from its new definition.
            if let EntityKind::Dimension(dm) = &mut kind {
                dm.block = None;
            }
            if kind != e.kind {
                taken.geometry.insert(*h, kind);
            }
        }
    }
    let unset: Vec<String> = keys.iter().zip(&used).filter(|(_, u)| !**u).map(|(k, _)| format!("`{k}`")).collect();
    if !unset.is_empty() {
        let what = if types.is_empty() { "the selected objects".to_string() } else { types.join(", ") };
        return Err(bad(
            "properties.set",
            format!(
                "{} can't be set on {what}: not a property of {}, so nothing was changed",
                unset.join(", "),
                if types.len() == 1 { "that type" } else { "any of those types" }
            ),
        ));
    }
    Ok(taken)
}

/// Whether a geometry given whole is one the program can draw and keep: a mesh's faces name its
/// own vertices, its points are finite, and solids, surfaces, section planes and splines are valid.
fn usable_geometry(k: &EntityKind) -> std::result::Result<(), String> {
    match k {
        EntityKind::Mesh(m) => {
            if !m.vertices.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()) {
                return Err("a vertex is not a finite point".into());
            }
            let n = m.vertices.len();
            if let Some((i, f)) = m.faces.iter().enumerate().find(|(_, f)| f.v.iter().any(|&x| x as usize >= n)) {
                return Err(format!("face {i} {:?} names a vertex past the last of {n}", f.v));
            }
            Ok(())
        }
        EntityKind::Solid3d(so) if !so.is_valid() => Err("not a valid solid".into()),
        EntityKind::Surface(sf) if !sf.is_valid() => Err("not a valid surface".into()),
        EntityKind::SectionPlane(sp) if !sp.is_valid() => Err("not a valid section plane".into()),
        EntityKind::Spline(sp) if !sp.is_valid() => Err("not a valid spline".into()),
        _ => Ok(()),
    }
}

fn run_color(s: &mut Session, p: &Value) -> Result<Value> {
    let c = p.get("color").and_then(parse_color).ok_or_else(|| bad("color", "`color` is required"))?;
    set_current_color(s.doc_mut()?, c);
    ok()
}

/// `setvar CECOLOR`: the same input as the `color` command, stored the same way.
pub(crate) fn set_current_color_value(s: &mut Session, v: &Value) -> Option<()> {
    // An out-of-range index is refused here, where `color` folds it to ByLayer.
    let c = match v {
        // "RGB:r,g,b" is how `getvar` reads a true colour back, so a saved value can be restored.
        Value::String(t) => match t.trim().get(..4).filter(|p| p.eq_ignore_ascii_case("rgb:")).and_then(|_| t.trim().get(4..)) {
            Some(triple) => Color::parse(triple).filter(|c| matches!(c, Color::True(_))),
            None => Color::parse(t),
        },
        Value::Number(n) => n.as_i64().and_then(|i| Color::parse(&i.to_string())),
        _ => None,
    }?;
    set_current_color(s.doc_mut().ok()?, c);
    Some(())
}

/// `getvar CECOLOR` as AutoCAD gives it, always text: "BYLAYER", "BYBLOCK", the index ("1" for
/// red) or "RGB:r,g,b".
pub(crate) fn current_color_value(d: &cadaddy_doc::Drawing) -> String {
    if let Some(rgb) = d.header.get("CECOLOR_RGB").and_then(|v| v.as_i64()).and_then(|v| u32::try_from(v).ok()) {
        let cadaddy_color::Rgb(r, g, b) = cadaddy_color::Rgb::from_u32(rgb);
        return format!("RGB:{r},{g},{b}");
    }
    match Color::from_aci(d.header.i64("CECOLOR", 256) as i16) {
        Color::ByLayer => "BYLAYER".into(),
        Color::ByBlock => "BYBLOCK".into(),
        other => other.to_aci().to_string(),
    }
}

/// A true colour keeps its RGB in CECOLOR_RGB (which wins for new objects); any other colour must
/// clear a stale one.
fn set_current_color(d: &mut cadaddy_doc::Drawing, c: Color) {
    match c {
        Color::True(rgb) => {
            d.header.set_i64("CECOLOR", i64::from(cadaddy_color::nearest_aci(rgb)));
            d.header.set_i64("CECOLOR_RGB", i64::from(rgb.to_u32()));
        }
        other => {
            d.header.set_i64("CECOLOR", i64::from(other.to_aci()));
            d.header.vars.remove("CECOLOR_RGB");
        }
    }
}

pub(crate) mod linfile;

fn run_linetype(s: &mut Session, p: &Value) -> Result<Value> {
    if linfile::has_file(p) {
        return linfile::run(s, p);
    }
    let d = s.doc_mut()?;
    if let Some(load) = str_param(p, "load") {
        let lib = cadaddy_doc::library::standard_linetypes_for(d);
        let mut n = 0;
        for lt in lib {
            if (load == "*" || lt.name.eq_ignore_ascii_case(load)) && d.linetype(&lt.name).is_none() {
                d.linetypes.push(lt);
                n += 1;
            }
        }
        if n == 0 && load != "*" && d.linetype(load).is_none() {
            return Err(bad("linetype", format!("linetype `{load}` not found in the library")));
        }
    }
    if let Some(cur) = str_param(p, "current") {
        if !["bylayer", "byblock"].contains(&cur.to_ascii_lowercase().as_str()) && d.linetype(cur).is_none() {
            return Err(bad("linetype", format!("linetype `{cur}` is not loaded")));
        }
        d.header.set_str("CELTYPE", cur);
    }
    Ok(
        json!({ "loaded": d.linetypes.iter().map(|l| json!({"name": l.name, "description": l.description})).collect::<Vec<_>>(), "library": cadaddy_doc::library::standard_linetypes().iter().map(|l| l.name.clone()).collect::<Vec<_>>() }),
    )
}

fn run_lweight(s: &mut Session, p: &Value) -> Result<Value> {
    let v = p.get("lineweight").ok_or_else(|| bad("lweight", "`lineweight` is required"))?;
    let code = super::layer::parse_lw(v).map_err(|m| bad("lweight", m))?.to_dxf();
    s.doc_mut()?.header.set_i64("CELWEIGHT", i64::from(code));
    ok()
}

fn run_ltscale(s: &mut Session, p: &Value) -> Result<Value> {
    let v = f64_req("ltscale", p, "scale")?;
    if v <= 0.0 {
        return Err(bad("ltscale", "scale must be positive"));
    }
    s.doc_mut()?.header.set_f64("LTSCALE", v);
    Ok(json!({ "message": "Regenerating model." }))
}

/// The largest THICKNESS, either way.
const MAX_THICKNESS: f64 = 1e12;

fn thickness_in_range(t: f64) -> bool {
    t.is_finite() && t.abs() <= MAX_THICKNESS
}

fn run_thickness(s: &mut Session, p: &Value) -> Result<Value> {
    let t = f64_req("thickness", p, "thickness")?;
    if !thickness_in_range(t) {
        return Err(bad("thickness", "thickness is out of range (-1e12 to 1e12)"));
    }
    s.doc_mut()?.header.set_f64("THICKNESS", t);
    Ok(json!({ "thickness": t }))
}

fn run_units(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc_mut()?;
    for (k, lo, hi) in [("lunits", 1, 5), ("luprec", 0, 8), ("aunits", 0, 4), ("auprec", 0, 8), ("insunits", 0, 24)] {
        if let Some(v) = p.get(k).and_then(Value::as_i64) {
            d.header.set_i64(&k.to_ascii_uppercase(), v.clamp(lo, hi));
        }
    }
    let h = &d.header;
    Ok(
        json!({ "lunits": h.i64("LUNITS", 2), "luprec": h.i64("LUPREC", 4), "aunits": h.i64("AUNITS", 0), "auprec": h.i64("AUPREC", 0), "insunits": h.i64("INSUNITS", 1) }),
    )
}

fn run_limits(s: &mut Session, p: &Value) -> Result<Value> {
    let a = point_req("limits", p, "min")?;
    let b = point_req("limits", p, "max")?;
    let d = s.doc_mut()?;
    d.header.set("LIMMIN", cadaddy_doc::HVal::Point(a.to3(0.0)));
    d.header.set("LIMMAX", cadaddy_doc::HVal::Point(b.to3(0.0)));
    ok()
}

fn style_json(st: &cadaddy_doc::TextStyle, current: &str) -> Value {
    json!({
        "name": st.name,
        "font": st.font,
        "bigFont": st.big_font,
        "height": st.height,
        "widthFactor": st.width_factor,
        "oblique": st.oblique.to_degrees(),
        "backwards": st.backwards,
        "upsideDown": st.upside_down,
        "vertical": st.vertical,
        "annotative": st.annotative,
        "current": st.name.eq_ignore_ascii_case(current),
        "trueType": cadaddy_fonts::TextFont::resolve(&st.font).is_outline(),
    })
}

fn styles_json(d: &cadaddy_doc::Drawing) -> Value {
    let cur = d.header.str("TEXTSTYLE", "Standard");
    json!({ "current": cur, "styles": d.text_styles.iter().map(|t| style_json(t, &cur)).collect::<Vec<_>>() })
}

fn run_style(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("style", "`name` is required"))?.trim().to_string();
    names::check("style", "text style", &name)?;
    let d = s.doc_mut()?;
    let idx = match d.text_styles.iter().position(|t| t.name.eq_ignore_ascii_case(&name)) {
        Some(i) => i,
        None => {
            d.text_styles.push(cadaddy_doc::TextStyle { name: name.clone(), ..Default::default() });
            d.text_styles.len() - 1
        }
    };
    let num = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
    if let Some(st) = d.text_styles.get_mut(idx) {
        if let Some(f) = str_param(p, "font").map(str::trim).filter(|f| !f.is_empty()) {
            st.font = f.to_string();
        }
        if let Some(f) = str_param(p, "bigFont") {
            st.big_font = f.to_string();
        }
        if let Some(h) = num("height").filter(|h| *h >= 0.0) {
            st.height = h;
        }
        if let Some(w) = num("widthFactor").filter(|w| *w > 0.0 && *w <= 100.0) {
            st.width_factor = w;
        }
        if let Some(o) = num("oblique").filter(|o| o.abs() <= 85.0) {
            st.oblique = o.to_radians();
        }
        for (k, slot) in [
            ("backwards", &mut st.backwards),
            ("upsideDown", &mut st.upside_down),
            ("vertical", &mut st.vertical),
            ("annotative", &mut st.annotative),
        ] {
            if let Some(b) = p.get(k).and_then(Value::as_bool) {
                *slot = b;
            }
        }
    }
    if bool_or(p, "current", true) {
        d.header.set_str("TEXTSTYLE", &name);
    }
    Ok(styles_json(d))
}

fn run_style_list(s: &mut Session, _p: &Value) -> Result<Value> {
    Ok(styles_json(s.doc()?))
}

fn run_style_current(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("style.current", "`name` is required"))?;
    let d = s.doc_mut()?;
    let n = d.text_style(name).map(|t| t.name.clone()).ok_or_else(|| bad("style.current", format!("no text style `{name}`")))?;
    d.header.set_str("TEXTSTYLE", &n);
    ok()
}

/// Text style names used by entities (in model, paper spaces and blocks), dimension,
/// multileader and table styles (their cell styles), and the text of complex linetypes.
pub(super) fn text_styles_in_use(d: &cadaddy_doc::Drawing) -> Vec<String> {
    let mut out: Vec<String> = d.dim_styles.iter().map(|s| s.text_style.clone()).collect();
    out.extend(d.mleader_styles.iter().map(|s| s.text_style.clone()));
    out.extend(d.table_styles.iter().flat_map(|s| s.cell_styles.iter().map(|c| c.text_style.clone())));
    out.extend(d.linetypes.iter().flat_map(|lt| lt.pattern.iter().filter_map(|el| el.style.clone())));
    let stores = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).chain(d.blocks.values().map(|b| &b.entities));
    for st in stores {
        for e in st.iter() {
            match &e.kind {
                EntityKind::Text(t) => out.push(t.style.clone()),
                EntityKind::MText(t) => out.push(t.style.clone()),
                EntityKind::AttDef(a) => out.push(a.text.style.clone()),
                EntityKind::Insert(i) => out.extend(i.attribs.iter().map(|a| a.text.style.clone())),
                EntityKind::MLeader(m) => out.extend(m.text.iter().map(|t| t.style.clone())),
                _ => {}
            }
        }
    }
    out
}

fn run_style_rename(s: &mut Session, p: &Value) -> Result<Value> {
    let from = str_param(p, "from").ok_or_else(|| bad("style.rename", "`from` is required"))?.to_string();
    let to = str_param(p, "to").map(str::trim).ok_or_else(|| bad("style.rename", "`to` is required"))?.to_string();
    names::check("style.rename", "text style", &to)?;
    let d = s.doc_mut()?;
    if from.eq_ignore_ascii_case("Standard") {
        return Err(bad("style.rename", "the Standard style cannot be renamed"));
    }
    if d.text_style(&to).is_some() && !to.eq_ignore_ascii_case(&from) {
        return Err(bad("style.rename", format!("a text style `{to}` already exists")));
    }
    let st = d.text_styles.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&from)).ok_or_else(|| bad("style.rename", "no such style"))?;
    st.name = to.clone();
    // References follow the new name.
    let fix = |n: &mut String| {
        if n.eq_ignore_ascii_case(&from) {
            *n = to.clone();
        }
    };
    if d.header.str("TEXTSTYLE", "Standard").eq_ignore_ascii_case(&from) {
        d.header.set_str("TEXTSTYLE", &to);
    }
    d.dim_styles.iter_mut().for_each(|x| fix(&mut x.text_style));
    d.mleader_styles.iter_mut().for_each(|x| fix(&mut x.text_style));
    let uses = |k: &EntityKind| match k {
        EntityKind::Text(t) => t.style.eq_ignore_ascii_case(&from),
        EntityKind::MText(t) => t.style.eq_ignore_ascii_case(&from),
        EntityKind::AttDef(a) => a.text.style.eq_ignore_ascii_case(&from),
        EntityKind::Insert(i) => i.attribs.iter().any(|a| a.text.style.eq_ignore_ascii_case(&from)),
        EntityKind::MLeader(m) => m.text.iter().any(|t| t.style.eq_ignore_ascii_case(&from)),
        _ => false,
    };
    let repoint = |k: &mut EntityKind| match k {
        EntityKind::Text(t) => fix(&mut t.style),
        EntityKind::MText(t) => fix(&mut t.style),
        EntityKind::AttDef(a) => fix(&mut a.text.style),
        EntityKind::Insert(i) => i.attribs.iter_mut().for_each(|a| fix(&mut a.text.style)),
        EntityKind::MLeader(m) => m.text.iter_mut().for_each(|t| fix(&mut t.style)),
        _ => {}
    };
    let mut hs: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| uses(&e.kind)).map(|e| e.handle).collect();
    hs.extend(d.layouts.iter().flat_map(|l| l.entities.iter().filter(|e| uses(&e.kind)).map(|e| e.handle)));
    for h in hs {
        d.modify_entity(h, |e| repoint(&mut e.kind))?;
    }
    // Block definitions too, so their text keeps resolving to the renamed style.
    for block in d.blocks.values_mut() {
        let hs: Vec<cadaddy_doc::Handle> = block.entities.iter().filter(|e| uses(&e.kind)).map(|e| e.handle).collect();
        if !hs.is_empty() {
            let b = std::sync::Arc::make_mut(block);
            for h in hs {
                b.entities.modify(h, |e| repoint(&mut e.kind));
            }
        }
    }
    Ok(styles_json(d))
}

fn run_style_delete(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("style.delete", "`name` is required"))?.to_string();
    let d = s.doc_mut()?;
    if name.eq_ignore_ascii_case("Standard") {
        return Err(bad("style.delete", "the Standard style cannot be deleted"));
    }
    if d.header.str("TEXTSTYLE", "Standard").eq_ignore_ascii_case(&name) {
        return Err(bad("style.delete", "the current text style cannot be deleted"));
    }
    if text_styles_in_use(d).iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        return Err(bad("style.delete", format!("text style `{name}` is in use")));
    }
    let before = d.text_styles.len();
    d.text_styles.retain(|t| !t.name.eq_ignore_ascii_case(&name));
    if d.text_styles.len() == before {
        return Err(bad("style.delete", format!("no text style `{name}`")));
    }
    Ok(styles_json(d))
}

fn dimstyles_json(d: &cadaddy_doc::Drawing) -> Value {
    json!({ "current": d.header.str("DIMSTYLE", "Standard"), "styles": d.dim_styles.iter().map(|s| s.name.clone()).collect::<Vec<_>>() })
}

fn run_dimstyle(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("dimstyle", "`name` is required"))?.trim().to_string();
    names::check("dimstyle", "dimension style", &name)?;
    let d = s.doc_mut()?;
    let base = d.dim_style(&d.header.str("DIMSTYLE", "Standard")).cloned().unwrap_or_default();
    let idx = match d.dim_styles.iter().position(|t| t.name.eq_ignore_ascii_case(&name)) {
        Some(i) => i,
        None => {
            d.dim_styles.push(cadaddy_doc::DimStyle { name: name.clone(), ..base });
            d.dim_styles.len() - 1
        }
    };
    let mut rejected = Vec::new();
    if let (Some(st), Some(src)) = (d.dim_styles.get_mut(idx), p.as_object()) {
        let fields: serde_json::Map<String, Value> =
            src.iter().filter(|(k, _)| !matches!(k.as_str(), "name" | "current")).map(|(k, v)| (k.clone(), v.clone())).collect();
        rejected = st.apply_fields(&fields);
    }
    if bool_or(p, "current", true) {
        d.header.set_str("DIMSTYLE", &name);
    }
    // Editing or making the current style current clears the SETVAR overrides.
    if d.header.str("DIMSTYLE", "Standard").eq_ignore_ascii_case(&name) {
        d.sync_dim_vars();
    }
    let mut out = dimstyles_json(d);
    if !rejected.is_empty()
        && let Some(o) = out.as_object_mut()
    {
        o.insert("ignored".into(), json!(rejected));
    }
    Ok(out)
}

fn run_dimstyle_list(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc()?;
    let mut out = dimstyles_json(d);
    if let Some(n) = str_param(p, "name") {
        let st = d.dim_style(n).ok_or_else(|| bad("dimstyle.list", format!("no dimension style `{n}`")))?;
        let vars: serde_json::Map<String, Value> = {
            let v = serde_json::to_value(st).unwrap_or(Value::Null);
            cadaddy_doc::DIMVARS.iter().filter_map(|(var, field)| v.get(*field).map(|x| ((*var).to_string(), x.clone()))).collect()
        };
        if let Some(o) = out.as_object_mut() {
            o.insert("style".into(), serde_json::to_value(st).unwrap_or(Value::Null));
            o.insert("variables".into(), Value::Object(vars));
        }
    }
    Ok(out)
}

fn run_dimstyle_current(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("dimstyle.current", "`name` is required"))?;
    let d = s.doc_mut()?;
    let n = d.dim_style(name).map(|t| t.name.clone()).ok_or_else(|| bad("dimstyle.current", format!("no dimension style `{name}`")))?;
    d.header.set_str("DIMSTYLE", &n);
    d.sync_dim_vars();
    Ok(dimstyles_json(d))
}

fn dims_using(d: &cadaddy_doc::Drawing, name: &str) -> Vec<(cadaddy_doc::Space, cadaddy_doc::Handle)> {
    let mut out = Vec::new();
    for space in std::iter::once(cadaddy_doc::Space::Model).chain(d.layouts.iter().map(|l| cadaddy_doc::Space::Paper(l.name.clone()))) {
        if let Some(st) = d.space(&space) {
            for e in st.iter() {
                let uses = match &e.kind {
                    EntityKind::Dimension(dm) => dm.style.eq_ignore_ascii_case(name),
                    EntityKind::Leader(l) => l.style.eq_ignore_ascii_case(name),
                    EntityKind::Tolerance(t) => t.style.eq_ignore_ascii_case(name),
                    _ => false,
                };
                if uses {
                    out.push((space.clone(), e.handle));
                }
            }
        }
    }
    out
}

/// Dimensions and leaders inside block definitions that use the style (block name, entity handle).
fn block_dims_using(d: &cadaddy_doc::Drawing, name: &str) -> Vec<(String, cadaddy_doc::Handle)> {
    let mut out = Vec::new();
    for (bname, b) in &d.blocks {
        for e in b.entities.iter() {
            let uses = match &e.kind {
                EntityKind::Dimension(dm) => dm.style.eq_ignore_ascii_case(name),
                EntityKind::Leader(l) => l.style.eq_ignore_ascii_case(name),
                EntityKind::Tolerance(t) => t.style.eq_ignore_ascii_case(name),
                _ => false,
            };
            if uses {
                out.push((bname.clone(), e.handle));
            }
        }
    }
    out
}

fn run_dimstyle_rename(s: &mut Session, p: &Value) -> Result<Value> {
    let from = str_param(p, "from").ok_or_else(|| bad("dimstyle.rename", "`from` is required"))?.to_string();
    let to = str_param(p, "to").map(str::trim).ok_or_else(|| bad("dimstyle.rename", "`to` is required"))?.to_string();
    names::check("dimstyle.rename", "dimension style", &to)?;
    let d = s.doc_mut()?;
    if from.eq_ignore_ascii_case("Standard") {
        return Err(bad("dimstyle.rename", "the Standard style cannot be renamed"));
    }
    if d.dim_style(&to).is_some() && !to.eq_ignore_ascii_case(&from) {
        return Err(bad("dimstyle.rename", format!("a dimension style `{to}` already exists")));
    }
    let st = d.dim_styles.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&from)).ok_or_else(|| bad("dimstyle.rename", "no such dimension style"))?;
    st.name = to.clone();
    if d.header.str("DIMSTYLE", "Standard").eq_ignore_ascii_case(&from) {
        d.header.set_str("DIMSTYLE", &to);
    }
    for (_, h) in dims_using(d, &from) {
        d.modify_entity(h, |e| match &mut e.kind {
            EntityKind::Dimension(dm) => dm.style = to.clone(),
            EntityKind::Leader(l) => l.style = to.clone(),
            EntityKind::Tolerance(t) => t.style = to.clone(),
            _ => {}
        })?;
    }
    for (bname, h) in block_dims_using(d, &from) {
        if let Some(b) = d.blocks.get_mut(&bname) {
            std::sync::Arc::make_mut(b).entities.modify(h, |e| match &mut e.kind {
                EntityKind::Dimension(dm) => dm.style = to.clone(),
                EntityKind::Leader(l) => l.style = to.clone(),
                _ => {}
            });
        }
    }
    Ok(dimstyles_json(d))
}

fn run_dimstyle_delete(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name").ok_or_else(|| bad("dimstyle.delete", "`name` is required"))?.to_string();
    let d = s.doc_mut()?;
    if name.eq_ignore_ascii_case("Standard") {
        return Err(bad("dimstyle.delete", "the Standard style cannot be deleted"));
    }
    if d.header.str("DIMSTYLE", "Standard").eq_ignore_ascii_case(&name) {
        return Err(bad("dimstyle.delete", "the current dimension style cannot be deleted"));
    }
    if !dims_using(d, &name).is_empty() || !block_dims_using(d, &name).is_empty() {
        return Err(bad("dimstyle.delete", format!("dimension style `{name}` is in use")));
    }
    let before = d.dim_styles.len();
    d.dim_styles.retain(|t| !t.name.eq_ignore_ascii_case(&name));
    if d.dim_styles.len() == before {
        return Err(bad("dimstyle.delete", format!("no dimension style `{name}`")));
    }
    Ok(dimstyles_json(d))
}

/// A dimension's text height, arrow size, overall scale (DIMSCALE) and precision as Properties
/// sets them: per-dimension overrides, as in AutoCAD's Properties palette.
fn dim_overrides(p: &Value) -> Result<serde_json::Map<String, Value>> {
    let mut o = serde_json::Map::new();
    for (key, field, zero_ok) in [("textHeight", "textHeight", false), ("arrowSize", "arrowSize", true), ("dimScale", "scale", false)] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            let x = v
                .as_f64()
                .filter(|x| x.is_finite() && (*x > 0.0 || (zero_ok && *x == 0.0)))
                .ok_or_else(|| bad("properties.set", format!("`{key}` must be a positive number")))?;
            o.insert(field.into(), json!(x));
        }
    }
    if let Some(v) = p.get("precision").filter(|v| !v.is_null()) {
        let n = v.as_u64().filter(|n| *n <= 8).ok_or_else(|| bad("properties.set", "`precision` must be 0 to 8 decimal places"))?;
        o.insert("decimals".into(), json!(n));
    }
    Ok(o)
}

/// Per-dimension style overrides (DIMOVERRIDE): merge fields, or `clear` them.
pub(super) fn dim_override(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    let clear = bool_or(p, "clear", false);
    let fields: serde_json::Map<String, Value> = p
        .as_object()
        .map(|o| o.iter().filter(|(k, _)| !matches!(k.as_str(), "handles" | "handle" | "clear")).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    // Validate against a scratch style; store canonical field names.
    let mut scratch = cadaddy_doc::DimStyle::default();
    let rejected = scratch.apply_fields(&fields);
    let good: serde_json::Map<String, Value> = fields
        .iter()
        .filter(|(k, _)| !rejected.contains(k))
        .filter_map(|(k, v)| cadaddy_doc::DimStyle::field_name(k).map(|f| (f.to_string(), v.clone())))
        .collect();
    if !clear && good.is_empty() {
        return Err(bad("dimoverride", format!("no valid dimension variables given (ignored: {})", rejected.join(", "))));
    }
    let d = s.doc_mut()?;
    let mut n = 0;
    for h in &hs {
        d.modify_entity(*h, |e| {
            if let EntityKind::Dimension(dm) = &mut e.kind {
                if clear {
                    dm.overrides.clear();
                }
                for (k, v) in &good {
                    dm.overrides.insert(k.clone(), v.clone());
                }
                dm.block = None;
                n += 1;
            }
        })?;
    }
    Ok(json!({ "changed": n, "ignored": rejected }))
}

fn run_tablestyle(s: &mut Session, p: &Value) -> Result<Value> {
    if let Some(n) = str_param(p, "name") {
        names::check("tablestyle", "table style", n.trim())?;
    }
    let d = s.doc_mut()?;
    if let Some(name) = str_param(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        let idx = match d.table_styles.iter().position(|t| t.name.eq_ignore_ascii_case(name)) {
            Some(i) => i,
            None => {
                d.table_styles.push(cadaddy_doc::TableStyle { name: name.to_string(), ..Default::default() });
                d.table_styles.len() - 1
            }
        };
        if let Some(st) = d.table_styles.get_mut(idx) {
            if let Some(h) = p.get("textHeight").and_then(Value::as_f64).filter(|h| h.is_finite() && *h > 0.0) {
                st.text_height = h;
            }
            if let Some(m) = p.get("margin").and_then(Value::as_f64).filter(|h| h.is_finite() && *h >= 0.0) {
                st.margin = m;
            }
            if let Some(b) = p.get("title").and_then(Value::as_bool) {
                st.title = b;
            }
            if let Some(b) = p.get("header").and_then(Value::as_bool) {
                st.header = b;
            }
        }
        super::table::tablestyle_cell_style(d, name, p)?;
        if bool_or(p, "current", true) {
            d.header.set_str("CTABLESTYLE", name);
        }
    }
    Ok(json!({ "current": d.header.str("CTABLESTYLE", "Standard"), "styles": serde_json::to_value(&d.table_styles).unwrap_or(Value::Null) }))
}

fn run_mleaderstyle(s: &mut Session, p: &Value) -> Result<Value> {
    // The leader type and block content are checked before anything changes.
    let leader_type = match str_param(p, "leaderType").map(|t| t.trim().to_ascii_lowercase()) {
        None => None,
        Some(t) if matches!(t.as_str(), "straight" | "spline" | "none") => Some(t),
        Some(_) => return Err(bad("mleaderstyle", "`leaderType` must be \"straight\", \"spline\" or \"none\"")),
    };
    let block = match str_param(p, "block").map(str::trim) {
        None => None,
        Some("") => Some(String::new()),
        Some(n) => Some(super::mleader_content::block_name(s, n).map_err(|e| bad("mleaderstyle", e.to_string()))?),
    };
    let block_center = match str_param(p, "blockAttach").map(str::to_ascii_lowercase).as_deref() {
        None => None,
        Some("center") => Some(true),
        Some("insertion") => Some(false),
        Some(_) => return Err(bad("mleaderstyle", "`blockAttach` must be \"center\" or \"insertion\"")),
    };
    // A number that can't be used is refused by name, not dropped (battle test 6: arrowSize -5
    // made the style with the default 0.18).
    for (key, zero_ok) in [("arrowSize", true), ("textHeight", false), ("landingGap", true), ("dogleg", true)] {
        let Some(v) = p.get(key).filter(|v| !v.is_null()) else { continue };
        match v.as_f64() {
            Some(n) if n.is_finite() && (n > 0.0 || zero_ok && n == 0.0) => {}
            Some(_) => return Err(bad("mleaderstyle", format!("`{key}` must be {} (got {v})", if zero_ok { "0 or more" } else { "more than 0" }))),
            None => return Err(bad("mleaderstyle", format!("`{key}` must be a number"))),
        }
    }
    if let Some(n) = str_param(p, "name") {
        names::check("mleaderstyle", "multileader style", n.trim())?;
    }
    let d = s.doc_mut()?;
    if let Some(name) = str_param(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        let idx = match d.mleader_styles.iter().position(|t| t.name.eq_ignore_ascii_case(name)) {
            Some(i) => i,
            None => {
                d.mleader_styles.push(cadaddy_doc::MLeaderStyle { name: name.to_string(), ..Default::default() });
                d.mleader_styles.len() - 1
            }
        };
        if let Some(st) = d.mleader_styles.get_mut(idx) {
            let num = |k: &str| p.get(k).and_then(Value::as_f64).filter(|h| h.is_finite() && *h >= 0.0);
            if let Some(v) = num("arrowSize") {
                st.arrow_size = v;
            }
            if let Some(v) = num("textHeight").filter(|v| *v > 0.0) {
                st.text_height = v;
            }
            if let Some(v) = num("landingGap") {
                st.landing_gap = v;
            }
            if let Some(v) = num("dogleg") {
                st.dogleg = v;
            }
            if let Some(t) = str_param(p, "textStyle") {
                st.text_style = t.to_string();
            }
            if let Some(a) = p.get("annotative").and_then(Value::as_bool) {
                st.annotative = a;
            }
            if let Some(t) = &leader_type {
                st.leader_type.clone_from(t);
            }
            if let Some(b) = &block {
                st.block.clone_from(b);
            }
            if let Some(c) = block_center {
                st.block_center = c;
            }
        }
        if bool_or(p, "current", true) {
            d.header.set_str("CMLEADERSTYLE", name);
        }
    }
    Ok(json!({ "current": d.header.str("CMLEADERSTYLE", "Standard"), "styles": serde_json::to_value(&d.mleader_styles).unwrap_or(Value::Null) }))
}

fn run_ptype(s: &mut Session, p: &Value) -> Result<Value> {
    // PDMODE is a shape 0..=4 plus 32 (circle) and/or 64 (square).
    let mode = match p.get("pdmode") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_i64().filter(|m| (0..=100).contains(m) && m & !96 <= 4).ok_or_else(|| bad("ddptype", "`pdmode` must be 0..4, plus 32 and/or 64"))?,
        ),
    };
    let d = s.doc_mut()?;
    if let Some(m) = mode {
        d.header.set_i64("PDMODE", m);
    }
    if let Some(z) = p.get("pdsize").and_then(Value::as_f64) {
        d.header.set_f64("PDSIZE", z);
    }
    ok()
}

pub(crate) fn run_rename(s: &mut Session, p: &Value) -> Result<Value> {
    let table = str_param(p, "table").unwrap_or("layer").to_ascii_lowercase();
    let from = str_param(p, "from").ok_or_else(|| bad("rename", "`from` is required"))?.to_string();
    let to = str_param(p, "to").ok_or_else(|| bad("rename", "`to` is required"))?.to_string();
    match table.as_str() {
        "layer" => {
            // The command body, not `execute`: RENAME records the one undo step.
            let set = find_command("layer.set").ok_or_else(|| bad("rename", "no layer.set command"))?;
            (set.run)(s, &json!({ "name": from, "newName": to }))?;
        }
        "block" => rename::block(s, &from, &to)?,
        "plotstyle" => rename::plotstyle(s, &from, &to)?,
        "vport" | "viewport" => rename::vport(s, &from, &to)?,
        "material" => rename::material(s, &from, &to)?,
        "mleaderstyle" | "multileaderstyle" => rename::simple(s, "mleaderstyle", &from, &to)?,
        "tablestyle" | "view" | "ucs" => rename::simple(s, &table, &from, &to)?,
        "style" | "textstyle" => {
            run_style_rename(s, &json!({ "from": from, "to": to }))?;
        }
        "dimstyle" => {
            run_dimstyle_rename(s, &json!({ "from": from, "to": to }))?;
        }
        "linetype" | "ltype" => {
            names::check("rename", "linetype", &to)?;
            let d = s.doc_mut()?;
            if ["ByBlock", "ByLayer", "Continuous"].iter().any(|n| from.eq_ignore_ascii_case(n)) {
                return Err(bad("rename", format!("the {from} linetype cannot be renamed")));
            }
            if d.linetype(&to).is_some() && !to.eq_ignore_ascii_case(&from) {
                return Err(bad("rename", format!("a linetype `{to}` already exists")));
            }
            let st = d.linetypes.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&from)).ok_or_else(|| bad("rename", "no such linetype"))?;
            st.name = to.clone();
            // References follow the new name.
            let fix = |n: &mut String| {
                if n.eq_ignore_ascii_case(&from) {
                    *n = to.clone();
                }
            };
            let fix_name = |n: &mut cadaddy_doc::Name| {
                if n.eq_ignore_ascii_case(&from) {
                    *n = to.as_str().into();
                }
            };
            d.layers.iter_mut().for_each(|l| fix(&mut l.linetype));
            if d.header.str("CELTYPE", "ByLayer").eq_ignore_ascii_case(&from) {
                d.header.set_str("CELTYPE", &to);
            }
            let users = |st: &cadaddy_doc::EntityStore| -> Vec<cadaddy_doc::Handle> {
                st.iter().filter(|e| e.common.linetype.eq_ignore_ascii_case(&from)).map(|e| e.handle).collect()
            };
            let mut hs = users(&d.model);
            hs.extend(d.layouts.iter().flat_map(|l| users(&l.entities)));
            for h in hs {
                d.modify_entity(h, |e| fix_name(&mut e.common.linetype))?;
            }
            for block in d.blocks.values_mut() {
                let hs = users(&block.entities);
                if !hs.is_empty() {
                    let b = std::sync::Arc::make_mut(block);
                    for h in hs {
                        b.entities.modify(h, |e| fix_name(&mut e.common.linetype));
                    }
                }
            }
        }
        _ => return Err(bad("rename", "unsupported table")),
    }
    ok()
}

/// A system variable's current value as the prompt's default ("12.0000,9.0000" for a point).
fn var(s: &Session, name: &str) -> Option<String> {
    match crate::sysvars::get(s, name)? {
        Value::String(t) => Some(t),
        Value::Array(a) => {
            Some(a.iter().take(2).map(|v| v.as_f64().map_or_else(|| v.to_string(), |f| format!("{f:.4}"))).collect::<Vec<_>>().join(","))
        }
        // A point: "0.0000,0.0000".
        Value::Object(o) => Some(format!("{:.4},{:.4}", o.get("x")?.as_f64()?, o.get("y")?.as_f64()?)),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use cadaddy_color::Color;
    use serde_json::json;

    use crate::Session;

    #[test]
    fn properties_set_rejects_out_of_range_colour() {
        let mut s = Session::new();
        s.execute("line", &json!({ "points": [[0, 0], [50, 0]] })).unwrap();
        let h = s.doc().unwrap().model.last().unwrap().handle.hex();
        s.execute("properties.set", &json!({ "handles": [h], "color": 1 })).unwrap();
        let col = |s: &Session| s.doc().unwrap().model.last().unwrap().common.color;
        for bad in [300, -5, 257] {
            let e = s.execute("properties.set", &json!({ "handles": [h], "color": bad })).unwrap_err();
            assert!(e.to_string().contains("bad colour"), "{e}");
            assert_eq!(col(&s), Color::Index(1));
        }
        s.execute("properties.set", &json!({ "handles": [h], "color": 256 })).unwrap();
        assert_eq!(col(&s), Color::ByLayer);
        s.execute("properties.set", &json!({ "handles": [h], "color": 0 })).unwrap();
        assert_eq!(col(&s), Color::ByBlock);
    }

    #[test]
    fn properties_set_rejects_unloaded_linetype() {
        let mut s = Session::new();
        s.execute("linetype", &json!({ "load": "DASHED" })).unwrap();
        s.execute("line", &json!({ "points": [[0, 0], [50, 0]] })).unwrap();
        let h = s.doc().unwrap().model.last().unwrap().handle.hex();
        s.execute("properties.set", &json!({ "handles": [h], "linetype": "DASHED" })).unwrap();
        assert!(s.execute("properties.set", &json!({ "handles": [h], "linetype": "NOPE" })).is_err());
        let lt = |s: &Session| s.doc().unwrap().model.last().unwrap().common.linetype.clone();
        assert_eq!(lt(&s), "DASHED");
        for ok in ["ByBlock", "ByLayer"] {
            s.execute("properties.set", &json!({ "handles": [h], "linetype": ok })).unwrap();
            assert_eq!(lt(&s), ok);
        }
    }
}
