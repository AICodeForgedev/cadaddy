//! Reading DWG with CADaddy's own codec alone (Q203): the file's header variables, classes, table
//! records, blocks, entities and objects, each decoded into the DXF groups the DXF reader builds
//! drawings from ([`cadaddy_dwgcodec::entities`]), put in a DXF's sections and read as one.
//!
//! Block records whose stored names repeat (files from some writers call every layout's block
//! *Paper_Space) get DXF's names: *Model_Space and *Paper_Space for the header's two spaces,
//! *Paper_Space0, 1, … for the other layouts' blocks in their tab order.

use std::collections::{HashMap, HashSet};

use cadaddy_doc::Drawing;
use cadaddy_dwgcodec::Dwg;
use cadaddy_dwgcodec::entities::records::Record;
use cadaddy_dwgcodec::entities::{Entity, Group, Value};
use cadaddy_dwgcodec::header::{HeaderVars, Value as HV};
use cadaddy_dxf::Tag;

use crate::dwg_native::tag;
use crate::{IoError, Result};

fn s(code: i32, v: impl Into<String>) -> Tag {
    Tag::s(code, v.into())
}

fn i(code: i32, v: i64) -> Tag {
    tag(&Group { code, value: Value::Int(v) })
}

fn f(code: i32, v: f64) -> Tag {
    tag(&Group { code, value: Value::Real(v) })
}

fn hex(code: i32, h: u64) -> Tag {
    tag(&Group { code, value: Value::Handle(h) })
}

/// What a header handle variable names: the DXF group and the names to look in.
fn named(var: &str) -> Option<i32> {
    Some(match var {
        "CLAYER" => 8,
        "TEXTSTYLE" | "DIMTXSTY" => 7,
        "CELTYPE" | "DIMLTYPE" | "DIMLTEX1" | "DIMLTEX2" => 6,
        "DIMSTYLE" | "CMLSTYLE" | "UCSNAME" | "PUCSNAME" | "UCSBASE" | "PUCSBASE" | "UCSORTHOREF" | "PUCSORTHOREF" => 2,
        "DIMBLK" | "DIMBLK1" | "DIMBLK2" | "DIMLDRBLK" => 1,
        _ => return None,
    })
}

/// The file's code page by its DXF name (a DWG gives it by number).
fn code_page(dwg: &Dwg) -> Option<&'static str> {
    Some(match dwg.code_page() {
        28 => "ANSI_1250",
        29 => "ANSI_1251",
        30 => "ANSI_1252",
        31 => "ANSI_1253",
        32 => "ANSI_1254",
        33 => "ANSI_1255",
        34 => "ANSI_1256",
        35 => "ANSI_1257",
        36 => "ANSI_874",
        37 => "ANSI_932",
        38 => "ANSI_936",
        39 => "ANSI_949",
        40 => "ANSI_950",
        _ => return None,
    })
}

/// A string of a DWG older than 2007, as the codec read it (its code-page bytes as Latin-1),
/// decoded with the file's code page and its `\U+XXXX` / `\M+nXXXX` escapes resolved. `None`
/// when there is nothing to decode (ASCII without escapes).
fn decode_pre2007(v: &str, page: Option<&str>) -> Option<String> {
    let bytes: Vec<u8> = v.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect::<Option<_>>()?;
    let escaped = v.contains("\\U+") || v.contains("\\u+") || v.contains("\\M+") || v.contains("\\m+");
    (!bytes.is_ascii() || escaped).then(|| cadaddy_dxf::decode_text(&bytes, page))
}

