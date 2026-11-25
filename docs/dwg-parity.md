# DWG: CADaddy's codec vs the bridge (Q203)

CADaddy reads and writes DWG two ways: through the DWG bridge (acadrust, converting to and from
DXF) or with its own codec (`crates/dwgcodec`, `io::dwg_read`, `io::dwg_write`). This page is the
switch, the parity report and the timings. Measured 2026-10-20 on the Mac (M-series, release).

## The switch

| variable | values | applies to |
|---|---|---|
| `CADADDY_DWG` | `native`, `acadrust` (or `bridge`) | reading and writing |
| `CADADDY_DWG_READ` | same | reading (over `CADADDY_DWG`) |
| `CADADDY_DWG_WRITE` | same | writing (over `CADADDY_DWG`) |

Open, save, DWGCONVERT and `cadaddy-cli convert` all go through `cadaddy_io::read` / `write`, so
they follow it. In code: `io::read_dwg(bytes, engine)` and `io::write_dwg(drawing, version,
engine)`. CADaddy's reader hands a file it can't read (encrypted, damaged) to the bridge and says
so in the read notes; its writer hands a version it doesn't write to the bridge.

**Default: the bridge, both ways** (`io::DEFAULT_DWG_READ`, `io::DEFAULT_DWG_WRITE`). Parity holds on
the fidelity matrix and the corpus but not yet on everything the io tests check (below), and no
file the codec wrote has been opened in AutoCAD yet. Flip the defaults when the lists below are
empty and AutoCAD opens the files.

## Parity

### Fidelity matrix (`crates/engine/tests/fidelity_matrix.rs`)

Six "DWG native" columns sit beside the bridge's. The codec's differences are the same version
limits the bridge has (no multileaders or MESH before 2010, …) and the same viewport numbering
(DWG doesn't store the number), **without** the bridge's DIMFXL loss and its 2000 multileader and
table style losses.

### Synthetic corpus (`crates/engine/tests/suite/draw/corpus_roundtrip.rs`, `cargo xtask corpus synthetic`)

The `dwg-native` format has the bridge's difference kinds, no others (dimension text positions,
hatch pattern lines, viewport numbers, header variables filled in).

### What the codec doesn't do yet

The io tests run with the codec (`CADADDY_DWG_READ=native` for files the bridge wrote, i.e. files
from other programs; `CADADDY_DWG=native` for both ways). Each line is a gap to close.

| test | reading others' files | both ways | why |
|---|---|---|---|
| `acis_data_store::dwg_keeps_the_solids_geometry` | ✓ | ✓ | 3DSOLID / REGION / BODY are decoded and encoded (SAT text before 2013, an empty body's fields from 2013) and the data storage section (the ACIS data from 2013) is read and written; other forms are kept as stored |
| `solids_dxf::solids_survive_dwg`, `composites_round_trip…` | ✗ | ✓ | the files the bridge writes hold CADaddy's solids as MESH entities (with their definition in extended data), and MESH is kept as stored, not decoded |
| `mesh_roundtrip::meshes_survive_dwg` | ✗ | ✓ | MESH isn't decoded (a native read keeps it as stored, not editable, and a native write writes it back) |
| `helix_roundtrip::helix_survives_dwg_save_and_reopen` | ✗ | ✓ | HELIX isn't decoded (kept as stored) |
| `pdf_underlay_roundtrip::dwg_keeps_underlays` | ✗ | | PDF/DWF/DGN underlays and their definitions aren't decoded |
| `xclip_roundtrip::*clip_survives_dxf_and_dwg` | ✗ | | SPATIAL_FILTER (block clips) isn't decoded |
| `materials_roundtrip::materials_survive_dxf_and_dwg` | ✗ | ✗ | MATERIAL isn't decoded or encoded |
| `dwg_roundtrip_losses::dwg_keeps_table_styles` | ✗ | | TABLESTYLE isn't decoded |
| `tests::dwg_roundtrip_keeps_extension_data` | ✗ | | ACAD_TABLE isn't decoded |
| `fields_dxf::fields_survive_a_dwg_round_trip` | ✗ | ✓ | FIELD / FIELDLIST aren't decoded (text shows the evaluated value) |
| `dynblock_read::a_saved_drawing_keeps_the_dynamic_block_as_read` | ✗ | ✗ | dynamic-block data (EVALUATION_GRAPH, parameters) isn't decoded |
| `roundtrip_audit::dwg_keeps_extension_dictionaries_xrecords_and_entity_xdata` | ✗ | ✗ | an entity's reactors and extension dictionary are read as DXF's 102 blocks now; the LAYER table's extension dictionary (layer states) isn't kept |
| `dwg_keeps_custom_records::*` | ✗ | ✗ | proxies and other programs' classes: one flag differs after the keep (R2000) |
| `dwg_keeps_custom_records::a_drawing_without_custom_data_is_written_as_before` | | ✗ | the writer keeps DIMASSOC/MATERIAL in CADADDY_KEEP (no encoder) |
| `codepages::pre_2007_dwg_text_decodes_through_the_bridge`, `dxf_versions::dwg_at_every_version_reads_back` | ✗ | ✗ | pre-2007 strings are read as Latin-1, not in the file's code page |
| `dwg_header_vars::header_settings_round_trip_through_dwg` | ✗ | | $ANGBASE (and angles like it) taken as degrees: DWG stores radians |
| `dwg_roundtrip_losses::the_current_dimension_style_survives…` | | ✗ | DIMSCALE written 0 in the header when the drawing doesn't set it |
| `dwg_roundtrip_losses::mtext_background_masks_survive_dxf_and_dwg` | ✗ | | the mask colour's index (63) read as ByBlock |

### Entities the codec doesn't decode are kept

A native read keeps every entity object it doesn't decode (ACAD_TABLE, MESH, LIGHT, HELIX,
ARC_DIMENSION, SHAPE, OLE2FRAME, the underlays, proxies, other programs' classes, and any entity whose
data is damaged or in a form not read) in the drawing as it was stored: its handle, type, owner
and layer, the references its common data names, and the object's bytes
(`cadaddy_dwgcodec::entities::raw_entity`; `ReadReport::kept` lists them). The read note says "kept
as-is, not editable"; nothing is left out. The writer writes such an object back as an object, as
it was, when it is of a fixed type and the file is of the same version from R2004 on, and keeps
every other (a custom class, another version, R2000) in the CADADDY_KEEP dictionary, which a read
puts back. Test: `io/tests/dwg_native_raw_keep.rs` (a custom class's entity, a REGION, a MESH and
a LIGHT, in every version).
| `tests::gradient_hatch_roundtrips_through_dwg` | ✗ | ✗ | a gradient's index colours (63 rather than 421) |
| `hatch_exact_edges::elliptical_and_spline_edges_roundtrip_in_dwg` | ✗ | | an elliptical edge's angles (degrees vs radians) |
| `attrib_modes::modes_survive_dxf_and_dwg` | | ✗ | ATTRIB/ATTDEF lock-position bit (R2007+) not written |
| `tests::damaged_dwg_opens_partially_and_says_what_it_left_out` | ✗ | ✗ | a damaged file goes to the bridge whole (the codec stops at the first bad object) |

