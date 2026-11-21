use std::collections::BTreeSet;

use cadaddy_doc::foreign::Foreign;
use cadaddy_doc::*;
use cadaddy_geom::{Vec2, Vec3};

use super::container::{self, CHUNK_HEADER_LEN, HEADER_LEN, Writer};
use super::*;

/// DXF text from lines of `code value`.
fn dxf(src: &str) -> String {
    let mut out = String::new();
    for line in src.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (code, value) = line.split_once(' ').unwrap_or((line, ""));
        out.push_str(&format!("{code}\n{value}\n"));
    }
    out
}

fn first<T>(d: &Drawing, f: impl Fn(&EntityKind) -> Option<T>) -> T {
    d.model.iter().find_map(|e| f(&e.kind)).unwrap()
}

/// A synthetic drawing with an object of every kind (in model space, a block and a layout),
/// another program's object, tables and header variables: a DXF written for the purpose, plus
/// the kinds easier to build in code.
fn every_kind() -> Drawing {
    let src = dxf(include_str!("every_kind.dxf.txt"));
    let mut d = crate::read_dxf(src.as_bytes()).unwrap();
    d.read_notes.clear();
    let mtext = first(&d, |k| if let EntityKind::MText(m) = k { Some(m.clone()) } else { None });
    let loops = first(&d, |k| if let EntityKind::Hatch(h) = k { Some(h.loops.clone()) } else { None });
    let mleader = MLeader {
        leaders: vec![vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)]],
        landing: Vec3::new(10.0, 5.0, 0.0),
        dogleg: 2.0,
        text: Some(mtext),
        style: "Standard".into(),
        arrow_size: 2.5,
        spline: false,
        block: None,
        roots: Vec::new(),
        leader_color: Some(cadaddy_color::Color::Index(1)),
        leader_linetype: Some("DASHED".into()),
        arrow: Some("_DOT".into()),
        text_frame: true,
    };
    let cell = |t: &str| TableCell { text: t.into(), ..Default::default() };
    let mut rows = vec![vec![cell("Schedule"), cell("")], vec![cell("A"), cell("B")]];
    if let Some(c) = rows.get_mut(0).and_then(|r| r.get_mut(0)) {
        c.merged = Some((1, 2));
    }
    let table = Table {
        insert: Vec3::new(5.0, 20.0, 0.0),
        col_widths: vec![1.5, 2.5],
        row_heights: vec![0.5, 0.4],
        cells: rows,
        text_height: 0.2,
        title: true,
        ..Table::default()
    };
    let image: Image = serde_json::from_value(serde_json::json!({
        "insert": {"x": 1.0, "y": 2.0, "z": 0.0},
        "u": {"x": 0.01, "y": 0.0, "z": 0.0},
        "v": {"x": 0.0, "y": 0.01, "z": 0.0},
        "size": {"x": 640.0, "y": 480.0},
        "path": "photo.png",
        "clip": [{"x": 0.0, "y": 0.0}, {"x": 100.0, "y": 100.0}],
        "clipping": true,
    }))
    .unwrap();
    for kind in [
        EntityKind::MLeader(Box::new(mleader)),
        EntityKind::Table(Box::new(table)),
        EntityKind::Region(Region { loops }),
        EntityKind::Image(Box::new(image)),
        EntityKind::AttDef(Box::new(Attrib {
            tag: "ROOM".into(),
            prompt: "Room?".into(),
            ..first(&d, |k| if let EntityKind::Insert(i) = k { i.attribs.first().cloned() } else { None })
        })),
    ] {
        d.add(&Space::Model, Common { layer: "WALLS".into(), ..Common::default() }, kind).unwrap();
    }
    let paper = Space::Paper(d.layouts.first().map(|l| l.name.clone()).unwrap());
    let vp = Viewport {
        center: Vec3::new(5.0, 4.0, 0.0),
        width: 8.0,
        height: 6.0,
        view_center: Vec2::new(5.0, 2.5),
        view_height: 12.0,
        id: 2,
        locked: true,
        frozen_layers: vec!["WALLS".into()],
        anno_scale: Some("1:50".into()),
        layer_colors: Vec::new(),
        layer_linetypes: Vec::new(),
        layer_lineweights: Vec::new(),
        clip: None,
        on: true,
        twist: 0.25,
    };
    d.add(&paper, Common::default(), EntityKind::Viewport(Box::new(vp))).unwrap();
    d.add(&paper, Common::default(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(1.0, 1.0, 0.0) })).unwrap();
    d
}

/// `d` as read back from its .cdy bytes, with the reading notes.
fn cycle(d: &Drawing) -> (Drawing, Vec<String>) {
    let bytes = model::write(d, None).unwrap();
    let (back, rep) = model::read(&bytes).unwrap();
    (back, rep.notes)
}

#[test]
fn every_kind_and_table_roundtrips_exactly() {
    let d = every_kind();
    let mut kinds: BTreeSet<&str> = d.model.iter().map(|e| e.kind.type_name()).collect();
    for b in d.blocks.values() {
        kinds.extend(b.entities.iter().map(|e| e.kind.type_name()));
    }
    for l in &d.layouts {
        kinds.extend(l.entities.iter().map(|e| e.kind.type_name()));
    }
    assert_eq!(kinds.len(), 30, "{kinds:?}");
    assert!(!d.foreign.is_empty(), "the fixture keeps another program's object");
    assert!(d.layers.iter().any(|l| l.name == "WALLS"));
    let (back, notes) = cycle(&d);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, d);
    for d in [Drawing::new_imperial(), Drawing::new_metric()] {
        assert_eq!(cycle(&d).0, d);
    }
}

#[test]
fn the_agent_state_reads_without_the_drawing() {
    let mut d = every_kind();
    let state = r#"{"guided_job":{"id":"job-1"}}"#;
    d.agent = Some(state.to_string()).into();
    let bytes = crate::write(&d, "job.cdy").unwrap();
    assert_eq!(agent(&bytes), Ok(Some(state.to_string())));
    // A checkpoint (written without its preview) too.
    assert_eq!(agent(&write_cdy_checkpoint(&d).unwrap()), Ok(Some(state.to_string())));
    d.agent = None.into();
    assert_eq!(agent(&crate::write(&d, "plan.cdy").unwrap()), Ok(None), "a drawing without one");
    assert!(agent(b"not a drawing").is_err());
    let mut cut = bytes.clone();
    cut.truncate(bytes.len() - 8);
    assert!(agent(&cut).is_err(), "a damaged index: the whole file is read instead");
}

#[test]
fn the_public_api_and_io_dispatch_read_what_they_write() {
    let d = every_kind();
    let bytes = crate::write(&d, "plan.cdy").unwrap();
    assert!(is_cdy(&bytes));
    let (back, rep) = read_cdy_report(&bytes).unwrap();
    assert_eq!(back, d);
    let png = rep.thumbnail.unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    let m = rep.manifest.unwrap();
    assert_eq!(m["format"], 1);
    assert_eq!(m["thumbnail"], "THMB");
    assert_eq!(m["insunits"], 4);
    assert_eq!(manifest(&bytes), Some(m));
    assert_eq!(manifest(b"not a drawing"), None);
    assert_eq!(thumbnail(&bytes).as_deref(), Some(&png[..]));
    assert_eq!(thumbnail(&model::write(&d, None).unwrap()), None, "written without one");
    // With the index gone the preview is still found, by walking.
    assert_eq!(thumbnail(&bytes[..bytes.len() - 2]).as_deref(), Some(&png[..]));
    assert_eq!(thumbnail(b"CADDY\x1a\r\n"), None);
    // Whatever the name, the content says it is a .cdy file.
    assert_eq!(crate::read(&bytes, "renamed.dxf").unwrap(), d);
    assert!(crate::write_with(&d, "a.cdy", &crate::SaveOptions { binary: true, ..Default::default() }).is_err());
    // A job's checkpoint (`.ckpt`): the same drawing, without the preview.
    let ckpt = crate::write(&d, "job.ckpt").unwrap();
    assert!(is_cdy(&ckpt));
    assert_eq!(read_cdy(&ckpt).unwrap(), d);
    assert_eq!(thumbnail(&ckpt), None);
}

#[test]
fn many_objects_span_chunks_in_order_and_output_is_deterministic() {
    let mut d = Drawing::new_metric();
    for i in 0..(ENTITY_CHUNK * 2 + 7) {
        let x = i as f64;
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x, 1.0, 0.0) })).unwrap();
    }
    let a = model::write(&d, None).unwrap();
    assert_eq!(a, model::write(&d.clone(), None).unwrap(), "same drawing, same bytes");
    let (list, _) = container::chunks(&a).unwrap();
    let ents = list.iter().filter(|r| matches!(r, container::Read::Ok(c) if &c.tag == b"ENTS")).count();
    assert_eq!(ents, 3);
    assert_eq!(cycle(&d).0, d);
}

/// The byte offset of the first chunk tagged `tag`.
fn offset_of(bytes: &[u8], tag: &[u8; 4]) -> usize {
    let mut at = HEADER_LEN;
    loop {
        if bytes.get(at..at + 4) == Some(&tag[..]) {
            return at;
        }
        let len = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap()) as usize;
        at += CHUNK_HEADER_LEN + len;
    }
}

#[test]
fn a_damaged_part_is_left_out_and_the_rest_opens() {
    let d = every_kind();
    let mut bytes = model::write(&d, None).unwrap();
    let at = offset_of(&bytes, b"ENTS");
    bytes[at + CHUNK_HEADER_LEN + 3] ^= 0x55;
    let (back, rep) = model::read(&bytes).unwrap();
    assert!(rep.notes.iter().any(|n| n.contains("ENTS")), "{:?}", rep.notes);
    // Damage at its very start: nothing before it to recover.
    assert!(back.model.is_empty());
    assert_eq!(back.layers, d.layers);
    assert_eq!(back.blocks, d.blocks);
    assert_eq!(back.layouts, d.layouts);
    // Through the public reader the notes reach the drawing.
    assert!(read_cdy(&bytes).unwrap().read_notes.iter().any(|n| n.contains("left out")));
    // With the index gone too, the parts are found by walking.
    let n = bytes.len();
    bytes.truncate(n - 1);
    let (back, rep) = model::read(&bytes).unwrap();
    assert!(rep.notes.iter().any(|n| n.contains("index")));
    assert_eq!(back.layers, d.layers);
}

