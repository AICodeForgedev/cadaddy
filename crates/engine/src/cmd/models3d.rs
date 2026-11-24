//! The 3D furniture and fixture library ([`cadaddy_doc::library::models3d`]): place a model as a
//! block (its plan view and 3D body), list the models, and give placed 2D library symbols their 3D
//! twins at mounting height. Models are drawn in inches and placed at the drawing's units.

use std::collections::HashSet;
use std::sync::Arc;

use cadaddy_doc::library::models3d::{self, Axis, Model, Size};
use cadaddy_doc::{Block, EntityKind, Handle, Insert};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::*;
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("models3d.place", "3D Library...", run_place)
            .menu(&["Insert", "3D Library..."])
            .alias(&["lib3d"])
            .params("{name (e.g. \"M3_DESK\"; see models3d.list), at: [x, y] or [x, y, z] (the floor under it), rotation? (degrees), width?, depth?, height?, length? (in inches within the model's ranges; see models3d.list), size?: {width?, depth?, height?, length?} (the same sizes together)} → {handle, block, size}: the model's plan view and 3D body, at the drawing's units; a size other than the default is its own block (M3_DESK_72X30X30)")
            .interactive(|_| Ok(Box::new(PlaceM::default()))),
        CommandSpec::new("models3d.list", "List 3D Models", run_list)
            .params("{query?, category?} → {models: [{name, label, category, mountHeight (inches), twinOf?, sizes: [{name, default, min, max, about?}] (inches; empty: one fixed size), defined}]}")
            .noundo(),
        CommandSpec::new("models3d.twins", "Add 3D Twins", run_twins)
            .menu(&["Insert", "Add 3D Twins to Symbols"])
            .params("{handles? (placed library symbols; default every one in the current space)} → {added, twins: [handles]}: each symbol with a 3D model gets its body at the mounting height, once (a twin of that body at the same x, y and z is kept: stacked floors each get theirs)")
            .interactive(|_| Ok(Box::new(super::machines::SelectRun::new("models3d.twins", "ADD 3D TWINS")))),
    ]
}

fn other(m: impl Into<String>) -> EngineError {
    EngineError::Other(m.into())
}

/// Drawing units per inch (INSUNITS; unitless: inches unless the drawing is metric). Models are
/// drawn in inches; FURNISH sizes the plan's furniture against them with this too.
pub(crate) fn drawing_units_per_inch(d: &cadaddy_doc::Drawing) -> f64 {
    match d.header.i64("INSUNITS", 0) {
        1 => 1.0,
        2 => 1.0 / 12.0,
        4 => 25.4,
        5 => 2.54,
        6 => 0.0254,
        14 => 2.54 / 10.0,
        _ if d.header.i64("MEASUREMENT", 0) == 1 => 25.4,
        _ => 1.0,
    }
}

fn units_per_inch(s: &Session) -> Result<f64> {
    Ok(drawing_units_per_inch(s.doc()?))
}

/// Define the model's block (plan view and body) unless the drawing has one of that name.
fn define(s: &mut Session, name: &str, entities: Vec<cadaddy_doc::Entity>, description: String) -> Result<String> {
    let d = s.doc_mut()?;
    if let Some(b) = d.block(name) {
        return Ok(b.name.clone());
    }
    let mut blk = Block::new(name);
    blk.base = Vec3::ZERO;
    blk.description = description;
    for mut e in entities {
        e.handle = d.new_handle();
        blk.entities.push(e);
    }
    d.blocks.insert(name.to_string(), Arc::new(blk));
    Ok(name.to_string())
}

fn find(name: &str) -> Result<&'static Model> {
    models3d::model(name).ok_or_else(|| other(format!("No 3D model named \"{}\" (see models3d.list).", name.trim())))
}

