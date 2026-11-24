//! DXF round trips: entities, tables, objects, annotation, blocks and their properties.
//!
//! Each module is one former top-level test file and keeps its name, so
//! `cargo test -p cadaddy-io <file>::` still selects that file's tests. Every module of this
//! program shares one process: a test file that changes process-wide state stays a top-level file.

mod angle_header;
mod annotative_orientation;
mod annotative_roundtrip;
mod assoc_array_roundtrip;
mod attrib_modes;
mod attrib_props;
mod b4polish;
mod block_expansion;
mod closed_spline;
mod codepages;
mod dim_block_resave_roundtrip;
mod dim_block_text;
mod dim_marks_roundtrip;
mod dim_vars_2_roundtrip;
mod dimassoc_angular_radial;
mod dimstyle_vars_roundtrip;
mod drafting_spacing;
mod dxf_dyn_copy_anonymous;
mod dxf_versions;
mod dynblock_read;
mod entity_props_roundtrip;
mod exchange3d;
mod exchange_others;
mod fields_dxf;
mod followups_626;
mod fuzz_smoke;
mod groups_roundtrip;
mod handles_kept;
mod hatch_assoc_roundtrip;
mod hatch_exact_edges;
mod hatch_pattern_def;
mod headernan;
mod helix_roundtrip;
mod hidden_objects_roundtrip;
// The IFC seeds the `fuzz` example uses too (a WALLGEN-style building written by `write_ifc`).
#[path = "../../../examples/common/ifc_seed.rs"]
mod ifc_seed;
mod layer_filters_roundtrip;
mod layout_image_origin_roundtrip;
mod leader_vertex_elevation;
mod linetype_shapes_roundtrip;
mod materials_roundtrip;
mod mesh_roundtrip;
mod mleader_content;
mod mleader_roots_roundtrip;
mod mleader_roundtrip;
mod mline_roundtrip;
mod model_layout_plot_type;
mod mtext_caret_spaces;
mod mtext_columns_roundtrip;
mod mtext_embedded_object;
mod mtext_line_spacing;
mod multiline_attributes;
mod paperview_marker;
mod passthrough_image_roundtrip;
mod r12_dxf;
mod region_exact_edges;
mod region_roundtrip;
mod roundtrip_audit;
mod skipped_records;
mod solids_dxf;
mod sortents;
mod spline_fit_data;
mod split_entities_section;
mod style_typeface;
mod surfaces_dxf;
mod table_cellstyle_roundtrip;
mod table_fields_roundtrip;
mod tables_objects_roundtrip;
mod text_carets_roundtrip;
mod text_left_justify;
mod tolerance_roundtrip;
mod user_lin_pat_roundtrip;
mod view_tables_roundtrip;
mod view_target;
mod view_twist_one_turn;
mod viewport_clip_roundtrip;
mod vport_twist_roundtrip;
mod wipeout_frame;
mod xclip_roundtrip;
mod xref_roundtrip;
