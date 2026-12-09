//! Estimate and takeoff: BOM, quantities, prices, bids, pull lists, schedules.
//!
//! Each module is one former top-level test file and keeps its name, so
//! `cargo test -p cadaddy-engine <file>::` still selects that file's tests. Every module of
//! this program shares one process: a test file that changes process-wide state (IoHooks other than
//! this program's, environment variables, the current folder, global hooks) stays a top-level file.

#[allow(dead_code)]
#[path = "../helper.rs"]
mod helper;

mod attribution;
mod automation_takeoff;
mod bom_device_edits;
mod bom_user_types;
mod count_table_scale;
mod data_extraction;
mod door_schedule_headers;
mod door_schedule_rows;
mod estimate_hotel;
mod finishes_takeoff;
mod jobbom;
mod loadcalc;
mod mepqty;
mod pipe_horizontal_vertical;
mod procure;
mod pubcost;
mod pulllist;
mod schedarith;
mod schedules3d;
mod takeoff_device_lines;
mod takeoff_follows_elements;
mod takeoff_mep_handles;
mod takeoff_shared_spot;
mod valueeng;
mod window_types;
mod xlsx_link;