/// The header variables as DXF's HEADER groups.
fn header(dwg: &Dwg, hv: &HeaderVars, name_of: &HashMap<u64, String>) -> Vec<Tag> {
    let mut out = vec![s(9, "$ACADVER"), s(1, dwg.version.id())];
    if let Some(p) = code_page(dwg) {
        out.extend([s(9, "$DWGCODEPAGE"), s(3, p)]);
    }
    let var = |out: &mut Vec<Tag>, name: &str| out.push(s(9, format!("${name}")));
    for (name, value) in &hv.vars {
        if name.starts_with("UNKNOWN")
            || name.ends_with("_CONTROL")
            || name.starts_with("DICTIONARY_")
            || name.starts_with("BLOCK_RECORD_")
            || name.starts_with("LTYPE_BY")
        {
            continue;
        }
        match (*name, value) {
            ("FLAGS", HV::Int(flags)) => {
                let lw = cadaddy_dwgcodec::entities::lineweight((flags & 0x1f) as u8);
                for (n, t) in [
                    ("CELWEIGHT", i(370, lw)),
                    ("ENDCAPS", i(280, (flags >> 5) & 3)),
                    ("JOINSTYLE", i(280, (flags >> 7) & 3)),
                    ("LWDISPLAY", i(290, i64::from(flags & 0x200 == 0))),
                    ("XEDIT", i(290, i64::from(flags & 0x400 == 0))),
                    ("EXTNAMES", i(290, i64::from(flags & 0x800 != 0))),
                    ("PSTYLEMODE", i(290, i64::from(flags & 0x2000 != 0))),
                    ("OLESTARTUP", i(290, i64::from(flags & 0x4000 != 0))),
                ] {
                    var(&mut out, n);
                    out.push(t);
                }
            }
            ("HANDSEED", HV::Handle(h)) => {
                var(&mut out, name);
                out.push(hex(5, h.value));
            }
            (_, HV::Handle(h)) => {
                let Some(code) = named(name) else { continue };
                let Some(n) = name_of.get(&h.value) else { continue };
                var(&mut out, name);
                out.push(s(code, n.clone()));
            }
            (_, HV::Bool(b)) => {
                var(&mut out, name);
                out.push(i(70, i64::from(*b)));
            }
            (_, HV::Int(n)) => {
                var(&mut out, name);
                out.push(i(if i16::try_from(*n).is_ok() { 70 } else { 90 }, *n));
            }
            (_, HV::Double(x)) => {
                var(&mut out, name);
                out.push(f(40, *x));
            }
            (_, HV::Point2(p)) => {
                var(&mut out, name);
                out.extend([f(10, p[0]), f(20, p[1])]);
            }
            (_, HV::Point3(p)) => {
                var(&mut out, name);
                out.extend([f(10, p[0]), f(20, p[1]), f(30, p[2])]);
            }
            (_, HV::Text(t)) => {
                var(&mut out, name);
                out.push(s(1, t.to_string_lossy()));
            }
            (_, HV::Color(c)) => {
                let n = match c.rgb >> 24 {
                    0xC0 => 256,
                    0xC1 => 0,
                    0xC3 => i64::from(c.rgb & 0xFF),
                    _ if dwg.version < cadaddy_dwgcodec::Version::R2004 => i64::from(c.index),
                    _ => i64::from(c.index),
                };
                var(&mut out, name);
                out.push(i(62, n));
            }
            _ => {}
        }
    }
    // MEASUREMENT lives in the template section (spec §22).
    if let Some(t) = dwg.section("AcDb:Template")
        && let Some(m) = t.data.get(..)
        && m.len() >= 4
    {
        let len = usize::from(u16::from_le_bytes([m[0], m[1]]));
        if let Some(v) = m.get(2 + len..4 + len) {
            out.push(s(9, "$MEASUREMENT"));
            out.push(i(70, i64::from(u16::from_le_bytes([v[0], v[1]]))));
        }
    }
    out
}

/// An entity's record (`0 NAME` and its groups).
fn entity_record(e: &Entity) -> Vec<Tag> {
    let mut out = Vec::with_capacity(e.groups.len() + 1);
    out.push(s(0, e.name.clone()));
    out.extend(e.groups.iter().map(tag));
    out
}

/// What [`read`] couldn't read, and what it kept as it was stored.
#[derive(Debug, Default)]
pub struct ReadReport {
    /// Objects the codec couldn't decode and couldn't keep either, with why.
    pub failed: Vec<(u64, String)>,
    /// Entities the codec doesn't decode (a type not read yet, a custom class, solids, underlays,
    /// proxies) or couldn't decode (damaged data), kept raw in the drawing as they were stored
    /// (`dwg_keep` writes them back unchanged): handle and DXF name, with why when the data was damaged.
    pub kept: Vec<(u64, String)>,
    /// Objects (not entities) the codec doesn't decode (proxies, custom classes, dynamic block data,
    /// SUN, FIELDLIST, a type not read yet) or couldn't decode (damaged data), kept raw as they
    /// were stored: handle and DXF class name, with why when the data was damaged.
    pub kept_objects: Vec<(u64, String)>,
}