fn insert(s: &mut Session, block: &str, at: Vec3, rotation: f64, scale: f64) -> Result<Handle> {
    if !(at.x.is_finite() && at.y.is_finite() && at.z.is_finite() && rotation.is_finite()) {
        return Err(other("Requires a valid point and rotation."));
    }
    s.add_entity(EntityKind::Insert(Insert {
        block: block.to_string(),
        insert: at,
        scale: Vec3::new(scale, scale, scale),
        rotation,
        attribs: Vec::new(),
        cols: 1,
        rows: 1,
        col_spacing: 0.0,
        row_spacing: 0.0,
        clip: None,
    }))
}

fn place(s: &mut Session, m: &Model, size: Size, at: Vec3, rotation_deg: f64) -> Result<Value> {
    let k = units_per_inch(s)?;
    let name = m.block_name(size);
    let description = if m.is_default(size) {
        format!("{} (CADaddy 3D library)", m.label)
    } else {
        format!("{} at {} (CADaddy 3D library)", m.label, size_json(m, size))
    };
    let block = define(s, &name, m.entities_sized(size), description)?;
    let h = insert(s, &block, at, rotation_deg.to_radians(), k)?;
    Ok(json!({ "handle": h.hex(), "block": block, "size": size_json(m, size) }))
}

/// A size as `{width: 72, depth: 30, …}` in the model's parameter names.
fn size_json(m: &Model, size: Size) -> Value {
    let get = |a: Axis| match a {
        Axis::Width => size.w,
        Axis::Depth => size.d,
        Axis::Height => size.h,
    };
    Value::Object(m.params.iter().map(|p| (p.name.to_string(), json!(get(p.axis)))).collect())
}

/// The size `p` asks for: `size: {width, …}` and/or the size names on their own.
fn size_param(m: &Model, p: &Value) -> Result<Size> {
    const CMD: &str = "models3d.place";
    let mut given: Vec<(String, f64)> = Vec::new();
    let mut take = |k: &str, v: &Value| -> Result<()> {
        let x = v.as_f64().ok_or_else(|| bad(CMD, format!("`{k}` is a size in inches")))?;
        given.push((k.to_string(), x));
        Ok(())
    };
    match p.get("size") {
        None | Some(Value::Null) => {}
        Some(Value::Object(o)) => {
            for (k, v) in o {
                take(k, v)?;
            }
        }
        Some(_) => return Err(bad(CMD, "`size` is {width?, depth?, height?, length?} in inches")),
    }
    for prm in m.params {
        if let Some(v) = p.get(prm.name) {
            take(prm.name, v)?;
        }
    }
    let given: Vec<(&str, f64)> = given.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    m.size(&given).map_err(|e| bad(CMD, e))
}

fn run_place(s: &mut Session, p: &Value) -> Result<Value> {
    let m = find(str_param(p, "name").ok_or_else(|| bad("models3d.place", "`name` is required"))?)?;
    let at = p.get("at").and_then(Value::as_array).ok_or_else(|| bad("models3d.place", "`at` is [x, y] or [x, y, z]"))?;
    let c = |i: usize| at.get(i).and_then(Value::as_f64);
    let (Some(x), Some(y)) = (c(0), c(1)) else { return Err(bad("models3d.place", "`at` is [x, y] or [x, y, z]")) };
    let size = size_param(m, p)?;
    place(s, m, size, Vec3::new(x, y, c(2).unwrap_or(0.0)), f64_or(p, "rotation", 0.0))
}

fn run_list(s: &mut Session, p: &Value) -> Result<Value> {
    let query = str_param(p, "query").unwrap_or("");
    let category = str_param(p, "category");
    let d = s.doc().ok();
    let list: Vec<Value> = models3d::models()
        .iter()
        .filter(|m| m.matches(query) && category.is_none_or(|c| m.category.eq_ignore_ascii_case(c)))
        .map(|m| {
            json!({
                "name": m.name, "label": m.label, "category": m.category, "mountHeight": m.mount_in,
                "twinOf": m.twin_of, "sizes": sizes(m), "defined": d.is_some_and(|d| d.block(m.name).is_some()),
            })
        })
        .collect();
    Ok(json!({ "models": list }))
}