#[test]
fn objects_before_damage_in_a_part_are_recovered_exactly() {
    let d = every_kind();
    let bytes = model::write(&d, None).unwrap();
    let at = offset_of(&bytes, b"ENTS");
    let len = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap()) as usize;
    let originals: Vec<_> = d.model.iter().map(|e| e.kind.clone()).collect();
    let mut best = 0;
    // Damage at several places in the part: what comes back is the objects before it, unchanged.
    for frac in [0.1, 0.3, 0.5, 0.7, 0.9, 0.98] {
        let mut b = bytes.clone();
        let spot = at + CHUNK_HEADER_LEN + ((len as f64 * frac) as usize).min(len - 1);
        for x in &mut b[spot..(spot + 4).min(at + CHUNK_HEADER_LEN + len)] {
            *x ^= 0x5a;
        }
        let (back, rep) = model::read(&b).unwrap();
        // Damage in the part's key table (its start) leaves nothing to salvage.
        assert!(rep.notes.iter().any(|n| n.contains("model space part was damaged") || n.contains("ENTS part was left out")), "{:?}", rep.notes);
        let got: Vec<_> = back.model.iter().map(|e| e.kind.clone()).collect();
        assert!(got.len() < originals.len());
        assert_eq!(got[..], originals[..got.len()], "a recovered object changed (damage at {frac})");
        assert_eq!(back.layers, d.layers);
        best = best.max(got.len());
    }
    // Late damage keeps most of them (it lost every object before).
    assert!(best * 2 > originals.len(), "only {best} of {} recovered", originals.len());
}

#[test]
fn unknown_parts_are_skipped_and_newer_known_parts_refused() {
    let d = every_kind();
    // A file with a part a later version might add.
    let mut w = Writer::new();
    w.chunk(*b"ZZZZ", 7, b"from the future", true);
    let tail = model::write(&d, None).unwrap();
    let mut with_future = Vec::new();
    let mut head = w.finish();
    head.truncate(head.len() - container::TRAILER_LEN);
    // Keep only the header and the ZZZZ chunk, then the drawing's chunks (walked: no index).
    let zzzz_end = offset_of(&head, b"INDX");
    with_future.extend_from_slice(&head[..zzzz_end]);
    with_future.extend_from_slice(&tail[HEADER_LEN..offset_of(&tail, b"INDX")]);
    let (back, rep) = model::read(&with_future).unwrap();
    assert_eq!(back, d, "{:?}", rep.notes);
    // A known part at a newer schema version.
    let mut newer = model::write(&d, None).unwrap();
    let at = offset_of(&newer, b"ENTS");
    newer[at + 4] = 3;
    let err = model::read(&newer).unwrap_err();
    assert!(err.contains("newer CADaddy"), "{err}");
}

#[test]
fn hostile_files_never_panic() {
    let d = every_kind();
    let bytes = model::write(&d, None).unwrap();
    // Every prefix.
    for n in (0..bytes.len()).step_by(7) {
        let _ = model::read(&bytes[..n]);
    }
    // Byte flips across the file (lengths, counts, CRCs, payloads).
    let mut seed = 0x9E37_79B9u32;
    for _ in 0..3000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let mut b = bytes.clone();
        let i = seed as usize % b.len();
        b[i] = b[i].wrapping_add((seed >> 24) as u8 | 1);
        let _ = model::read(&b);
    }
    // Valid chunks with hostile payloads: deep nesting, huge counts, wrong shapes.
    let deep: Vec<tokens::Tok> = std::iter::repeat_n(tokens::Tok::List(1), 100_000).chain([tokens::Tok::Null]).collect();
    let keys: Vec<String> = Vec::new();
    for payload in [
        postcard::to_allocvec(&(&keys, &deep)).unwrap(),
        postcard::to_allocvec(&(&keys, vec![tokens::Tok::List(u32::MAX)])).unwrap(),
        postcard::to_allocvec(&(&keys, vec![tokens::Tok::Record(1), tokens::Tok::Key(7), tokens::Tok::Null])).unwrap(),
        tokens::encode(&serde_json::json!({"layers": 5})),
        tokens::encode(&serde_json::json!([1, 2, 3])),
        vec![0xFF; 64],
    ] {
        for tag in [*b"HEAD", *b"TABL", *b"BLKS", *b"ENTS", *b"LAYO", *b"FRGN", *b"MANI"] {
            let mut w = Writer::new();
            w.chunk(tag, 1, &payload, true);
            let (_, rep) = model::read(&w.finish()).unwrap();
            assert!(tag == *b"MANI" || !rep.notes.is_empty());
        }
    }
}

#[test]
fn kept_file_data_roundtrips_through_its_mirror() {
    let d = every_kind();
    let f: &Foreign = &d.foreign;
    assert!(!f.objects.is_empty() || !f.entities.is_empty() || !f.classes.is_empty());
    assert_eq!(&model::foreign_from(model::foreign_v1(f)), f);
    let (cycled, _) = cycle(&d);
    assert!(cycled.foreign == d.foreign);
}

/// A file written by the first .cdy writer, kept so later versions prove they still read it.
const V1_SAMPLE: &[u8] = include_bytes!("v1_sample.cdy");

fn v1_drawing() -> Drawing {
    let mut d = Drawing::new_metric();
    d.layers.push(Layer { name: "Notes".into(), ..Layer::default() });
    let c = Common { layer: "Notes".into(), ..Common::default() };
    d.add(&Space::Model, c.clone(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(100.0, 50.0, 0.0) })).unwrap();
    d.add(&Space::Model, c.clone(), EntityKind::Circle(Circle { center: Vec3::new(30.0, 20.0, 0.0), radius: 12.5 })).unwrap();
    d.add(&Space::Model, c, EntityKind::Arc(cadaddy_doc::Arc { center: Vec3::ZERO, radius: 10.0, start: 0.0, end: 1.5 })).unwrap();
    d
}

#[test]
fn the_frozen_v1_sample_still_reads() {
    let (d, rep) = model::read(V1_SAMPLE).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    let want = v1_drawing();
    assert_eq!(d.layers, want.layers);
    let got: Vec<&EntityKind> = d.model.iter().map(|e| &e.kind).collect();
    let exp: Vec<&EntityKind> = want.model.iter().map(|e| &e.kind).collect();
    assert_eq!(got, exp);
    assert_eq!(rep.manifest.unwrap()["format"], 1);
}

/// Writes the frozen sample (run once, by hand, when the v1 writer was finished).
#[test]
#[ignore]
fn write_v1_sample() {
    let bytes = model::write(&v1_drawing(), None).unwrap();
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/cdy/v1_sample.cdy"), bytes).unwrap();
}

/// Sizes and times next to DXF and DWG (printed with `--nocapture`); .cdy must be the smallest.
#[test]
fn size_and_speed_against_dxf_and_dwg() {
    let mut d = every_kind();
    for i in 0..20_000 {
        let x = f64::from(i) * 0.37;
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, x.sin(), 0.0), b: Vec3::new(x + 1.0, x.cos(), 0.0) }))
            .unwrap();
    }
    let t = std::time::Instant::now();
    let cdy = model::write(&d, None).unwrap();
    let cdy_w = t.elapsed();
    let t = std::time::Instant::now();
    let _ = model::read(&cdy).unwrap();
    let cdy_r = t.elapsed();
    let t = std::time::Instant::now();
    let dxf = crate::write(&d, "x.dxf").unwrap();
    let dxf_w = t.elapsed();
    let t = std::time::Instant::now();
    let _ = crate::read(&dxf, "x.dxf").unwrap();
    let dxf_r = t.elapsed();
    let dwg = crate::write(&d, "x.dwg").map(|b| b.len()).unwrap_or(0);
    println!("cdy {} B (write {cdy_w:?}, read {cdy_r:?}); dxf {} B (write {dxf_w:?}, read {dxf_r:?}); dwg {dwg} B", cdy.len(), dxf.len());
    assert!(cdy.len() < dxf.len());
}

/// Generated drawings (seeded, so failures repeat): random kinds, coordinates across magnitudes,
/// text with any characters, layers, blocks and inserts; each must come back exactly.
#[test]
fn generated_drawings_roundtrip_exactly() {
    let seed = std::cell::Cell::new(0x2545_F491_4F6C_DD1Du64);
    let next = || {
        let mut s = seed.get();
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        seed.set(s);
        s
    };
    for round in 0..40 {
        let mut d = if round % 2 == 0 { Drawing::new_imperial() } else { Drawing::new_metric() };
        let f = || {
            let r = next();
            let mag = 10f64.powi((r % 13) as i32 - 6);
            (((r >> 8) as f64 / (1u64 << 56) as f64) - 0.5) * mag
        };
        for l in 0..(round % 5) {
            d.layers.push(Layer { name: format!("L{l}-ü"), ..Layer::default() });
        }
        let mut block = Block::new("B");
        for _ in 0..(round % 4) {
            block.entities.push(Entity::new(Handle(0), EntityKind::Line(Line { a: Vec3::new(f(), f(), 0.0), b: Vec3::new(f(), f(), f()) })));
        }
        d.blocks.insert("B".into(), std::sync::Arc::new(block));
        for i in 0..(round * 7) {
            let kind = match next() % 6 {
                0 => EntityKind::Line(Line { a: Vec3::new(f(), f(), f()), b: Vec3::new(f(), f(), f()) }),
                1 => EntityKind::Circle(Circle { center: Vec3::new(f(), f(), 0.0), radius: f().abs() + 1e-6 }),
                2 => EntityKind::Arc(cadaddy_doc::Arc { center: Vec3::new(f(), f(), 0.0), radius: f().abs() + 1e-6, start: f(), end: f() }),
                3 => EntityKind::Point(Point { p: Vec3::new(f(), f(), f()), angle: f() }),
                4 => EntityKind::Insert(Insert { block: "B".into(), insert: Vec3::new(f(), f(), 0.0), ..first_insert() }),
                _ => {
                    let mut t = first(&every_kind(), |k| if let EntityKind::Text(t) = k { Some(t.clone()) } else { None });
                    t.value = (0..(next() % 12)).filter_map(|_| char::from_u32((next() % 0x2FFF) as u32)).collect();
                    t.rotation = f();
                    EntityKind::Text(t)
                }
            };
            let layer = format!("L{}-ü", i % 3);
            let layer = if d.layers.iter().any(|l| l.name == layer) { layer } else { "0".into() };
            d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind).unwrap();
        }
        let (back, notes) = cycle(&d);
        assert!(notes.is_empty(), "round {round}: {notes:?}");
        assert_eq!(back, d, "round {round}");
    }
}