/// Reads a DWG file with the codec alone.
pub fn read(bytes: &[u8]) -> Result<(Drawing, ReadReport)> {
    let fmt = |e: cadaddy_dwgcodec::Error| IoError::Format(format!("DWG: {e}"));
    let dwg = cadaddy_dwgcodec::read(bytes).map_err(fmt)?;
    let hv = dwg.header_vars().map_err(fmt)?;
    let classes = dwg.classes().map_err(fmt)?;
    let (ents, mut failed) = cadaddy_dwgcodec::entities::decode_all_keeping(&dwg).map_err(fmt)?;
    let (recs, rec_failed, kept_objects) = cadaddy_dwgcodec::entities::records::decode_all_keeping(&dwg).map_err(fmt)?;
    failed.extend(rec_failed);
    let lists = cadaddy_dwgcodec::entities::block_lists(&dwg, &ents).map_err(fmt)?;
    let names = cadaddy_dwgcodec::entities::Names::read(&dwg, &classes);
    let space = |name: &str| match hv.get(name) {
        Some(HV::Handle(h)) if h.value != 0 => Some(h.value),
        _ => None,
    };
    let (model, paper) = (space("BLOCK_RECORD_MODEL_SPACE"), space("BLOCK_RECORD_PAPER_SPACE"));

    // Block record names, distinct as DXF needs them.
    let mut block_names: HashMap<u64, String> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    let layouts: Vec<&Record> = recs.iter().filter(|r| r.name == "LAYOUT").collect();
    let layout_block =
        |l: &Record| l.groups.iter().filter(|g| g.code == 330).nth(1).and_then(|g| if let Value::Handle(h) = g.value { Some(h) } else { None });
    let tab = |l: &Record| l.groups.iter().find(|g| g.code == 71).and_then(|g| if let Value::Int(n) = g.value { Some(n) } else { None }).unwrap_or(0);
    let mut by_tab: Vec<&&Record> = layouts.iter().collect();
    by_tab.sort_by_key(|l| tab(l));
    let mut paper_n = 0;
    for l in by_tab {
        let Some(b) = layout_block(l) else { continue };
        let name = if Some(b) == model {
            "*Model_Space".to_string()
        } else if Some(b) == paper {
            "*Paper_Space".to_string()
        } else {
            let n = format!("*Paper_Space{paper_n}");
            paper_n += 1;
            n
        };
        taken.insert(name.to_ascii_uppercase());
        block_names.insert(b, name);
    }
    for r in recs.iter().filter(|r| r.name == "BLOCK_RECORD") {
        if block_names.contains_key(&r.handle) {
            continue;
        }
        // The codec's name: block references in entities use it (anonymous blocks share a stored name).
        let stored = names.block(r.handle).map(str::to_string).unwrap_or_else(|| {
            r.groups.iter().find(|g| g.code == 2).and_then(|g| if let Value::Str(s) = &g.value { Some(s.clone()) } else { None }).unwrap_or_default()
        });
        let mut name = stored.clone();
        let mut k = 0;
        while taken.contains(&name.to_ascii_uppercase()) {
            name = format!("{stored}{k}");
            k += 1;
        }
        taken.insert(name.to_ascii_uppercase());
        block_names.insert(r.handle, name);
    }

    // Names by handle, for the header's handle variables.
    let mut name_of: HashMap<u64, String> = HashMap::new();
    for r in &recs {
        if let Some(n) = r.groups.iter().find(|g| g.code == 2).and_then(|g| if let Value::Str(s) = &g.value { Some(s.clone()) } else { None }) {
            name_of.insert(r.handle, n);
        }
    }
    name_of.extend(block_names.iter().map(|(h, n)| (*h, n.clone())));

    let mut tags: Vec<Tag> = Vec::new();
    let section = |tags: &mut Vec<Tag>, name: &str| tags.extend([s(0, "SECTION"), s(2, name)]);
    let end = |tags: &mut Vec<Tag>| tags.push(s(0, "ENDSEC"));

    section(&mut tags, "HEADER");
    tags.extend(header(&dwg, &hv, &name_of));
    end(&mut tags);

    section(&mut tags, "CLASSES");
    for c in &classes.classes {
        tags.extend([
            s(0, "CLASS"),
            s(1, c.dxf_name.to_string_lossy()),
            s(2, c.cpp_name.to_string_lossy()),
            s(3, c.app_name.to_string_lossy()),
            i(90, i64::from(c.proxy_flags)),
            i(91, i64::from(c.instances)),
            i(280, i64::from(c.was_zombie)),
            i(281, i64::from(c.item_class_id == 0x1F2)),
        ]);
    }
    end(&mut tags);

    // Tables, in DXF's order, each record in the file's order.
    section(&mut tags, "TABLES");
    for table in ["VPORT", "LTYPE", "LAYER", "STYLE", "VIEW", "UCS", "APPID", "DIMSTYLE", "BLOCK_RECORD"] {
        let rows: Vec<&Record> = recs.iter().filter(|r| r.name == table).collect();
        tags.extend([s(0, "TABLE"), s(2, table)]);
        // The table head's handle: the header's control variable names it (it is what a drawing
        // keeps as `TABLE/<name>` in `kept_handles`).
        let control = match table {
            "LTYPE" => "LINETYPE_CONTROL".to_string(),
            "BLOCK_RECORD" => "BLOCK_CONTROL".to_string(),
            t => format!("{t}_CONTROL"),
        };
        if let Some(HV::Handle(h)) = hv.get(&control) {
            if h.value != 0 {
                tags.push(s(5, format!("{:X}", h.value)));
            }
        }
        tags.extend([s(100, "AcDbSymbolTable"), i(70, rows.len() as i64)]);
        if table == "DIMSTYLE" {
            tags.push(s(100, "AcDbDimStyleTable"));
        }
        for r in rows {
            tags.push(s(0, r.name.clone()));
            let rename = (table == "BLOCK_RECORD").then(|| block_names.get(&r.handle)).flatten();
            tags.extend(r.groups.iter().map(|g| match (rename, g.code) {
                (Some(n), 2) => s(2, n.clone()),
                _ => tag(g),
            }));
        }
        tags.push(s(0, "ENDTAB"));
    }
    end(&mut tags);

    // Entities by handle; their owners' lists give the order.
    let by_handle: HashMap<u64, &Entity> = ents.iter().map(|e| (e.handle, e)).collect();
    let owned: HashSet<u64> = ents.iter().flat_map(|e| e.children.iter().copied()).collect();
    // A layout's viewports are numbered in their order in its block (DXF 68 and 69 aren't stored
    // in DWG): the first, 1, is the sheet's own.
    let emit = |tags: &mut Vec<Tag>, list: &[u64]| {
        let mut viewport = 0;
        for h in list {
            if owned.contains(h) {
                continue;
            }
            let Some(e) = by_handle.get(h) else { continue };
            tags.extend(entity_record(e));
            if e.name == "VIEWPORT" {
                viewport += 1;
                tags.extend([i(68, viewport), i(69, viewport)]);
            }
            for c in &e.children {
                if let Some(child) = by_handle.get(c) {
                    tags.extend(entity_record(child));
                }
            }
        }
    };

    section(&mut tags, "BLOCKS");
    for r in recs.iter().filter(|r| r.name == "BLOCK_RECORD") {
        let Some(b) = &r.block else { continue };
        let name = block_names.get(&r.handle).cloned().unwrap_or_default();
        let paper_block = Some(r.handle) == paper;
        tags.extend([s(0, "BLOCK"), hex(5, b.block_entity.unwrap_or(0)), hex(330, r.handle), s(100, "AcDbEntity")]);
        if paper_block {
            tags.push(i(67, 1));
        }
        tags.extend([
            s(8, "0"),
            s(100, "AcDbBlockBegin"),
            s(2, name.clone()),
            i(70, b.flags),
            f(10, b.base[0]),
            f(20, b.base[1]),
            f(30, b.base[2]),
            s(3, name),
            s(1, b.xref_path.clone()),
        ]);
        if !b.description.is_empty() {
            tags.push(s(4, b.description.clone()));
        }
        if Some(r.handle) != model && !paper_block {
            emit(&mut tags, lists.get(&r.handle).map(Vec::as_slice).unwrap_or_default());
        }
        tags.extend([s(0, "ENDBLK"), hex(5, b.endblk.unwrap_or(0)), hex(330, r.handle), s(100, "AcDbEntity")]);
        if paper_block {
            tags.push(i(67, 1));
        }
        tags.extend([s(8, "0"), s(100, "AcDbBlockEnd")]);
    }
    end(&mut tags);

    section(&mut tags, "ENTITIES");
    for space in [model, paper].into_iter().flatten() {
        emit(&mut tags, lists.get(&space).map(Vec::as_slice).unwrap_or_default());
    }
    end(&mut tags);

    // Objects: the named object dictionary first.
    section(&mut tags, "OBJECTS");
    let root = space("DICTIONARY_NAMED_OBJECTS");
    let objects: Vec<&Record> = recs.iter().filter(|r| !is_table_record(&r.name)).collect();
    for r in objects.iter().filter(|r| Some(r.handle) == root).chain(objects.iter().filter(|r| Some(r.handle) != root)) {
        tags.push(s(0, r.name.clone()));
        tags.extend(r.groups.iter().map(tag));
    }
    end(&mut tags);

    // From 2013 the ACIS data of solids, regions and bodies is in the data storage section, one
    // record per entity.
    let mut store_note = None;
    if dwg.version >= cadaddy_dwgcodec::Version::R2013
        && let Some(section) = dwg.section("AcDb:AcDsPrototype_1b")
    {
        match cadaddy_dwgcodec::acds::decode(&section.data) {
            Ok(records) if !records.is_empty() => data_store(&mut tags, &records),
            Ok(_) => {}
            Err(e) => store_note = Some(format!("DWG: the data storage section (the ACIS data of solids) couldn't be read and was left out ({e})")),
        }
    }
    tags.push(s(0, "EOF"));

    if dwg.version < cadaddy_dwgcodec::Version::R2007 {
        let page = code_page(&dwg);
        for t in &mut tags {
            if let cadaddy_dxf::Value::Str(v) = &mut t.value
                && let Some(text) = decode_pre2007(v, page)
            {
                *v = text.into();
            }
        }
    }
    let mut tags = crate::dwg_keep::unstash_tags(&tags).unwrap_or(tags);
    // The DWG's text (characters) as DXF writes it, caret codes for control characters and
    // carets, which the DXF reader decodes; kept records too, stored as the codec's are.
    crate::dxf_read::mtext_dxf::dwg_text(&mut tags, false);
    let mut d = crate::dxf_read::read_tags(tags)?;
    d.read_notes.extend(store_note);
    let kept = kept_entities(&d);
    let kinds_of = |list: &[(u64, String)]| {
        let mut kinds: Vec<String> = list.iter().map(|(_, e)| e.split(':').next().unwrap_or("?").to_string()).collect();
        kinds.sort();
        kinds.dedup();
        kinds.join(", ")
    };
    if !kept.is_empty() {
        d.read_notes.push(format!("DWG: {} entities kept as-is, not editable ({})", kept.len(), kinds_of(&kept)));
    }
    if !kept_objects.is_empty() {
        d.read_notes.push(format!("DWG: {} objects kept as-is, not editable ({})", kept_objects.len(), kinds_of(&kept_objects)));
    }
    if !failed.is_empty() {
        d.read_notes.push(format!(
            "DWG: {} records couldn't be read and were left out ({}); saving over the original file would lose them",
            failed.len(),
            kinds_of(&failed)
        ));
    }
    Ok((d, ReadReport { failed, kept, kept_objects }))
}