/// A model's sizes with their defaults and ranges, inches.
fn sizes(m: &Model) -> Vec<Value> {
    m.params
        .iter()
        .map(|p| {
            let mut v = json!({ "name": p.name, "default": p.default, "min": p.min, "max": p.max });
            if !p.about.is_empty() {
                v["about"] = json!(p.about);
            }
            v
        })
        .collect()
}

/// A twin's block: the model's body only (the symbol already draws the plan).
fn twin_block(s: &mut Session, m: &Model) -> Result<String> {
    define(s, &format!("{}_BODY", m.name), m.body(), format!("{} 3D body (CADaddy 3D library)", m.label))
}

fn run_twins(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = if p.get("handles").is_some() || p.get("handle").is_some() {
        targets(s, p)?
    } else {
        let d = s.doc()?;
        d.space(&s.space()).map(|st| st.iter().map(|e| e.handle).collect()).unwrap_or_default()
    };
    let k = units_per_inch(s)?;
    // The symbols with a model, and where they are.
    let mut work: Vec<(&'static Model, Vec3, f64)> = Vec::new();
    {
        let d = s.doc()?;
        for h in &hs {
            let Some(e) = d.entity(*h) else { continue };
            let EntityKind::Insert(i) = &e.kind else { continue };
            if let Some(m) = models3d::twin(&i.block) {
                work.push((m, i.insert, i.rotation));
            }
        }
    }
    // Once: a twin (the same body block) already at that x, y and z is kept. The twins already
    // in the space are read once, by body and place.
    let tol = 1e-6 * k.max(1.0);
    let mut there: HashSet<(String, [i64; 3])> = HashSet::new();
    {
        let d = s.doc()?;
        if let Some(st) = d.space(&s.space()) {
            for e in st.iter() {
                if let EntityKind::Insert(i) = &e.kind
                    && i.block.to_ascii_uppercase().ends_with("_BODY")
                {
                    there.insert((i.block.to_ascii_uppercase(), cell(i.insert, tol)));
                }
            }
        }
    }
    let mut made = Vec::new();
    for (m, at, rot) in work {
        let block = twin_block(s, m)?;
        let key = block.to_ascii_uppercase();
        let c = cell(at, tol);
        let mut near = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [c[0] + x, c[1] + y, c[2] + z])));
        if near.any(|n| there.contains(&(key.clone(), n))) {
            continue;
        }
        made.push(insert(s, &block, at, rot, k)?.hex());
        there.insert((key, c));
    }
    Ok(json!({ "added": made.len(), "twins": made }))
}

/// The grid cell of `p` at spacing `tol` (twins closer than `tol` share a cell or neighbour).
fn cell(p: Vec3, tol: f64) -> [i64; 3] {
    // Saturating: far-out coordinates share the edge cell, never wrap.
    let q = |v: f64| (v / tol).round().clamp(-9.0e15, 9.0e15) as i64;
    [q(p.x), q(p.y), q(p.z)]
}

/// Typed: the model's name, then where it goes.
#[derive(Default)]
struct PlaceM {
    model: Option<&'static Model>,
}

impl Interactive for PlaceM {
    fn name(&self) -> &'static str {
        "3D LIBRARY"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match self.model {
            None => Prompt::new("Enter 3D model name (e.g. M3_DESK; ? to list)", Accept::TEXT),
            Some(m) => Prompt::new(format!("Specify insertion point for {}", m.label), Accept::POINT),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        match (self.model, i) {
            (_, Input::Cancel) => Ok(Step::Cancel),
            (None, Input::Text(t)) if t.trim() == "?" => {
                let names: Vec<&str> = models3d::models().iter().map(|m| m.name).collect();
                s.echo(names.join(", "));
                Ok(Step::Continue)
            }
            (None, Input::Text(t)) => {
                self.model = Some(find(&t)?);
                Ok(Step::Continue)
            }
            (None, Input::Enter) => Ok(Step::Cancel),
            (Some(m), Input::Point(p)) => {
                place(s, m, m.default_size(), Vec3::new(p.x, p.y, 0.0), 0.0)?;
                Ok(Step::Done)
            }
            _ => Ok(Step::Continue),
        }
    }
}