Fixed while making this list (Q203): multileader styles (decoded and encoded, field order per
§20.4.87), viewport numbers from the layout's order, the DWG code page as `$DWGCODEPAGE`, block
records' names, xref paths and flags, extended-data points (1021/1031), extended-data handles
(8 bytes, high byte first: observed), DIMPOST with text around `<>`, a spline with fit and control
points (fit data kept), the writer's table controls (a set, not a scan per entry), and the keep
dictionary's read-back (one pass, not one per record).

## Timings

Release build, 100k objects of the synthetic corpus (seed 1), DWG 2018:

| | save | open |
|---|---|---|
| bridge | 2.31 s | 2.37 s |
| CADaddy's codec | 2.37 s | 1.45 s |

Measured at 500k (505,562 objects, seed 1, release, a Linux x86-64 build server that is about twice as
slow as the Mac above at 100k; `cargo xtask corpus synthetic --sizes 100000,500000 --seed 1`):

| | 100k save | 500k save | ratio | 100k open | 500k open | ratio |
|---|---|---|---|---|---|---|
| bridge (default) | 4.66 s | 50.90 s | 10.9x | 5.21 s | 61.74 s | 11.8x |
| CADaddy's codec (`CADADDY_DWG=native`) | 8.07 s | 35.39 s | 4.4x | 5.22 s | 25.69 s | 4.9x |

The codec grows about linearly; the bridge didn't: 5x the objects cost about 11x the time. Opening
went through acadrust's `extension_dictionary_handle`, which, for a table record with no extension
dictionary (most block records: every dimension and anonymous block has one), scans every object in
the drawing: block records x objects, all of it in the DXF writer's `BLOCK_RECORD` table.

Since Q6858 the bridge answers that question for every table record before the DXF writer asks
(`answer_record_dictionaries` in `crates/dwg`: one pass over the objects, and a handle that is not in
the file for each record without a dictionary, which the writer leaves out as it does any such
handle). The DXF is the same byte for byte (checked on 379 DWG files of acadrust's and CADaddy's
test sets, and by `records_answered_ahead_write_the_same_dxf`). Saving gives an INSERT's attributes
their entity mode before acadrust's DWG writer searches the block records for their owner
(`attribute_entity_modes`; the DWG is the same byte for byte, 372 files).
`crates/dwg/tests/open_scaling.rs` fails on a conversion that grows faster than the drawing.

After it, on a second Linux x86-64 build server (release, seed 1,
`cargo xtask corpus synthetic --sizes 100000,250000,500000 --seed 1 --strict`):

| | 100k save | 500k save | ratio | 100k open | 500k open | ratio |
|---|---|---|---|---|---|---|
| bridge before | 3.18 s | 30.16 s | 9.5x | 3.60 s | 37.90 s | 10.5x |
| bridge (default) | 2.92 s | 23.34 s | 8.0x | 2.66 s | 13.23 s | 5.0x |
| CADaddy's codec (`CADADDY_DWG=native`) | 5.20 s | 26.39 s | 5.1x | 3.76 s | 18.70 s | 5.0x |

Opening through the bridge is now linear and faster than the codec at 500k. Saving still isn't:
acadrust 0.6.5's DWG writer finds each entity's mode by searching the block records for its owner
whenever the entity doesn't carry one, and its BLOCK/ENDBLK markers, SEQENDs and polyline vertices
never do (it builds them as it writes, out of CADaddy's reach), so the save is still markers and
SEQENDs x block records: `--strict` flags the bridge save (8.0x). acadrust 0.6.7 looks the mode up
once per owner ("Entity mode is looked up once per owner"); moving to it (0.6.7 changes some APIs and
angle and name handling) removes the rest. The Mac 500k numbers are measured by the Mac gate; the
budget file fails `--strict` runs on a 500k/100k ratio over 7 and, on macOS arm64, a 500k bridge open
over 15 s.

The target (a 500k-object plan opens and saves in under 3 s) isn't met by either yet. The codec's next
steps there: encode and decode in parallel, and read DIMASSOC so the keep dictionary isn't needed.