/// The ACDSDATA section of `records` (handle and ASM data): the schema of the ACIS data and a
/// record for each.
fn data_store(tags: &mut Vec<Tag>, records: &[(u64, Vec<u8>)]) {
    tags.extend([s(0, "SECTION"), s(2, "ACDSDATA"), i(70, 2), i(71, records.len() as i64)]);
    tags.extend([
        s(0, "ACDSSCHEMA"),
        i(90, 1),
        s(1, "AcDb3DSolid_ASM_Data"),
        s(2, "AcDbDs::ID"),
        i(280, 10),
        i(91, 8),
        s(2, "ASM_Data"),
        i(280, 15),
        i(91, 0),
    ]);
    for (handle, data) in records {
        tags.extend([
            s(0, "ACDSRECORD"),
            i(90, 1),
            s(2, "AcDbDs::ID"),
            i(280, 10),
            hex(320, *handle),
            s(2, "ASM_Data"),
            i(280, 15),
            i(94, data.len() as i64),
        ]);
        for chunk in data.chunks(127) {
            tags.push(tag(&Group { code: 310, value: Value::Str(chunk.iter().map(|b| format!("{b:02X}")).collect()) }));
        }
    }
    tags.push(s(0, "ENDSEC"));
}

/// The entities of a drawing kept raw (as stored, not decoded): handle and DXF name. Those a CADaddy
/// writer kept through a save (`dwg_keep`) and this reader put back count too.
fn kept_entities(d: &Drawing) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let stores = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).chain(d.blocks.values().map(|b| &b.entities));
    for store in stores {
        for e in store.iter() {
            if let cadaddy_doc::EntityKind::Unknown(u) = &e.kind
                && u.tags.iter().any(|t| t.code == 100 && t.value.trim() == cadaddy_dwgcodec::entities::RAW_SUBCLASS)
            {
                out.push((e.handle.0, u.dxf_type.clone()));
            }
        }
    }
    out
}

fn is_table_record(name: &str) -> bool {
    matches!(name, "VPORT" | "LTYPE" | "LAYER" | "STYLE" | "VIEW" | "UCS" | "APPID" | "DIMSTYLE" | "BLOCK_RECORD")
}