fn first_insert() -> Insert {
    first(&every_kind(), |k| if let EntityKind::Insert(i) = k { Some(i.clone()) } else { None })
}

// ---- Incremental saves (Q99) ----

/// The file after storing `out` over `file`.
fn stored(file: &[u8], out: &Output) -> Vec<u8> {
    match out {
        Output::Full(b) => b.clone(),
        Output::Append { from, bytes, .. } => {
            assert_eq!(*from as usize, file.len(), "appended to the file as it is");
            [file, bytes.as_slice()].concat()
        }
    }
}

fn lines(n: usize) -> Drawing {
    let mut d = Drawing::new_metric();
    for i in 0..n {
        let x = i as f64;
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(x, 1.0, 0.0) })).unwrap();
    }
    d
}

fn no_thumb() -> Option<Vec<u8>> {
    None
}

#[test]
fn an_edit_appends_only_its_chunk_and_reads_back_exactly() {
    let mut d = lines(5000);
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    assert!(matches!(out, Output::Full(_)));
    let file = stored(&[], &out);
    // Nothing changed: only a new index and trailer (and nothing else) are appended.
    let (out, state) = save(&d, Some(&state), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < 400, "{} bytes appended for no change", bytes.len());
    let file = stored(&file, &out);
    // One object edited: its chunk (of 1024) is appended.
    let h = d.model.iter().nth(2500).map(|e| e.handle).unwrap();
    d.model.modify(h, |e| e.common.layer = "Edited".into());
    let (out, state) = save(&d, Some(&state), &no_thumb).unwrap();
    let Output::Append { bytes, index_at, .. } = &out else { panic!("expected an append") };
    assert!(*index_at > 0 && bytes.len() < file.len() / 3, "{} of {}", bytes.len(), file.len());
    let file = stored(&file, &out);
    let (back, rep) = model::read(&file).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, d);
    assert_eq!(state.len as usize, file.len());
}

/// Q6635: a compressed chunk keeps its stored size, not the room the compressor started with
/// (half the raw size): a full save holds its compressed chunks until they are written.
#[test]
fn a_compressed_chunk_holds_only_its_stored_bytes() {
    let raw: Vec<u8> = (0..400_000u32).flat_map(|i| (i % 97).to_le_bytes()).collect();
    let p = super::container::pack(&raw, true);
    assert!(p.deflated);
    assert!(p.stored.len() < raw.len() / 20, "{} of {}", p.stored.len(), raw.len());
    assert!(p.stored.capacity() < raw.len() / 10, "{} bytes held for {} stored", p.stored.capacity(), p.stored.len());
}

/// Q6635: object chunks are encoded a window at a time as the writer reaches them. A drawing of
/// many windows saves whole and reads back exactly; edits scattered among unchanged chunks (fresh
/// chunks between reused ones, more than a window of them) append and read back exactly.
#[test]
fn many_windows_of_chunks_save_whole_and_appended_exactly() {
    let mut d = lines(60 * 1024 + 17);
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let file = stored(&[], &out);
    let (back, rep) = model::read(&file).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, d);
    // An object edited in every third chunk.
    let handles: Vec<_> = d.model.iter().map(|e| e.handle).step_by(3 * 1024 + 5).collect();
    assert!(handles.len() > 16);
    for h in handles {
        d.model.modify(h, |e| e.common.layer = "Edited".into());
    }
    let (out, state) = save(&d, Some(&state), &no_thumb).unwrap();
    assert!(matches!(out, Output::Append { .. }));
    let file = stored(&file, &out);
    let (back, rep) = model::read(&file).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, d);
    assert_eq!(state.len as usize, file.len());
    // The same drawing written whole in one go is the same bytes as written from scratch again.
    let (a, _) = super::save::write_full(&d, None).unwrap();
    let (b, _) = super::save::write_full(&d, None).unwrap();
    assert!(a == b);
}

/// fix-job-checkpoint-full-rewrite (Q6576): a job's checkpoint is appended to; one the machine
/// stopped appending to still gives the state of the save before it without reading the drawing.
#[test]
fn the_agent_state_of_a_save_cut_short_is_the_one_before_it() {
    let mut d = lines(5000);
    d.agent = Some(r#"{"guided_job":{"id":"first"}}"#.to_string()).into();
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let file = stored(&[], &out);
    d.agent = Some(r#"{"guided_job":{"id":"second"}}"#.to_string()).into();
    for i in 0..3000 {
        let x = i as f64;
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(x, 5.0, 0.0), b: Vec3::new(x, 6.0, 0.0) })).unwrap();
    }
    let (out, _) = save(&d, Some(&state), &no_thumb).unwrap();
    assert!(matches!(out, Output::Append { .. }));
    let whole = stored(&file, &out);
    assert_eq!(agent(&whole), Ok(Some(r#"{"guided_job":{"id":"second"}}"#.to_string())));
    for cut in [file.len() + 1, (file.len() + whole.len()) / 2, whole.len() - 1] {
        let part = whole.get(..cut).unwrap();
        assert_eq!(agent(part), Ok(Some(r#"{"guided_job":{"id":"first"}}"#.to_string())), "cut at {cut} of {}", whole.len());
    }
}

#[test]
fn a_file_read_back_saves_incrementally() {
    let d = every_kind();
    let (out, _) = save(&d, None, &|| Some(b"\x89PNG fake".to_vec())).unwrap();
    let file = stored(&[], &out);
    let (mut opened, _) = model::read(&file).unwrap();
    let state = seed(&opened, &file).expect("a file this writer wrote matches the drawing read from it");
    opened.layers.push(Layer { name: "Added".into(), ..Layer::default() });
    let h = opened.model.iter().next().map(|e| e.handle).unwrap();
    opened.model.modify(h, |e| e.common.layer = "Added".into());
    let (out, _) = save(&opened, Some(&state), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < file.len());
    let file2 = stored(&file, &out);
    let (back, rep) = read_cdy_report(&file2).unwrap();
    assert_eq!(back, opened);
    assert_eq!(rep.thumbnail.as_deref(), Some(&b"\x89PNG fake"[..]), "an appended save keeps the preview");
    // A file a different writer laid out (or damaged) isn't matched: the next save is full.
    assert!(seed(&opened, &file[..file.len() - 1]).is_none());
    assert!(seed(&lines(3), &file).is_none());
}

#[test]
fn waste_past_the_limit_compacts_the_file() {
    let mut d = lines(3000);
    let (out, mut state) = save(&d, None, &no_thumb).unwrap();
    let mut file = stored(&[], &out);
    let h = d.model.iter().next().map(|e| e.handle).unwrap();
    let mut appends = 0;
    for i in 0..20 {
        d.model.modify(h, |e| e.common.layer = format!("L{i}").into());
        let (out, s) = save(&d, Some(&state), &no_thumb).unwrap();
        state = s;
        match &out {
            Output::Append { .. } => appends += 1,
            Output::Full(_) => {
                assert!(appends > 0, "appends first");
                file = stored(&file, &out);
                let (back, _) = model::read(&file).unwrap();
                assert_eq!(back, d);
                return;
            }
        }
        file = stored(&file, &out);
        let waste = file.len() as f64 - state.len as f64;
        assert!(waste.abs() < 1.0);
    }
    panic!("never compacted after {appends} appends");
}

#[test]
fn a_save_cut_short_anywhere_leaves_the_previous_save() {
    let mut d = lines(1500);
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let old = stored(&[], &out);
    let before = d.clone();
    let h = d.model.iter().last().map(|e| e.handle).unwrap();
    d.model.modify(h, |e| e.common.layer = "New".into());
    d.layers.push(Layer { name: "New".into(), ..Layer::default() });
    let (out, _) = save(&d, Some(&state), &no_thumb).unwrap();
    let Output::Append { index_at, .. } = &out else { panic!("expected an append") };
    let new = stored(&old, &out);
    // Until the new index is complete the file reads as the previous save; once it is (only the
    // trailer short), as the new one.
    let index_end = new.len() - container::TRAILER_LEN;
    for cut in old.len()..new.len() {
        let (back, _) = model::read(&new[..cut]).unwrap_or_else(|e| panic!("cut at {cut}: {e}"));
        let want = if cut < index_end { &before } else { &d };
        assert_eq!(&back, want, "cut at {cut} of {} (index from {})", new.len(), old.len() + index_at);
    }
    assert_eq!(model::read(&new).unwrap().0, d);
}

#[test]
fn parts_from_a_newer_version_survive_an_incremental_save() {
    let d = lines(10);
    let (out, _) = save(&d, None, &no_thumb).unwrap();
    let Output::Full(file) = out else { panic!() };
    let (opened, _) = model::read(&file).unwrap();
    // The file as a newer CADaddy might leave it: one more chunk, of a type this one doesn't know.
    let combined = {
        let mut w = Writer::append(file.len() as u64);
        w.chunk(*b"ZZZZ", 3, b"future data", false);
        for e in container::index(&file).unwrap() {
            w.reuse(&e);
        }
        [file.clone(), w.finish()].concat()
    };
    let state = seed(&opened, &combined).expect("a part this version doesn't know doesn't stop the match");
    let mut edited = opened.clone();
    edited.layers.push(Layer { name: "X".into(), ..Layer::default() });
    let (out, _) = save(&edited, Some(&state), &no_thumb).unwrap();
    let after = stored(&combined, &out);
    let tags: Vec<[u8; 4]> = container::index(&after).unwrap().iter().map(|e| e.tag).collect();
    assert!(tags.contains(b"ZZZZ"), "{tags:?}");
    assert_eq!(model::read(&after).unwrap().0, edited);
}

/// 190k objects: the full save, then a save after one edit (printed with `--nocapture`).
#[test]
fn saving_a_large_drawing_after_a_small_edit_is_fast() {
    let mut d = lines(190_000);
    let t = std::time::Instant::now();
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let full = t.elapsed();
    let file = stored(&[], &out);
    let h = d.model.iter().nth(100_000).map(|e| e.handle).unwrap();
    d.model.modify(h, |e| e.common.layer = "Edited".into());
    let t = std::time::Instant::now();
    let (out, _) = save(&d, Some(&state), &no_thumb).unwrap();
    let small = t.elapsed();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    println!("190k objects: full save {full:?} ({} B); after one edit {small:?} ({} B appended)", file.len(), bytes.len());
    // What makes it fast: one edit writes a sliver of the file, not all of it. The times only
    // sanity-check: the full save packs its chunks on all cores and this one runs on one, so with
    // the whole test suite running at once the gap between them swings from about 15× to 5×.
    assert!(bytes.len() * 10 < file.len(), "{} B of {} B", bytes.len(), file.len());
    assert!(small < full, "{small:?} vs {full:?}");
    assert_eq!(model::read(&stored(&file, &out)).unwrap().0, d);
}

/// Damage to a chunk's own header (its tag and length) still finds it through the index and
/// salvages it; the note names it, not the damaged bytes (UI review 0.7.7d: the part after a
/// damaged boundary was lost, and a note printed "a ���� part").
#[test]
fn a_damaged_chunk_header_is_salvaged_through_the_index() {
    let d = every_kind();
    let mut bytes = model::write(&d, None).unwrap();
    let at = offset_of(&bytes, b"ENTS");
    for x in &mut bytes[at..at + 12] {
        *x ^= 0xa5;
    }
    let (back, rep) = model::read(&bytes).unwrap();
    assert!(rep.notes.iter().all(|n| n.is_ascii()), "{:?}", rep.notes);
    assert!(!back.model.is_empty(), "the objects were lost: {:?}", rep.notes);
    let originals: Vec<_> = d.model.iter().map(|e| e.kind.clone()).collect();
    let got: Vec<_> = back.model.iter().map(|e| e.kind.clone()).collect();
    assert_eq!(got[..], originals[..got.len()]);
    assert_eq!(back.layers, d.layers);
    assert_eq!(back.layouts, d.layouts);
}

/// Materials and their assignments, layer filters and field values come back from a .cdy file
/// (tester 0.7.7e: reopened, it had no materials).
#[test]
fn materials_filters_and_field_values_round_trip() {
    let mut d = every_kind();
    let mut m = cadaddy_doc::material::recipe("concrete").unwrap().material(0.0254);
    m.name = "MyMat".into();
    d.materials.push(m);
    if let Some(l) = d.layers.first_mut() {
        l.material = Some("MyMat".into());
    }
    let h = d.model.iter().next().unwrap().handle;
    d.field_values.insert(h, vec!["2026-10-18".into()]);
    let bytes = model::write(&d, None).unwrap();
    let (back, rep) = model::read(&bytes).unwrap();
    assert_eq!(back.materials, d.materials, "{:?}", rep.notes);
    assert_eq!(back.layers, d.layers);
    assert_eq!(back.layer_filters, d.layer_filters);
    assert_eq!(back.field_values, d.field_values);
}

/// The sun and render exposure come back from a .cdy file (tester 0.7.7g: SUNPROPERTIES and
/// RENDEREXPOSURE reopened as defaults; .dxf and .dwg kept them).
#[test]
fn sun_and_exposure_round_trip() {
    let mut d = every_kind();
    d.sun.year = 2026;
    d.sun.month = 6;
    d.sun.day = 21;
    d.sun.latitude = 40.0;
    d.sun.longitude = -99.0;
    d.sun.exposure = 1.5;
    // The Realistic style's look (VISUALSTYLES) travels with the sun.
    d.sun.look = cadaddy_doc::lighting::Look {
        ambient_occlusion: 1.5,
        ao_radius: 250.0,
        soft_shadows: 3.0,
        tone_map: cadaddy_doc::lighting::ToneMap::Reinhard,
    };
    let bytes = model::write(&d, None).unwrap();
    let (back, rep) = model::read(&bytes).unwrap();
    assert_eq!(back.sun, d.sun, "{:?}", rep.notes);
}

// ---- The 3D model (Q100) ----

/// A box of `n` × `n` × 1 vertices a side: a mesh large enough for binary buffers.
fn grid_mesh(n: u32, z: f64) -> Mesh {
    let mut vertices = Vec::new();
    for j in 0..n {
        for i in 0..n {
            vertices.push(Vec3::new(f64::from(i) * 12.0, f64::from(j) * 12.0, z + f64::from(i % 3) * 0.125));
        }
    }
    let mut faces = Vec::new();
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = j * n + i;
            // Quads and triangles mixed; every 5th face with a hidden edge.
            let v = if (i + j).is_multiple_of(2) { vec![a, a + 1, a + n + 1, a + n] } else { vec![a, a + 1, a + n] };
            faces.push(MeshFace { v, hidden: if a.is_multiple_of(5) { 0b10 } else { 0 } });
        }
    }
    Mesh { vertices, faces, kind: MeshKind::default() }
}

/// A walkthrough model: meshes (one too small for buffers), a solid, a material with an image
/// texture embedded, a baked lightmap, the building spec and camera tours.
fn walkthrough() -> Drawing {
    let mut d = Drawing::new_imperial();
    let m = Space::Model;
    let wall = Common { layer: "A-WALL".into(), ..Common::default() };
    d.add(&m, wall.clone(), EntityKind::Mesh(grid_mesh(40, 0.0))).unwrap();
    d.add(&m, wall, EntityKind::Mesh(grid_mesh(3, 96.0))).unwrap();
    d.add(&m, Common::default(), EntityKind::Line(Line { a: Vec3::ZERO, b: Vec3::new(10.0, 0.0, 0.0) })).unwrap();
    d.add(&m, Common::default(), EntityKind::Mesh(grid_mesh(25, 120.0))).unwrap();
    let solid = Solid3d { shape: SolidShape::Box { length: 24.0, width: 24.0, height: 30.0 }, xf: Default::default() };
    d.add(&m, Common::default(), EntityKind::Solid3d(Box::new(solid))).unwrap();
    let mut mat = cadaddy_doc::material::recipe("oak").unwrap().material(0.0254);
    mat.name = "Floor".into();
    mat.color_map = Some(cadaddy_doc::material::Texture::File("textures/floor.png".into()));
    d.materials.push(mat);
    d.embedded.insert(format!("{TEXTURE_PREFIX}textures/floor.png"), std::sync::Arc::new(b"\x89PNG floor pixels".to_vec()));
    d.embedded.insert("lightmap.png".into(), std::sync::Arc::new((0..=255u8).cycle().take(70_000).collect()));
    d.embedded.insert("lightmap.json".into(), std::sync::Arc::new(br#"{"version":1,"width":4,"height":4}"#.to_vec()));
    d.building_spec = Some(r#"{"levels":[{"name":"L1","elevation_ft":0,"height_ft":10}]}"#.into()).into();
    d.tours = Some(r#"[{"name":"Lobby","stops":[{"at":[0,0,66],"yaw":0}]}]"#.into()).into();
    d
}

#[test]
fn a_walkthrough_model_round_trips_with_everything() {
    let d = walkthrough();
    let bytes = model::write(&d, None).unwrap();
    let (back, rep) = model::read(&bytes).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, d);
    assert_eq!(back.embedded_texture("textures/floor.png").map(|b| b.as_slice()), Some(&b"\x89PNG floor pixels"[..]));
    // The meshes went as binary buffers: the model space chunk is v2, and its tokens hold no
    // coordinates of the large meshes.
    let at = offset_of(&bytes, b"ENTS");
    assert_eq!(u16::from_le_bytes([bytes[at + 4], bytes[at + 5]]), 2);
    let ents = container::find(&bytes, b"ENTS").unwrap();
    let toks_len = u64::from_le_bytes(ents.data[ents.data.len() - 8..].try_into().unwrap()) as usize;
    assert!(toks_len < 4000, "{toks_len} bytes of tokens");
    // The manifest says what the file carries.
    let man = manifest(&bytes).unwrap();
    assert_eq!((man["buildingSpec"].clone(), man["tours"].clone()), (serde_json::json!(true), serde_json::json!(true)));
    assert_eq!(man["embedded"], serde_json::json!(["lightmap.json", "lightmap.png", "texture:textures/floor.png"]));
    // Through the public API too.
    assert_eq!(read_cdy(&write_cdy(&d).unwrap()).unwrap().embedded, d.embedded);
    // A drawing without large meshes keeps writing v1 chunks (older CADaddy reads it).
    let plain = model::write(&lines(10), None).unwrap();
    assert_eq!(plain[offset_of(&plain, b"ENTS") + 4], 1);
}

#[test]
fn walkthrough_parts_save_incrementally() {
    let mut d = walkthrough();
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let file = stored(&[], &out);
    // Read back and seeded: nothing changed appends only an index.
    let (mut opened, _) = model::read(&file).unwrap();
    let state2 = seed(&opened, &file).expect("seeded");
    let (out, _) = save(&opened, Some(&state2), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < 600, "{} bytes appended for no change", bytes.len());
    // A new tour and a re-baked lightmap: only those parts are appended, not the meshes.
    opened.tours = Some("[]".into()).into();
    opened.embedded.insert("lightmap.json".into(), std::sync::Arc::new(b"{}".to_vec()));
    let (out, _) = save(&opened, Some(&state2), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < 1200, "{} bytes appended", bytes.len());
    let (back, rep) = model::read(&stored(&file, &out)).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, opened);
    // The same in the session that wrote it.
    d.building_spec = None.into();
    let (out, _) = save(&d, Some(&state), &no_thumb).unwrap();
    let back = model::read(&stored(&file, &out)).unwrap().0;
    assert_eq!((back.building_spec.into_inner(), back.embedded.len()), (None, 3));
}

/// The model space objects as the reader before Q6399 built them: the whole chunk decoded into a
/// value tree, then each object from its part of it.
fn via_value_tree(data: &[u8], version: u16) -> Option<(Vec<Entity>, Vec<String>)> {
    let (list, mut meshes) = if version == 2 { super::meshbuf::decode(data)? } else { (super::tokens::decode(data)?, Default::default()) };
    let serde_json::Value::Array(list) = list else { return None };
    let mut notes = Vec::new();
    let mut items = Vec::new();
    for (i, item) in list.into_iter().enumerate() {
        match serde_json::from_value::<Entity>(item) {
            Ok(mut e) => {
                if let Some(m) = meshes.remove(&i) {
                    super::meshbuf::fill(&mut e, m);
                }
                items.push(e);
            }
            Err(e) => notes.push(format!("an object couldn't be read ({e})")),
        }
    }
    Some((items, notes))
}

/// Objects are built straight from their tokens (Q6399): every kind, with binary meshes or
/// without, reads exactly as it did through a value tree; an object that doesn't read is noted
/// and the ones after it still read; a damaged part is refused whole, as before.
#[test]
fn objects_built_from_tokens_match_the_value_tree_reader() {
    let m = model::Meter::default();
    for d in [every_kind(), walkthrough()] {
        let bytes = model::write(&d, None).unwrap();
        let ents = container::find(&bytes, b"ENTS").unwrap();
        let streamed = model::entity_list(&ents.data, ents.version, &m).unwrap();
        let before = via_value_tree(&ents.data, ents.version).unwrap();
        assert!(streamed.1.is_empty(), "{:?}", streamed.1);
        assert_eq!(streamed, before);
        assert_eq!(streamed.0.len(), d.model.len());
    }
    // A chunk whose second object is of a kind this version doesn't know, and whose fourth has a
    // field of the wrong type.
    let good = |x: f64| {
        serde_json::to_value(Entity::new(Handle(1), EntityKind::Line(Line { a: Vec3::new(x, 0.0, 0.0), b: Vec3::new(1.0, 1.0, 0.0) }))).unwrap()
    };
    let mut wrong = good(3.0);
    wrong["kind"]["a"]["x"] = serde_json::json!("three");
    let mut unknown = good(1.0);
    unknown["kind"]["type"] = serde_json::json!("hologram");
    let data = super::tokens::encode(&serde_json::Value::Array(vec![good(0.0), unknown, good(2.0), wrong, good(4.0)]));
    let (items, notes) = model::entity_list(&data, 1, &m).unwrap();
    assert_eq!(items.iter().map(|e| if let EntityKind::Line(l) = &e.kind { l.a.x } else { -1.0 }).collect::<Vec<_>>(), vec![0.0, 2.0, 4.0]);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().all(|n| n.starts_with("an object couldn't be read (")), "{notes:?}");
    assert_eq!((items, notes.len()), via_value_tree(&data, 1).map(|(i, n)| (i, n.len())).unwrap());
    // Damaged tokens: the whole part is refused, as the value tree refused it, at every cut.
    for cut in 0..data.len() {
        let part = &data[..cut];
        assert_eq!(model::entity_list(part, 1, &m).is_none(), via_value_tree(part, 1).is_none(), "cut at {cut}");
    }
}

#[test]
fn damaged_mesh_buffers_never_panic() {
    let d = walkthrough();
    let bytes = model::write(&d, None).unwrap();
    let ents = container::find(&bytes, b"ENTS").unwrap().data;
    // Every truncation and a sweep of flipped bytes of the v2 payload.
    for cut in (0..ents.len()).step_by(97) {
        let _ = super::meshbuf::decode(&ents[..cut]);
    }
    for at in (0..ents.len()).step_by(13) {
        let mut bad = ents.clone();
        bad[at] ^= 0xff;
        if let Some((_, meshes)) = super::meshbuf::decode(&bad) {
            assert!(meshes.len() <= 3);
        }
    }
    // Huge declared counts are refused before allocating.
    let mut huge = ents.clone();
    let toks_len = u64::from_le_bytes(ents[ents.len() - 8..].try_into().unwrap()) as usize;
    huge[toks_len + 4..toks_len + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(super::meshbuf::decode(&huge).is_none());
    // A damaged model space chunk in a file: the file still opens, the damage noted.
    let mut file = bytes.clone();
    let at = offset_of(&file, b"ENTS") + CHUNK_HEADER_LEN + 40;
    file[at] ^= 0x5a;
    let (back, rep) = model::read(&file).unwrap();
    assert!(!rep.notes.is_empty());
    assert!(back.model.iter().all(|e| !matches!(&e.kind, EntityKind::Mesh(m) if m.vertices.is_empty())), "no empty meshes left in");
    assert_eq!(back.building_spec, d.building_spec);
    // An embedded file whose name length runs past its chunk.
    assert!(model::embedded_from(&[255, 255, 255, 255, b'a']).is_none());
    assert_eq!(model::embedded_from(&model::embedded("a.png", b"xy")), Some(("a.png".to_string(), &b"xy"[..])));
}

/// Opening a large walkthrough model: binary buffers against the v1 tokens (`--nocapture`
/// prints the numbers).
#[test]
fn binary_meshes_open_faster_than_tokens() {
    let mut d = Drawing::new_imperial();
    for k in 0..8 {
        d.add(&Space::Model, Common::default(), EntityKind::Mesh(grid_mesh(250, f64::from(k) * 120.0))).unwrap();
    }
    let verts: usize = d.model.iter().map(|e| if let EntityKind::Mesh(m) = &e.kind { m.vertices.len() } else { 0 }).sum();
    let items: Vec<std::sync::Arc<Entity>> = d.model.iter().cloned().collect();
    let t = std::time::Instant::now();
    let (v, bin) = super::meshbuf::encode(&items).unwrap();
    let enc_bin = t.elapsed();
    assert_eq!(v, 2);
    let t = std::time::Instant::now();
    let tok = super::tokens::encode(&serde_json::Value::Array(items.iter().map(|e| serde_json::to_value(e.as_ref()).unwrap()).collect()));
    let enc_tok = t.elapsed();
    let t = std::time::Instant::now();
    let (list, meshes) = super::meshbuf::decode(&bin).unwrap();
    let mut got: Vec<Entity> = serde_json::from_value(list).unwrap();
    for (i, m) in meshes {
        super::meshbuf::fill(&mut got[i], m);
    }
    let dec_bin = t.elapsed();
    let t = std::time::Instant::now();
    let back: Vec<Entity> = serde_json::from_value(super::tokens::decode(&tok).unwrap()).unwrap();
    let dec_tok = t.elapsed();
    assert_eq!(got, back);
    eprintln!(
        "{verts} vertices: binary {} KB, write {enc_bin:?}, read {dec_bin:?}; tokens {} KB, write {enc_tok:?}, read {dec_tok:?}",
        bin.len() / 1024,
        tok.len() / 1024
    );
    assert!(bin.len() < tok.len(), "binary is smaller");
}

/// `verify` on a file saved twice: sound, the first save's superseded chunk counted as waste and
/// not as damage; a flipped byte in a superseded chunk is reported but doesn't fail the file.
#[test]
fn verify_tells_live_parts_from_superseded_ones() {
    let mut d = lines(3000);
    let (out, state) = save(&d, None, &no_thumb).unwrap();
    let file = stored(&[], &out);
    let first = verify(&file).unwrap();
    assert_eq!((first["ok"].clone(), first["waste"].clone()), (serde_json::json!(true), serde_json::json!(0)), "{first}");
    assert_eq!(first["sizes"]["ENTS"]["count"], 3);
    let h = d.model.iter().next().map(|e| e.handle).unwrap();
    d.model.modify(h, |e| e.common.layer = "Edited".into());
    let (out, _) = save(&d, Some(&state), &no_thumb).unwrap();
    let file = stored(&file, &out);
    let v = verify(&file).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert!(v["waste"].as_u64().unwrap() > 0);
    assert_eq!(v["sizes"]["ENTS"]["count"], 3, "only the live chunks are sized");
    let old = v["chunks"].as_array().unwrap().iter().find(|c| c["live"] == false && c["tag"] == "ENTS").unwrap().clone();
    let mut bad = file.clone();
    bad[old["offset"].as_u64().unwrap() as usize + CHUNK_HEADER_LEN + 5] ^= 0xff;
    let v = verify(&bad).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert!(v["chunks"].as_array().unwrap().iter().any(|c| c.get("damage").is_some() && c["live"] == false));
    // Hostile input: anything that isn't a .cdy file is an error, cut-short files never panic.
    assert!(verify(b"hello").is_err());
    for n in (0..file.len()).step_by(211) {
        let _ = verify(&file[..n]);
    }
}

/// B4-021: a hostile file listing thousands of chunks is reported in part, not in full.
#[test]
fn verify_lists_a_bounded_number_of_chunks() {
    let mut w = super::container::Writer::new();
    for _ in 0..5000 {
        w.chunk(*b"JUNK", 1, b"x", false);
    }
    let check = verify(&w.finish()).unwrap();
    assert!(check["chunksTotal"].as_u64().unwrap() >= 5000);
    assert!(check["chunks"].as_array().unwrap().len() <= 2000);
}

// ---- BIM types, project rules, BCF issues and parts (Q5187) ----

fn bim_and_rules(d: &mut Drawing) {
    use cadaddy_doc::bimspec::{BimType, SpecField};
    use cadaddy_doc::projrules::{RuleDomain, RuleValue};
    for (mark, category, value, source) in
        [("A1", "luminaire", "2x4 LED troffer", "E-501 note 3"), ("J2", "receptacle", "20A duplex", "Spec 26 27 26 p.4")]
    {
        let mut ty = BimType::new(mark);
        ty.category = category.into();
        ty.set_field("description", SpecField { value: value.into(), source: source.into(), ..SpecField::default() });
        d.bim_types.set(ty);
    }
    d.project_rules.set(RuleDomain::MountingHeight, "receptacle", RuleValue::new("18\"").with_source("Spec 26 05 33"), "set up");
    d.project_rules.set(RuleDomain::WiringMethod, "branch", RuleValue::new("EMT").with_source("RFI 23"), "set up");
}

#[test]
fn bim_types_and_project_rules_round_trip_and_save_incrementally() {
    let mut d = every_kind();
    bim_and_rules(&mut d);
    assert!(d.bim_types.len() >= 2 && d.project_rules.rules.len() >= 2);
    let (back, notes) = cycle(&d);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, d);
    // The manifest lists them.
    let bytes = model::write(&d, None).unwrap();
    let man = manifest(&bytes).unwrap();
    assert_eq!((man["bimTypes"].clone(), man["projectRules"].clone()), (serde_json::json!(2), serde_json::json!(true)));
    // Read, seeded, one type and one rule edited, saved by appending, read.
    let (out, _) = save(&d, None, &no_thumb).unwrap();
    let file = stored(&[], &out);
    let (mut opened, _) = model::read(&file).unwrap();
    let state = seed(&opened, &file).expect("seeded");
    opened.bim_types.get_mut("A1").unwrap().category = "fixture".into();
    opened.project_rules.set(
        cadaddy_doc::projrules::RuleDomain::MountingHeight,
        "receptacle",
        cadaddy_doc::projrules::RuleValue::new("22\"").with_source("RFI 31"),
        "edit",
    );
    assert_ne!(opened, d);
    let (out, _) = save(&opened, Some(&state), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < file.len() / 2, "{} of {}", bytes.len(), file.len());
    let file2 = stored(&file, &out);
    let (back, rep) = model::read(&file2).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!(back, opened);
    // Cleared again: both read back empty.
    let (mut cleared, _) = model::read(&file2).unwrap();
    let state = seed(&cleared, &file2).expect("seeded again");
    cleared.bim_types = Default::default();
    cleared.project_rules = Default::default();
    let (out, _) = save(&cleared, Some(&state), &no_thumb).unwrap();
    let back = model::read(&stored(&file2, &out)).unwrap().0;
    assert!(back.bim_types.is_empty() && back.project_rules.is_empty());
}

#[test]
fn damaged_bim_types_and_rules_are_noted_and_left_out() {
    let mut d = Drawing::new_imperial();
    bim_and_rules(&mut d);
    let mut w = Writer::new();
    w.chunk(*b"BIMT", 1, b"{\"types\": 7}", false);
    w.chunk(*b"PRUL", 1, b"not json", false);
    let (back, rep) = model::read(&w.finish()).unwrap();
    assert!(back.bim_types.is_empty() && back.project_rules.is_empty());
    assert!(rep.notes.iter().any(|n| n.contains("BIM types")) && rep.notes.iter().any(|n| n.contains("project rules")), "{:?}", rep.notes);
}

#[test]
fn bcf_issues_and_parts_save_incrementally_after_open() {
    let mut d = walkthrough();
    d.bcf = Some(r#"{"topics":[{"title":"Clash","status":"Open"}]}"#.into()).into();
    d.parts = Some(r#"{"parts":[{"name":"Bracket"}]}"#.into()).into();
    let (out, _) = save(&d, None, &no_thumb).unwrap();
    let mut file = stored(&[], &out);
    let count = |file: &[u8], tag: &[u8; 4]| container::index(file).unwrap().iter().filter(|e| &e.tag == tag).count();
    let (mut opened, _) = model::read(&file).unwrap();
    assert_eq!(opened, d);
    let mut state = seed(&opened, &file).expect("seeded");
    // A save with no change appends only an index.
    let (out, _) = save(&opened, Some(&state), &no_thumb).unwrap();
    let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
    assert!(bytes.len() < 600, "{} bytes appended for no change", bytes.len());
    // Edited: the new text wins on the next open, and the index holds exactly one of each.
    opened.bcf = Some(r#"{"topics":[{"title":"Clash","status":"Resolved"}]}"#.into()).into();
    opened.parts = Some(r#"{"parts":[{"name":"Bracket","parameters":{"width":3}}]}"#.into()).into();
    let (out, next) = save(&opened, Some(&state), &no_thumb).unwrap();
    assert!(matches!(out, Output::Append { .. }));
    file = stored(&file, &out);
    let (back, rep) = model::read(&file).unwrap();
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert_eq!((&back.bcf, &back.parts), (&opened.bcf, &opened.parts));
    assert_eq!((count(&file, b"BCFI"), count(&file, b"PRTS")), (1, 1));
    // Seeded from the appended file, then both cleared.
    let (mut again, _) = model::read(&file).unwrap();
    state = seed(&again, &file).expect("seeded from the appended file");
    assert_eq!(state.len, next.len);
    again.bcf = None.into();
    again.parts = None.into();
    let (out, _) = save(&again, Some(&state), &no_thumb).unwrap();
    assert!(matches!(out, Output::Append { .. }));
    file = stored(&file, &out);
    let (back, _) = model::read(&file).unwrap();
    assert_eq!((back.bcf.into_inner(), back.parts.into_inner()), (None, None));
    assert_eq!((count(&file, b"BCFI"), count(&file, b"PRTS")), (0, 0));
}

/// Every persisted field of a drawing set to something other than a new drawing's value.
fn every_field_set() -> Drawing {
    let mut d = every_kind();
    bim_and_rules(&mut d);
    d.building_spec = Some(r#"{"levels":[]}"#.into()).into();
    d.tours = Some("[]".into()).into();
    d.bcf = Some(r#"{"topics":[]}"#.into()).into();
    d.schedule4d = cadaddy_walk3d::fourd::Schedule4d {
        tasks: vec![cadaddy_walk3d::fourd::Task {
            id: "T1".into(),
            name: "Rough-in".into(),
            start: "2027-01-04".into(),
            finish: "2027-01-29".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
    .to_json()
    .into();
    d.parts = Some(r#"{"parts":[]}"#.into()).into();
    d.overrides = cadaddy_doc::overrides::Overrides::default().to_json().ok().into();
    d.agent = Some(r#"{"notes":["handoff"]}"#.into()).into();
    d.import_check = Some(r#"{"checks":[]}"#.into()).into();
    d.embedded.insert("lightmap.json".into(), std::sync::Arc::new(b"{}".to_vec()));
    d.active_layout = d.layouts.last().map(|l| l.name.clone());
    d.shape_files = vec!["complex.shx".into()];
    d.handseed += 1000;
    d.hidden_saved = true;
    d.hidden_objects = d.model.iter().take(2).map(|e| e.handle).collect();
    d.field_values = d.model.iter().take(1).map(|e| (e.handle, vec!["7".into()])).collect();
    d.kept_handles.insert("LAYER/WALLS".into(), 0xABC);
    d.geo = Some(cadaddy_doc::geo::GeoLocation { latitude: 32.75, longitude: -97.33, elevation: 190.0, ..Default::default() });
    d.properties.title = "Sample Floor Plan".into();
    d.properties.set_custom("Phase", Some("2"));
    d.plot_stamp = Some(cadaddy_doc::plotstamp::PlotStamp { drawing_name: true, ..Default::default() });
    d.sun.on = !d.sun.on;
    d.sun.year += 1;
    d.materials.push(cadaddy_doc::material::recipe("oak").unwrap().material(0.0254));
    d.scales.push(cadaddy_doc::AnnoScale { name: "1:7".into(), paper_units: 1.0, drawing_units: 7.0, offset: Vec2::ZERO });
    d.linetypes.push(Linetype::simple("MADEUP", "dashes", &[0.5, -0.25]));
    macro_rules! renamed_copy {
        ($($table:ident),*) => { $( let mut c = d.$table.first().cloned().unwrap(); c.name = "Made Up".into(); c.name.push('2'); d.$table.push(c); )* };
    }
    renamed_copy!(text_styles, dim_styles, mleader_styles, table_styles, mline_styles);
    d.views.push(NamedView { name: "Lobby".into(), center: Vec2::new(5.0, 5.0), height: 20.0, width: 30.0, twist: 0.5, ..NamedView::default() });
    let tile = VportTile { min: Vec2::ZERO, max: Vec2::new(0.5, 1.0), center: Vec2::new(3.0, 3.0), height: 9.0, aspect: 1.5, twist: 0.0 };
    d.vports.push(VportConfig { name: "Two".into(), tiles: vec![tile] });
    let layer = d.layers.first().cloned().unwrap();
    d.layer_states.push(LayerState {
        name: "Plan".into(),
        layers: vec![layer],
        description: "made up".into(),
        restore: Default::default(),
        off_others: true,
    });
    d.layer_filters.push(LayerFilter { name: "Walls".into(), parent: None, kind: LayerFilterKind::Group { layers: vec!["WALLS".into()] } });
    d.plot_style_tables.push(PlotStyleTable { name: "made-up".into(), description: "d".into(), kind: PlotStyleKind::Named, styles: Vec::new() });
    let handle = d.model.iter().next().map(|e| e.handle).unwrap();
    d.constraints.push(Constraint {
        id: 1,
        kind: ConstraintKind::Fix,
        refs: vec![GeomRef { handle, sub: Default::default() }],
        name: String::new(),
        expr: String::new(),
    });
    d.parametric.parameters.push(Parameter { name: "width".into(), expr: "12".into(), description: "made up".into() });
    d.groups.push(cadaddy_doc::Group { name: "G1".into(), description: "made up".into(), selectable: true, members: Vec::new() });
    d.ucss.push(cadaddy_doc::Ucs {
        name: "U1".into(),
        origin: Vec3::new(1.0, 2.0, 0.0),
        x_axis: Vec3::new(1.0, 0.0, 0.0),
        y_axis: Vec3::new(0.0, 1.0, 0.0),
    });
    d
}

/// A field that is still a new drawing's value after `every_field_set`.
macro_rules! assert_set {
    ($d:expr, $base:expr; $($f:ident),* $(,)?) => {
        let mut unset: Vec<&str> = Vec::new();
        $( if $d.$f == $base.$f { unset.push(stringify!($f)); } )*
        assert!(unset.is_empty(), "still a new drawing's value, set them in every_field_set: {unset:?}");
    };
}

#[test]
fn every_persisted_field_round_trips() {
    let d = every_field_set();
    let base = Drawing::new_imperial();
    // Session-only fields (`read_notes`, `refedit`, `skipped_records`) are excluded by name; every
    // other field of `Drawing` is listed here (and in `model::field_guard`, which stops compiling
    // when a field is added) and must be set to something else.
    assert_set!(d, base;
        header, foreign, layers, linetypes, text_styles, shape_files, dim_styles, mleader_styles, table_styles, mline_styles, blocks,
        model, layouts, active_layout, views, vports, ucss, layer_states, layer_filters, groups, plot_style_tables, constraints,
        parametric, scales, handseed, hidden_objects, hidden_saved, materials, sun, geo, bim_types, project_rules, building_spec,
        tours, bcf, schedule4d, parts, overrides, agent, import_check, embedded, plot_stamp, properties, kept_handles, field_values,
    );
    let (back, notes) = cycle(&d);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, d);
}

/// B9-016: a header chunk written before the fix, with `null` where a variable was NaN. The
/// variables that can be read are kept; the one that can't is named.
#[test]
fn a_header_with_one_unreadable_variable_keeps_the_others() {
    let head = serde_json::json!({"vars": {"INSUNITS": 4, "DIMSCALE": 48.0, "LTSCALE": 24.0, "THICKNESS": null, "PDSIZE": null, "USERS1": "keep"}});
    let mut w = Writer::new();
    w.chunk(*b"HEAD", 1, &tokens::encode(&head), true);
    let bytes = w.finish();
    let (back, rep) = model::read(&bytes).unwrap();
    assert_eq!((back.header.i64("INSUNITS", 1), back.header.f64("DIMSCALE", 1.0), back.header.f64("LTSCALE", 1.0)), (4, 48.0, 24.0));
    assert_eq!(back.header.str("USERS1", ""), "keep");
    assert!(back.header.get("THICKNESS").is_none());
    let said: Vec<&String> = rep.notes.iter().filter(|n| n.contains("drawing settings (header)")).collect();
    assert_eq!(said.len(), 1, "{:?}", rep.notes);
    assert!(said[0].contains("THICKNESS") && said[0].contains("PDSIZE"), "{}", said[0]);
}

// ─── A print set's sheets as sections of their own (Q6418) ────────────────────────────────────

mod sheet_sections {
    use std::sync::Arc;

    use cadaddy_doc::sheetstore::{SheetRect, StoredChunk};
    use cadaddy_doc::*;
    use cadaddy_geom::{Bounds2, Vec2, Vec3};

    use super::super::container;
    use super::super::*;
    use super::{no_thumb, stored};

    const W: f64 = 1000.0;
    const H: f64 = 600.0;

    fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) -> Handle {
        d.add(&Space::Model, Common::default(), EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).unwrap()
    }

    /// A made-up print set: `sheets` sheets side by side (a twentieth of a sheet apart), each with
    /// `per` lines inside it; a model element (it carries extended data) on the first sheet; a
    /// line across the gap between the first two. Its sheet list says where the sheets are.
    fn set(sheets: usize, per: usize) -> Drawing {
        let mut d = Drawing::new_imperial();
        let mut list = Vec::new();
        for k in 0..sheets {
            let x0 = k as f64 * W * 1.05;
            list.push(SheetRect { number: format!("Q-{:03}", k + 1), rect: Bounds2::new(Vec2::new(x0, 0.0), Vec2::new(x0 + W, H)) });
            for i in 0..per {
                let y = 10.0 + (i % 500) as f64;
                let x = x0 + 10.0 + (i / 500) as f64 * 3.0;
                line(&mut d, (x, y), (x + 2.0, y));
            }
        }
        let el = line(&mut d, (100.0, 100.0), (300.0, 100.0));
        d.model.modify(el, |e| {
            e.common.xdata = vec![RawTag { code: 1001, value: "CADADDY_PROPS".into() }, RawTag { code: 1000, value: "{}".into() }].into()
        });
        if sheets > 1 {
            line(&mut d, (W - 5.0, 50.0), (W * 1.05 + 5.0, 50.0));
        }
        d.sheet_store.sheets = Arc::new(list);
        d
    }

    fn handles(d: &Drawing) -> Vec<Handle> {
        let mut h: Vec<Handle> = d.model.iter().map(|e| e.handle).collect();
        h.sort();
        h
    }

    /// `d` read back whole, with its sheet list (which the file doesn't keep as a field) cleared
    /// on both sides for comparing.
    fn same_objects(a: &Drawing, b: &Drawing) {
        assert_eq!(a.model.len(), b.model.len());
        for e in a.model.iter() {
            assert_eq!(b.model.get(e.handle).map(|x| &**x), Some(&**e), "object {:?}", e.handle);
        }
    }

    fn chunk_tags(file: &[u8]) -> Vec<[u8; 4]> {
        container::index(file).unwrap().iter().map(|e| e.tag).collect()
    }

    /// The bytes every parked chunk stores.
    fn parked_bytes(d: &Drawing) -> Vec<Vec<u8>> {
        d.sheet_store.parked.iter().flat_map(|p| p.chunks.iter()).map(|c| c.stored.clone()).collect()
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn a_print_set_is_written_with_a_sheet_index_an_ordinary_read_ignores() {
        let d = set(4, 3000);
        let file = write_cdy_checkpoint(&d).unwrap();
        assert!(chunk_tags(&file).contains(&sheets::TAG), "the file has a sheet index");
        // Read as before (and as a CADaddy that doesn't know the index reads it): every object.
        let back = read_cdy(&file).unwrap();
        assert!(back.read_notes.is_empty(), "{:?}", back.read_notes);
        assert!(!back.sheet_store.has_parked());
        same_objects(&d, &back);
        // The index files each sheet's chunks under it, and nothing of the element's.
        let e = container::index(&file).unwrap().into_iter().find(|e| e.tag == sheets::TAG).unwrap();
        let container::Read::Ok(c) = container::read_entry(&file, &e) else { panic!("index chunk") };
        let ix: sheets::SheetIndex = serde_json::from_slice(&c.data).unwrap();
        assert_eq!(ix.sheets.len(), 4);
        let filed: u64 = ix.sheets.iter().flat_map(|s| s.chunks.iter()).map(|c| c[1]).sum();
        // A chunk holding the end of one sheet and the start of the next is written as two.
        assert_eq!(filed, 4 * 3000, "every sheet object is filed under its sheet");
        // An ordinary drawing has no index.
        let plain = write_cdy_checkpoint(&super::lines(100)).unwrap();
        assert!(!chunk_tags(&plain).contains(&sheets::TAG));
    }

    #[test]
    fn a_parked_read_keeps_the_sheets_out_of_memory_and_the_building_model_in() {
        let d = set(4, 3000);
        let file = write_cdy_checkpoint(&d).unwrap();
        let parked = read_cdy_parked(&file).unwrap();
        assert!(parked.read_notes.is_empty(), "{:?}", parked.read_notes);
        assert!(parked.sheet_store.has_parked());
        assert_eq!(parked.sheet_store.parked.len(), 4);
        // Everything is either in memory or parked, once.
        assert_eq!(parked.model.len() + parked.sheet_store.parked_objects(), d.model.len());
        assert_eq!(parked.model.len(), 2, "only the element and the line across two sheets are held");
        // The element (extended data) and the line across two sheets are held.
        let el = d.model.iter().find(|e| !e.common.xdata.is_empty()).unwrap();
        assert!(parked.model.contains(el.handle));
        let across = d.model.iter().last().unwrap();
        assert!(parked.model.contains(across.handle));
        // New handles stay clear of the parked objects'.
        let top = d.model.iter().map(|e| e.handle.0).max().unwrap();
        assert!(parked.handseed > top);
        // A parked chunk decodes to the very objects saved.
        let mut all = parked.model.clone();
        for c in parked.sheet_store.parked.iter().flat_map(|p| p.chunks.iter()) {
            let (items, notes) = decode_stored(c).unwrap();
            assert!(notes.is_empty());
            assert_eq!(items.len(), c.objects);
            assert!(items.iter().all(|e| e.handle.0 <= c.max_handle));
            all.push_chunk(items);
        }
        let mut whole = parked.clone();
        whole.model = all;
        whole.sheet_store = Default::default();
        same_objects(&d, &whole);
        assert_eq!(handles(&d), handles(&whole));
    }

    #[test]
    fn saving_a_parked_drawing_keeps_the_sheets_byte_for_byte() {
        let d = set(3, 2500);
        let file = write_cdy_checkpoint(&d).unwrap();
        let mut parked = read_cdy_parked(&file).unwrap();
        let state = seed(&parked, &file).expect("a parked read matches its file");
        let kept = parked_bytes(&parked);
        assert!(!kept.is_empty());
        // An edit to what is in memory, saved incrementally then in full.
        let added = line(&mut parked, (5.0, 5.0), (6.0, 6.0));
        let (out, _) = save(&parked, Some(&state), &no_thumb).unwrap();
        let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
        assert!(bytes.len() < file.len() / 4, "{} bytes appended of {}", bytes.len(), file.len());
        let appended = stored(&file, &out);
        let full = write_cdy_checkpoint(&parked).unwrap();
        for f in [&appended, &full] {
            for k in &kept {
                assert!(contains(f, k), "a parked chunk is in the file as it was stored");
            }
            let back = read_cdy(f).unwrap();
            assert!(back.read_notes.is_empty(), "{:?}", back.read_notes);
            assert_eq!(back.model.len(), d.model.len() + 1);
            assert!(back.model.contains(added));
            for e in d.model.iter() {
                assert_eq!(back.model.get(e.handle).map(|x| &**x), Some(&**e));
            }
            // Reopened parked, the sheets are parked again, the new line (on the first sheet) with them.
            let again = read_cdy_parked(f).unwrap();
            assert_eq!(again.sheet_store.parked_objects(), parked.sheet_store.parked_objects() + 1);
            assert!(!again.model.contains(added));
        }
    }

    /// Put a parked sheet's chunks back in the store as the engine does: each chunk a store chunk,
    /// remembered as decoded from its stored one.
    fn load(d: &mut Drawing, sheet: usize) {
        let p = d.sheet_store.parked.get(sheet).cloned().unwrap();
        let mut origins = (*d.sheet_store.origins).clone();
        for c in &p.chunks {
            let (items, _) = decode_stored(c).unwrap();
            let r = d.model.push_one_chunk(items).unwrap();
            origins.insert(r.key(), (r, c.clone()));
        }
        d.sheet_store.origins = Arc::new(origins);
        let mut parked = (*d.sheet_store.parked).clone();
        if let Some(p) = parked.get_mut(sheet) {
            p.chunks.clear();
        }
        d.sheet_store.parked = Arc::new(parked);
    }

    #[test]
    fn a_loaded_sheet_unchanged_is_written_as_stored_and_an_edit_to_it_is_saved() {
        let d = set(3, 2500);
        let file = write_cdy_checkpoint(&d).unwrap();
        let mut opened = read_cdy_parked(&file).unwrap();
        let state = seed(&opened, &file).unwrap();
        let first: Vec<Arc<StoredChunk>> = opened.sheet_store.parked.first().unwrap().chunks.clone();
        load(&mut opened, 0);
        // Loaded and unchanged: nothing to write but the index.
        let (out, state) = save(&opened, Some(&state), &no_thumb).unwrap();
        let Output::Append { bytes, .. } = &out else { panic!("expected an append") };
        assert!(bytes.len() < 4096, "{} bytes appended for a sheet only loaded", bytes.len());
        let file = stored(&file, &out);
        // A full save writes it as stored too.
        let full = write_cdy_checkpoint(&opened).unwrap();
        for c in &first {
            assert!(contains(&full, &c.stored));
        }
        // An edit to the loaded sheet is saved; the chunk it touched is written anew.
        let h = opened
            .model
            .iter()
            .find(|e| e.common.xdata.is_empty() && opened.sheet_store.origins.values().any(|(c, _)| c.items().iter().any(|x| x.handle == e.handle)))
            .map(|e| e.handle)
            .unwrap();
        opened.model.modify(h, |e| e.common.layer = "Edited".into());
        let (out, _) = save(&opened, Some(&state), &no_thumb).unwrap();
        let file = stored(&file, &out);
        let back = read_cdy(&file).unwrap();
        assert!(back.read_notes.is_empty(), "{:?}", back.read_notes);
        assert_eq!(back.model.get(h).map(|e| e.common.layer.as_str()), Some("Edited"));
        assert_eq!(back.model.len(), d.model.len());
        // Read parked again: the edited chunk is still that sheet's.
        let again = read_cdy_parked(&file).unwrap();
        assert_eq!(again.model.len() + again.sheet_store.parked_objects(), d.model.len());
        assert!(again.sheet_store.parked_objects() >= opened.sheet_store.parked_objects());
    }

    #[test]
    fn a_damaged_sheet_part_is_read_as_far_as_it_goes_and_reported() {
        let d = set(2, 2000);
        let mut file = write_cdy_checkpoint(&d).unwrap();
        // Damage the second ENTS chunk's payload (a sheet's).
        let e = container::index(&file).unwrap().into_iter().filter(|e| &e.tag == b"ENTS").nth(1).unwrap();
        let at = e.offset as usize + container::CHUNK_HEADER_LEN + (e.len as usize) / 2;
        file[at] ^= 0xFF;
        let parked = read_cdy_parked(&file).unwrap();
        assert!(parked.read_notes.iter().any(|n| n.contains("damaged")), "{:?}", parked.read_notes);
        assert!(parked.model.len() + parked.sheet_store.parked_objects() < d.model.len());
        // The rest of that sheet and the other sheet are parked; no panic, nothing else lost.
        assert!(parked.sheet_store.parked_objects() > 0);
    }

    #[test]
    fn an_index_that_does_not_match_its_file_is_not_used() {
        let d = set(2, 1500);
        let file = write_cdy_checkpoint(&d).unwrap();
        let entries = container::index(&file).unwrap();
        // The same file with one ENTS entry fewer in its index: the sheet index counts more.
        let mut w = container::Writer::new();
        let mut dropped = false;
        for e in &entries {
            if &e.tag == b"ENTS" && !dropped {
                dropped = true;
                continue;
            }
            let container::Read::Ok(c) = container::read_entry(&file, e) else { panic!() };
            w.chunk(e.tag, e.version, &c.data, true);
        }
        let other = w.finish();
        let parked = read_cdy_parked(&other).unwrap();
        assert!(!parked.sheet_store.has_parked(), "read whole");
        // Hostile index text never panics.
        assert!(sheets::filing(b"", &[]).is_none());
    }

    #[test]
    fn the_frozen_v1_sample_reads_whole_through_the_parked_reader() {
        let bytes = include_bytes!("v1_sample.cdy");
        let a = read_cdy(bytes).unwrap();
        let b = read_cdy_parked(bytes).unwrap();
        assert_eq!(a, b);
    }
}

/// Q6774: a hand-corrected model's override store outgrew what the reader takes as one text part;
/// every override was dropped at the next open, and the save after that kept only the new ones.
mod override_store {
    use cadaddy_doc::overrides::{Author, Change, ElementKey, Override, Overrides, Status};

    use super::*;

    /// A drawing whose override store holds `n` overrides of about `note` + 300 bytes each.
    fn with_overrides(n: usize, note: usize) -> Drawing {
        let mut o = Overrides::default();
        let text = "m".repeat(note);
        for k in 0..n {
            let Some(id) = o.take_id() else { break };
            o.items.push(Override {
                id,
                author: Author::User,
                note: Some(text.clone()),
                change: Change::Move { delta: [0.25, -0.5, 0.0] },
                target: Some(ElementKey { part: "wall".into(), level: "Level 1".into(), source: format!("{k:X}"), at: [k as f64, 12.5] }),
                area: [k as f64, 0.0, k as f64 + 1.0, 1.0],
                area_sig: k as u64,
                status: Status::Active,
                applied: Some(Handle(k as u64 + 0x400)),
            });
        }
        let mut d = Drawing::new_imperial();
        d.overrides = o.to_json().ok().into();
        d
    }

    fn count(d: &Drawing) -> usize {
        d.overrides.as_deref().and_then(|t| Overrides::from_json(t).ok()).map_or(0, |o| o.items.len())
    }

    #[test]
    fn a_store_past_one_text_parts_cap_saves_and_reopens_whole() {
        // 40,000 overrides of about 2.3 KB: past 64 MiB as one text.
        let d = with_overrides(40_000, 2000);
        let size = d.overrides.as_deref().map_or(0, str::len);
        assert!(size > 64 << 20, "{size} bytes");
        let (bytes, _) = save::write_full(&d, None).unwrap();
        let (back, rep) = model::read(&bytes).unwrap();
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
        assert_eq!(count(&back), 40_000);
        assert_eq!(back.overrides, d.overrides);
        // And again: the second save keeps them all.
        let (again, _) = save::write_full(&back, None).unwrap();
        assert_eq!(count(&model::read(&again).unwrap().0), 40_000);
    }

    #[test]
    fn a_store_past_the_old_cap_of_overrides_saves_and_reopens() {
        // Q6844: 100,000 was the most a drawing kept; a building finished by hand holds more.
        let n = 150_000;
        let d = with_overrides(n, 500);
        assert!(d.overrides.as_deref().map_or(0, str::len) > 64 << 20);
        let (bytes, state) = save::write_full(&d, None).unwrap();
        let (back, rep) = model::read(&bytes).unwrap();
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
        assert_eq!(count(&back), n);
        // Saved again unchanged, incrementally: nothing of the store is rewritten.
        let Ok((save::Output::Append { bytes: added, .. }, _)) = save::save(&back, Some(&state), &|| None) else { panic!("append") };
        assert!(added.len() < 1 << 20, "{} bytes appended", added.len());
    }
}

mod override_store_kept {
    use cadaddy_doc::overrides::Overrides;

    use super::*;

    /// A file holding `chunks` as its OVRD parts and nothing else.
    fn file(chunks: &[&str]) -> Vec<u8> {
        let mut w = Writer::new();
        for c in chunks {
            w.chunk(*b"OVRD", 1, c.as_bytes(), true);
        }
        w.finish()
    }

    fn ovrd_chunks(bytes: &[u8]) -> Vec<String> {
        container::index(bytes)
            .unwrap()
            .iter()
            .filter(|e| &e.tag == b"OVRD")
            .map(|e| {
                let container::Read::Ok(c) = container::read_entry(bytes, e) else { panic!("OVRD") };
                String::from_utf8(c.data).unwrap()
            })
            .collect()
    }

    #[test]
    fn a_store_that_does_not_read_is_kept_as_it_was_and_saved_back() {
        let newer = r#"{"version":99,"next_id":3,"items":[{"what":"a newer CADaddy's"}]}"#;
        let (d, rep) = model::read(&file(&[newer])).unwrap();
        assert!(rep.notes.iter().any(|n| n.contains("overrides couldn't be read") && n.contains("kept")), "{:?}", rep.notes);
        // Not readable, so not changeable (the engine reads it the same way)…
        assert!(Overrides::from_json(d.overrides.as_deref().unwrap_or_default()).is_err());
        // …and the next save keeps it byte for byte instead of dropping it.
        let (bytes, _) = save::write_full(&d, None).unwrap();
        assert_eq!(ovrd_chunks(&bytes), [newer]);
        let (again, _) = model::read(&bytes).unwrap();
        assert_eq!(ovrd_chunks(&save::write_full(&again, None).unwrap().0), [newer]);
    }

    #[test]
    fn a_split_store_with_a_damaged_part_keeps_every_part() {
        let good = Overrides::default().to_json().unwrap();
        let bad = r#"{"version":1,"next_id":"#;
        let (d, rep) = model::read(&file(&[&good, bad])).unwrap();
        assert!(rep.notes.iter().any(|n| n.contains("kept")), "{:?}", rep.notes);
        let (bytes, _) = save::write_full(&d, None).unwrap();
        assert_eq!(ovrd_chunks(&bytes), [good.as_str(), bad]);
    }

    #[test]
    fn a_text_part_the_reader_would_refuse_fails_the_save() {
        let mut d = Drawing::new_imperial();
        d.agent = Some(format!(r#"{{"notes":["{}"]}}"#, "a".repeat(model::MAX_TEXT))).into();
        let e = save::write_full(&d, None).err().unwrap_or_default();
        assert!(e.contains("agent notes") && e.contains("not saved"), "{e}");
        let mut state_d = Drawing::new_imperial();
        let (_, state) = save::write_full(&state_d, None).unwrap();
        state_d.agent = d.agent.clone();
        assert!(save::save(&state_d, Some(&state), &|| None).is_err());
        // At the cap it saves and reads.
        d.agent = Some(format!(r#"{{"n":"{}"}}"#, "a".repeat(model::MAX_TEXT - 8))).into();
        let (bytes, _) = save::write_full(&d, None).unwrap();
        assert_eq!(model::read(&bytes).unwrap().0.agent, d.agent);
    }

    #[test]
    fn one_long_store_an_earlier_writer_made_still_reads() {
        // The earlier writer put any store in one part; one past the old 64 MiB cap reads now.
        let mut o = Overrides::default();
        let note = "q".repeat(1900);
        for k in 0..36_000u64 {
            let Some(id) = o.take_id() else { break };
            o.items.push(cadaddy_doc::overrides::Override {
                id,
                author: cadaddy_doc::overrides::Author::User,
                note: Some(note.clone()),
                change: cadaddy_doc::overrides::Change::Verify,
                target: None,
                area: [0.0; 4],
                area_sig: k,
                status: cadaddy_doc::overrides::Status::Active,
                applied: None,
            });
        }
        let text = o.to_json().unwrap();
        assert!(text.len() > 64 << 20);
        let (d, rep) = model::read(&file(&[&text])).unwrap();
        assert!(!rep.notes.iter().any(|n| n.contains("overrides")), "{:?}", rep.notes);
        assert_eq!(Overrides::from_json(d.overrides.as_deref().unwrap_or_default()).map(|o| o.items.len()), Ok(36_000));
        // Saved again: in parts, each within what the reader takes in one.
        let (bytes, _) = save::write_full(&d, None).unwrap();
        let parts = ovrd_chunks(&bytes);
        assert!(parts.len() > 1 && parts.iter().all(|p| p.len() <= model::OVERRIDES_PART), "{:?}", parts.iter().map(String::len).collect::<Vec<_>>());
    }
}
