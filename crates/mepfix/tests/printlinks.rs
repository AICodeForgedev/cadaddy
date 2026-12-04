//! The print set's links on the made-up set of [`cadaddy_mepfix::linkset`]: read straight off its
//! drawings, and printed to PDF and imported page by page as a job reads them.

use cadaddy_mepfix::linkset;
use cadaddy_mepfix::printlinks::{self, LinkPage, SetSheet, SheetLinks};

fn the_set() -> (Vec<SetSheet>, Vec<LinkPage>) {
    let sheets = linkset::sheets();
    let pages = linkset::drawings()
        .iter()
        .map(|(n, d)| LinkPage { sheet: sheets.iter().find(|s| s.number == *n).cloned().unwrap_or_default(), read: printlinks::read_page(d, n) })
        .collect();
    (sheets, pages)
}

fn links() -> SheetLinks {
    let (sheets, pages) = the_set();
    printlinks::link_set(&sheets, &pages)
}

#[test]
fn every_callout_resolves_but_the_broken_one() {
    let l = links();
    let got: Vec<(String, String, String, String, bool)> =
        l.callouts.iter().map(|c| (c.on_sheet.clone(), c.kind.clone(), c.detail.clone(), c.target_sheet.clone(), c.resolved)).collect();
    let want: Vec<(String, String, String, String, bool)> = [
        ("E-1", "enlarged_plan", "1", "E-3", true),
        ("E-1", "detail_bubble", "2", "E-4", true),
        ("E-1", "detail_bubble", "5", "E-9", false),
        ("E-1", "discipline_ref", "", "A", true),
        ("E-1", "sheet_ref", "", "E-4", true),
        ("E-1", "match_line", "", "E-2", true),
        ("E-2", "match_line", "", "E-1", true),
    ]
    .iter()
    .map(|(a, b, c, d, e)| (a.to_string(), b.to_string(), c.to_string(), d.to_string(), *e))
    .collect();
    let mut got_sorted = got.clone();
    got_sorted.sort();
    let mut want_sorted = want.clone();
    want_sorted.sort();
    assert_eq!(got_sorted, want_sorted, "{got:#?}");
    assert_eq!(l.resolved, 6);
    assert_eq!(l.resolved_pct, 0.857);
    assert_eq!(l.unresolved.len(), 1);
    assert_eq!((l.unresolved[0].on_sheet.as_str(), l.unresolved[0].target_sheet.as_str(), l.unresolved[0].detail.as_str()), ("E-1", "E-9", "5"));
    // The details the bubbles name are on their sheets.
    let detail = l.callouts.iter().find(|c| c.detail == "2").map(|c| c.detail_found);
    assert_eq!(detail, Some(Some(true)));
    // View-number bubbles (each view title's own) are not links.
    assert!(l.callouts.iter().all(|c| c.on_sheet != "E-3" && c.on_sheet != "E-4"), "{:#?}", l.callouts);
    assert_eq!(l.sheets.len(), 6);
}

/// A round table holding a keynote number and a circuit lettered small, `GFCI` over a circuit
/// label, and a fixture's mark over its circuit with no divider drawn between them are no
/// bubbles: E-1 reads the same callouts with them as without.
#[test]
fn lettering_in_a_round_table_or_a_mark_over_a_circuit_is_no_bubble() {
    let bubbles = |d: &cadaddy_doc::Drawing| -> Vec<(String, String, String)> {
        let mut v: Vec<(String, String, String)> =
            printlinks::read_page(d, "E-1").callouts.iter().map(|c| (c.kind.clone(), c.detail.clone(), c.target_sheet.clone())).collect();
        v.sort();
        v
    };
    let plain = bubbles(&linkset::drawings().into_iter().find(|(n, _)| *n == "E-1").map(|(_, d)| d).unwrap_or_default());
    let with = bubbles(&linkset::e1_with_lookalikes());
    assert_eq!(with, plain);
    assert!(plain.iter().any(|(_, d, t)| d == "2" && t == "E-4"), "{plain:?}");
}

#[test]
fn the_enlarged_plan_registers_into_its_boundary_and_its_devices_count_once() {
    let l = links();
    assert_eq!(l.enlarged.len(), 1, "{:#?}", l.enlarged);
    let e = &l.enlarged[0];
    assert_eq!((e.overall_sheet.as_str(), e.sheet.as_str(), e.detail.as_str(), e.level.as_str()), ("E-1", "E-3", "1", "1"));
    assert!(e.registered);
    assert_eq!(e.method, "grids");
    assert_eq!(e.scale, Some(2.0));
    assert_eq!(e.boundary, Some([7.5, 3.5, 16.5, 12.5]));
    assert_eq!(e.devices, 5);
    assert_eq!(e.overall_ignored, 3);
    assert_eq!(l.enlarged_registered, 1);
    assert_eq!(l.double_counted, 0);
    // Level 1: E-1's 7 outside the core, E-2's 4, the enlarged plan's 5.
    assert_eq!(l.levels.len(), 1, "{:#?}", l.levels);
    assert_eq!(l.levels[0].devices, 16);
    assert_eq!(l.levels[0].sheets, vec!["E-1".to_string(), "E-2".to_string()]);
}

#[test]
fn the_match_line_stitches_one_level() {
    let l = links();
    assert_eq!(l.match_lines.len(), 1, "{:#?}", l.match_lines);
    let m = &l.match_lines[0];
    assert_eq!(m.sheets, ["E-1".to_string(), "E-2".to_string()]);
    assert_eq!(m.level, "1");
    assert!(m.stitched);
    assert_eq!(m.offset, Some([14.0, 0.0]));
    assert!(l.levels[0].stitched);
}

#[test]
fn the_detail_height_lands_on_the_device_its_bubble_points_from() {
    let l = links();
    assert_eq!(l.facts.len(), 1, "{:#?}", l.facts);
    let f = &l.facts[0];
    assert_eq!((f.on_sheet.as_str(), f.target_sheet.as_str(), f.detail.as_str(), f.kind.as_str()), ("E-1", "E-4", "2", "mounting_height"));
    assert_eq!(f.value_ft, 1.5);
    assert_eq!(f.applied_to.len(), 1);
    assert_eq!(f.applied_to[0]["tag"], "F");
}

/// Without the enlarged sheet's registration the overall plan's copy would count: a set whose
/// enlarged plan names no grid and draws no boundary is reported unregistered, never silently
/// added twice.
#[test]
fn an_enlarged_plan_that_cannot_be_placed_is_reported_unregistered() {
    let (sheets, mut pages) = the_set();
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        for v in &mut p.read.views {
            v.grid_x.clear();
            v.grid_y.clear();
        }
    }
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read.boxes.clear();
        for c in &mut p.read.callouts {
            c.boundary = None;
        }
    }
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(!e.registered, "{e:#?}");
    assert_eq!(e.overall_sheet, "E-1");
    assert_eq!(l.enlarged_registered, 0);
}

/// The same set printed to PDF and imported page by page, as `printset.links` reads a job.
fn printed_set() -> (Vec<SetSheet>, Vec<LinkPage>) {
    let sheets = linkset::sheets();
    let pages = linkset::drawings()
        .iter()
        .map(|(n, d)| {
            let pdf = linkset::print(d).unwrap_or_else(|e| panic!("{n}: {e}"));
            let (page, _) = cadaddy_io::pdf_read::read_json(&pdf, &serde_json::json!({"page": 1, "images": false, "fills": "merge"}))
                .unwrap_or_else(|e| panic!("{n}: {e}"));
            LinkPage { sheet: sheets.iter().find(|s| s.number == *n).cloned().unwrap_or_default(), read: printlinks::read_page(&page, n) }
        })
        .collect();
    (sheets, pages)
}

/// Printed and imported, the pages come back at their own scale notes (E-1 and E-2 at 1/8",
/// E-3 at 1/4": building inches on every sheet), the bubbles' circles taken for lettering by the
/// import and the text doubled (hidden text and strokes read back): the links come out the same.
#[test]
fn a_printed_set_links_the_same_way() {
    let (sheets, pages) = printed_set();
    let l = printlinks::link_set(&sheets, &pages);
    let mut got: Vec<(String, String, String, String, bool)> =
        l.callouts.iter().map(|c| (c.on_sheet.clone(), c.kind.clone(), c.detail.clone(), c.target_sheet.clone(), c.resolved)).collect();
    got.sort();
    let mut want: Vec<(String, String, String, String, bool)> = [
        ("E-1", "detail_bubble", "2", "E-4", true),
        ("E-1", "detail_bubble", "5", "E-9", false),
        ("E-1", "discipline_ref", "", "A", true),
        ("E-1", "enlarged_plan", "1", "E-3", true),
        ("E-1", "match_line", "", "E-2", true),
        ("E-1", "sheet_ref", "", "E-4", true),
        ("E-2", "match_line", "", "E-1", true),
    ]
    .iter()
    .map(|(a, b, c, d, e)| (a.to_string(), b.to_string(), c.to_string(), d.to_string(), *e))
    .collect();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(l.unresolved.len(), 1);
    let e = &l.enlarged[..];
    assert_eq!(e.len(), 1, "{e:#?}");
    let e = &e[0];
    assert_eq!((e.overall_sheet.as_str(), e.sheet.as_str(), e.detail.as_str(), e.level.as_str()), ("E-1", "E-3", "1", "1"));
    assert!(e.registered);
    assert_eq!(e.method, "grids");
    // Both sheets in building inches: one to one.
    assert_eq!(e.scale, Some(1.0));
    assert_eq!(e.boundary, Some([7.5 * 96.0, 3.5 * 96.0, 16.5 * 96.0, 12.5 * 96.0]));
    assert_eq!((e.devices, e.overall_ignored), (5, 3));
    assert_eq!(l.double_counted, 0);
    assert_eq!(l.levels.len(), 1);
    assert_eq!(l.levels[0].devices, 16);
    assert!(l.levels[0].stitched);
    assert_eq!(l.match_lines.len(), 1);
    assert_eq!(l.match_lines[0].offset, Some([14.0 * 96.0, 0.0]));
    assert_eq!(l.facts.len(), 1);
    assert_eq!(l.facts[0].value_ft, 1.5);
    assert_eq!(l.facts[0].applied_to.first().map(|a| a["tag"].clone()), Some(serde_json::json!("F")));
}

/// The set with E-3 drawn by `e3` in place of its own.
fn with_e3(e3: cadaddy_doc::Drawing) -> (Vec<SetSheet>, Vec<LinkPage>) {
    let (sheets, mut pages) = the_set();
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        p.read = printlinks::read_page(&e3, "E-3");
    }
    (sheets, pages)
}

/// A view titled with its level but no scale line under it is still a view, and still the
/// enlarged plan.
#[test]
fn an_enlarged_view_without_a_scale_line_is_found_by_its_title() {
    let (sheets, pages) = with_e3(linkset::enlarged_sheet(Some(("ENLARGED FIRST FLOOR CORE PLAN", false))));
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!(l.enlarged.len(), 1, "{:#?}", l.enlarged);
    let e = &l.enlarged[0];
    assert_eq!((e.detail.as_str(), e.level.as_str(), e.overall_sheet.as_str()), ("1", "1", "E-1"));
    assert!(e.registered);
    assert_eq!((e.devices, e.overall_ignored), (5, 3));
}

/// An enlarged-plan sheet whose view has no title: its plan is the sheet's biggest block, and
/// with no callout pointing at it the overall plan is the one sharing its grid lines.
#[test]
fn an_untitled_enlarged_plan_finds_its_overall_plan_by_the_grid() {
    let (sheets, mut pages) = with_e3(linkset::enlarged_sheet(None));
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read.callouts.retain(|c| c.target_sheet != "E-3");
    }
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!(l.enlarged.len(), 1, "{:#?}", l.enlarged);
    let e = &l.enlarged[0];
    assert_eq!((e.sheet.as_str(), e.overall_sheet.as_str(), e.level.as_str(), e.method.as_str()), ("E-3", "E-1", "1", "grids"));
    // The only view of a sheet that numbers none is its view 1.
    assert_eq!(e.detail, "1");
    assert!(e.registered);
    assert_eq!(e.scale, Some(2.0));
    // No box to go by: the boundary is the enlarged plan's own outline, placed by the grid.
    let b = e.boundary.unwrap_or_default();
    for (got, want) in b.iter().zip([8.0, 4.0, 16.0, 12.0]) {
        assert!((got - want).abs() < 0.1, "{b:?}");
    }
    assert_eq!((e.devices, e.overall_ignored), (5, 3));
    assert_eq!(l.double_counted, 0);
}

/// A core plan an open corridor splits into two blocks of linework, titled under its lower
/// block only, is one view (Q6549): the devices of its upper part are its own, counted, and
/// placed by its registration like the rest, never left on a sheet that lines up with nothing.
#[test]
fn an_enlarged_plan_split_by_a_corridor_is_one_view_with_all_its_devices() {
    let e3 = linkset::enlarged_sheet_split();
    let read = printlinks::read_page(&e3, "E-3");
    let core = read.views.iter().find(|v| v.number == "1").and_then(|v| v.region);
    assert!(core.is_some_and(|r| r[1] < 4.0 && r[3] >= 20.0), "{:#?}", read.views);
    let (sheets, pages) = with_e3(e3);
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!(l.enlarged.len(), 1, "{:#?}", l.enlarged);
    let e = &l.enlarged[0];
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.overall_sheet.as_str(), e.method.as_str(), e.scale), ("E-1", "grids", Some(2.0)));
    assert_eq!((e.devices, e.overall_ignored), (5, 3), "{e:#?}");
    // The upper part's devices land in the boundary on E-1 like the lower part's.
    for (on_e3, on_e1) in [([10.0, 14.0], [11.0, 9.0]), ([18.0, 19.0], [15.0, 11.5])] {
        let at = e.place(on_e3).unwrap_or_default();
        assert!((at[0] - on_e1[0]).abs() < 1e-6 && (at[1] - on_e1[1]).abs() < 1e-6, "{at:?}");
    }
}

/// The devices of one enlarged plan, as a reader of the JSON answer finds them: the entries
/// whose `on_sheet` is the enlarged sheet and whose `detail` is its view number.
fn devices_of(l: &SheetLinks, sheet: &str, detail: &str) -> u64 {
    let v = serde_json::to_value(l).expect("json");
    v["enlarged"]
        .as_array()
        .expect("enlarged")
        .iter()
        .filter(|e| e["on_sheet"] == sheet && e["detail"] == detail)
        .filter_map(|e| e["devices"].as_u64())
        .sum()
}

/// In the answer, an enlarged plan is named by its own sheet and view (`on_sheet` E-3, detail 1)
/// and `target_sheet` is the overall plan it registers on.
#[test]
fn an_enlarged_plan_is_named_by_its_own_sheet_and_view() {
    let l = links();
    let v = serde_json::to_value(&l).expect("json");
    let e = &v["enlarged"][0];
    assert_eq!((e["on_sheet"].as_str(), e["target_sheet"].as_str(), e["detail"].as_str()), (Some("E-3"), Some("E-1"), Some("1")), "{e:#}");
    assert_eq!(devices_of(&l, "E-3", "1"), 5);
    assert_eq!(devices_of(&l, "E-1", "1"), 0);
}

/// A sheet that comes twice in the set (two PDFs of the same sheet) is one enlarged plan, and its
/// devices count once.
#[test]
fn an_enlarged_sheet_printed_twice_counts_once() {
    let (sheets, mut pages) = the_set();
    let again: Vec<LinkPage> = linkset::drawings()
        .iter()
        .filter(|(n, _)| *n == "E-3")
        .map(|(n, d)| LinkPage { sheet: sheets.iter().find(|s| s.number == *n).cloned().unwrap_or_default(), read: printlinks::read_page(d, n) })
        .collect();
    assert_eq!(again.len(), 1);
    pages.extend(again);
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!(l.enlarged.len(), 1, "{:#?}", l.enlarged);
    assert_eq!(devices_of(&l, "E-3", "1"), 5);
    assert_eq!(l.double_counted, 0);
}

/// An enlarged sheet whose main plan is titled by its area alone beside small titled enlarged
/// views: the main plan is still view 1, with its own devices only, registered on the overall
/// plan; the small views keep theirs. Whether the reader finds its title (a scale line under it)
/// or not (title and scale on one line, no level named).
#[test]
fn the_main_plan_beside_titled_details_is_view_1() {
    for scale_line in [false, true] {
        main_plan_is_view_1(scale_line);
    }
}

fn main_plan_is_view_1(scale_line: bool) {
    let (sheets, pages) = with_e3(linkset::enlarged_sheet_with_details(scale_line));
    let l = printlinks::link_set(&sheets, &pages);
    let mut got: Vec<(String, usize)> = l.enlarged.iter().map(|e| (e.detail.clone(), e.devices)).collect();
    got.sort();
    assert_eq!(got, vec![("1".to_string(), 5), ("4".to_string(), 2), ("5".to_string(), 2)], "{:#?}", l.enlarged);
    assert_eq!(devices_of(&l, "E-3", "1"), 5);
    let core = l.enlarged.iter().find(|e| e.detail == "1").expect("view 1");
    assert_eq!((core.overall_sheet.as_str(), core.level.as_str()), ("E-1", "1"));
    assert!(core.registered, "{core:#?}");
    assert_eq!(core.overall_ignored, 3);
    assert!(core.title.contains("COMMON AREA CORE"), "{core:#?}");
    // Its number bubble names the view; it is not a link to the sheet itself.
    assert!(!l.callouts.iter().any(|c| c.on_sheet == "E-3" && c.target_sheet == "E-3" && c.detail == "1"), "{:#?}", l.callouts);
    assert_eq!(l.double_counted, 0);
}

/// The same sheet printed and imported (its circles taken for lettering, its text doubled): view
/// 1 is still the main plan with its own five devices.
#[test]
fn the_printed_main_plan_beside_titled_details_is_view_1() {
    let (sheets, mut pages) = printed_set();
    let pdf = linkset::print(&linkset::enlarged_sheet_with_details(false)).unwrap_or_else(|e| panic!("E-3: {e}"));
    let (page, _) = cadaddy_io::pdf_read::read_json(&pdf, &serde_json::json!({"page": 1, "images": false, "fills": "merge"}))
        .unwrap_or_else(|e| panic!("E-3: {e}"));
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        p.read = printlinks::read_page(&page, "E-3");
    }
    let l = printlinks::link_set(&sheets, &pages);
    let mut got: Vec<(String, usize)> = l.enlarged.iter().map(|e| (e.detail.clone(), e.devices)).collect();
    got.sort();
    assert_eq!(got, vec![("1".to_string(), 5), ("4".to_string(), 2), ("5".to_string(), 2)], "{:#?}", l.enlarged);
    let core = l.enlarged.iter().find(|e| e.detail == "1").expect("view 1");
    assert_eq!(core.overall_sheet, "E-1");
    assert!(core.registered, "{core:#?}");
    assert_eq!(core.overall_ignored, 3);
    assert_eq!(l.double_counted, 0);
}

/// A schedule on another sheet lists that sheet's types only: the power marks on the enlarged
/// plan and the overall plans still count, as each sheet's own legends say.
#[test]
fn another_sheets_schedule_does_not_drop_the_enlarged_plans_devices() {
    let before = links();
    let (mut sheets, mut pages) = the_set();
    let e5 = SetSheet {
        number: "E-5".into(),
        title: "FIRST FLOOR LIGHTING PLAN".into(),
        discipline: "E".into(),
        sheet_type: "plan".into(),
        level: "1".into(),
    };
    sheets.push(e5.clone());
    let read = printlinks::read_page(&linkset::lighting_sheet(), "E-5");
    assert!(read.legend_types.contains("L1") && !read.legend_types.contains("A"), "{:?}", read.legend_types);
    pages.push(LinkPage { sheet: e5, read });
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!(devices_of(&l, "E-3", "1"), 5, "{:#?}", l.enlarged);
    assert_eq!(l.enlarged[0].overall_ignored, 3);
    assert_eq!(l.double_counted, 0);
    // The level: what it was, plus the lighting plan's two fixtures.
    let level = |l: &SheetLinks| l.levels.iter().find(|v| v.level == "1").map(|v| v.devices);
    assert_eq!(level(&l), level(&before).map(|n| n + 2));
}

/// Lettering added to one of the set's drawings (plan text, 0.1 high).
fn letter(d: &mut cadaddy_doc::Drawing, v: &str, at: [f64; 2]) {
    let t = cadaddy_doc::Text {
        insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
        align_pt: None,
        height: 0.1,
        value: v.into(),
        rotation: 0.0,
        width_factor: 1.0,
        oblique: 0.0,
        style: "Standard".into(),
        halign: cadaddy_doc::HAlign::default(),
        valign: cadaddy_doc::VAlign::default(),
    };
    let common = cadaddy_doc::Common { layer: "PEN-1".into(), ..cadaddy_doc::Common::default() };
    d.add(&cadaddy_doc::Space::Model, common, cadaddy_doc::EntityKind::Text(t)).expect("text");
}

/// The set with the core's room and door numbers lettered on both E-1 and the enlarged E-3, and
/// neither grid lines on E-3's view nor a boundary box on E-1 to place it by.
fn tagged_set() -> (Vec<SetSheet>, Vec<LinkPage>) {
    let sheets = linkset::sheets();
    // E-3 (twice the scale) onto E-1: x' = x/2 + 6, y' = y/2 + 2 (their shared grid lines).
    let numbers = [("101", [7.0, 7.0]), ("102", [15.0, 7.0]), ("103", [7.0, 15.0]), ("104", [15.0, 15.0]), ("101A", [11.5, 9.0])];
    let pages = linkset::drawings()
        .into_iter()
        .map(|(n, mut d)| {
            if n == "E-3" {
                for (t, p) in numbers {
                    letter(&mut d, t, p);
                }
            }
            if n == "E-1" {
                for (t, p) in numbers.iter().take(4) {
                    letter(&mut d, t, [p[0] / 2.0 + 6.0, p[1] / 2.0 + 2.0]);
                }
                // A number E-3 doesn't print, and a sheet number in a bubble's place.
                letter(&mut d, "110", [3.0, 3.0]);
            }
            let mut read = printlinks::read_page(&d, n);
            if n == "E-3" {
                for v in read.views.iter_mut().chain(read.whole.as_mut()) {
                    v.grid_x.clear();
                    v.grid_y.clear();
                }
            }
            if n == "E-1" {
                read.boxes.clear();
                read.dash_boxes.clear();
                for c in &mut read.callouts {
                    c.boundary = None;
                }
            }
            LinkPage { sheet: sheets.iter().find(|s| s.number == n).cloned().unwrap_or_default(), read }
        })
        .collect();
    (sheets, pages)
}

#[test]
fn an_enlarged_plan_with_no_grid_or_box_registers_by_the_tags_it_shares() {
    let (sheets, pages) = tagged_set();
    let e3 = pages.iter().find(|p| p.sheet.number == "E-3").expect("E-3");
    assert!(e3.read.tags.iter().any(|t| t.0 == "101A"), "{:?}", e3.read.tags);
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.method.as_str(), e.overall_sheet.as_str(), e.matched_tags), ("tags", "E-1", 4), "{e:#?}");
    // Paper units here: the error left is the lettering's own offset (the same size of letters
    // at two scales), well under a tag's size.
    assert!(e.residual.is_some_and(|r| r < 0.1), "{e:#?}");
    assert_eq!(e.scale, Some(2.0));
    // Its devices count once: the overall plan's 3 copies in its outline are left out.
    assert_eq!((e.devices, e.overall_ignored), (5, 3), "{e:#?}");
    assert_eq!(l.double_counted, 0);
    let at = e.place([6.0, 6.0]).expect("placed");
    assert!((at[0] - 9.0).abs() < 0.1 && (at[1] - 5.0).abs() < 0.1, "{at:?}");
}

#[test]
fn a_turned_enlarged_plan_registers_by_its_tags_with_its_rotation() {
    let (sheets, mut pages) = tagged_set();
    // Turn everything E-3 shows by 90° about the origin and move it (a plan drawn turned on its
    // sheet): (x, y) -> (-y + 40, x + 3).
    let turn = |p: [f64; 2]| [-p[1] + 40.0, p[0] + 3.0];
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        for t in &mut p.read.tags {
            t.1 = turn(t.1);
        }
        for dv in &mut p.read.devices {
            dv.at = turn(dv.at);
        }
        for v in p.read.views.iter_mut().chain(p.read.whole.as_mut()) {
            if let Some(r) = v.region {
                let (a, b) = (turn([r[0], r[1]]), turn([r[2], r[3]]));
                v.region = Some([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
            }
        }
    }
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(e.registered && e.method == "tags", "{e:#?}");
    assert_eq!(e.rotation_deg, Some(-90.0), "{e:#?}");
    assert!(e.residual.is_some_and(|r| r < 0.1), "{e:#?}");
    let at = e.place(turn([6.0, 6.0])).expect("placed");
    assert!((at[0] - 9.0).abs() < 0.1 && (at[1] - 5.0).abs() < 0.1, "{at:?}");
    assert_eq!(e.devices, 5);
}

/// The tagged set with E-3's numbers turned `deg` about its corner.
fn turned_tags(deg: f64) -> SheetLinks {
    let (sheets, mut pages) = tagged_set();
    let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        for t in &mut p.read.tags {
            t.1 = [c * t.1[0] - s * t.1[1], s * t.1[0] + c * t.1[1]];
        }
    }
    printlinks::link_set(&sheets, &pages)
}

#[test]
fn a_few_tags_turned_off_square_register_an_enlarged_plan_held_square_or_not_at_all() {
    // Four numbers that agree with a turn of four and a half degrees: the plans of one building
    // are drawn square to each other, so the plan is placed by them held square, unturned.
    let l = turned_tags(4.5);
    let e = &l.enlarged[0];
    assert!(e.registered && e.method == "tags", "{e:#?}");
    assert_eq!(e.rotation_deg, None, "held square: {e:#?}");
    let at = e.place([11.0, 11.0]).expect("placed");
    assert!((at[0] - 11.5).abs() < 1.0 && (at[1] - 7.5).abs() < 1.0, "{at:?}");
    // Turned thirty degrees, no three agree held square: not placed by its tags.
    let l = turned_tags(30.0);
    let e = &l.enlarged[0];
    assert!(!(e.registered && e.method == "tags"), "{e:#?}");
}

/// A wall line added to one of the set's drawings.
fn wall(d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2]) {
    let l = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a[0], a[1], 0.0), b: cadaddy_geom::Vec3::new(b[0], b[1], 0.0) };
    let common = cadaddy_doc::Common { layer: "PEN-2".into(), ..cadaddy_doc::Common::default() };
    d.add(&cadaddy_doc::Space::Model, common, cadaddy_doc::EntityKind::Line(l)).expect("line");
}

/// The set with the floor's walls drawn on E-1 and the core's on E-3 (at twice the scale), and
/// nothing else to place E-3 by: no grid lines read on its view, no tags, no boundary box.
fn walled_set() -> (Vec<SetSheet>, Vec<LinkPage>) {
    let sheets = linkset::sheets();
    // E-1's walls (E-1 units): the outline, a corridor, rooms of unequal widths, the core's
    // rooms (x 8..16, y 4..12, split at 12 and 8) with a closet.
    let mut floor: Vec<[[f64; 2]; 2]> = vec![
        [[1.0, 1.0], [18.0, 1.0]],
        [[18.0, 1.0], [18.0, 14.0]],
        [[18.0, 14.0], [1.0, 14.0]],
        [[1.0, 14.0], [1.0, 1.0]],
        [[1.0, 2.5], [7.0, 2.5]],
        [[3.3, 1.0], [3.3, 2.5]],
        [[5.1, 1.0], [5.1, 2.5]],
        [[1.0, 13.0], [8.0, 13.0]],
        [[2.6, 13.0], [2.6, 14.0]],
        [[16.7, 1.0], [16.7, 4.0]],
    ];
    let core = [
        [[8.0, 4.0], [16.0, 4.0]],
        [[16.0, 4.0], [16.0, 12.0]],
        [[16.0, 12.0], [8.0, 12.0]],
        [[8.0, 12.0], [8.0, 4.0]],
        [[12.0, 4.0], [12.0, 12.0]],
        [[8.0, 8.0], [16.0, 8.0]],
        [[13.1, 9.5], [14.6, 9.5]],
        [[14.6, 9.5], [14.6, 12.0]],
        [[9.0, 4.0], [9.0, 5.3]],
    ];
    floor.extend(core);
    // E-1 → E-3: x' = 2(x − 6), y' = 2(y − 2) (the inverse of the shared grid lines' fit).
    let to_e3 = |p: [f64; 2]| [2.0 * (p[0] - 6.0), 2.0 * (p[1] - 2.0)];
    let pages = linkset::drawings()
        .into_iter()
        .map(|(n, mut d)| {
            if n == "E-1" {
                for s in &floor {
                    wall(&mut d, s[0], s[1]);
                }
            }
            if n == "E-3" {
                for s in &core {
                    wall(&mut d, to_e3(s[0]), to_e3(s[1]));
                }
            }
            let mut read = printlinks::read_page(&d, n);
            if n == "E-3" {
                for v in read.views.iter_mut().chain(read.whole.as_mut()) {
                    v.grid_x.clear();
                    v.grid_y.clear();
                }
                read.tags.clear();
            }
            if n == "E-1" {
                read.boxes.clear();
                read.dash_boxes.clear();
                read.tags.clear();
                for c in &mut read.callouts {
                    c.boundary = None;
                }
            }
            LinkPage { sheet: sheets.iter().find(|s| s.number == n).cloned().unwrap_or_default(), read }
        })
        .collect();
    (sheets, pages)
}

#[test]
fn an_enlarged_plan_with_no_grid_tag_or_box_registers_by_the_walls_both_draw() {
    let (sheets, pages) = walled_set();
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.method.as_str(), e.overall_sheet.as_str()), ("lines", "E-1"), "{e:#?}");
    assert!(e.line_coverage.is_some_and(|c| c > 0.6), "{e:#?}");
    assert_eq!(e.scale, Some(2.0));
    // Where E-3's points land: the grid lines' fit.
    for p in [[6.0, 6.0], [20.0, 20.0], [4.0, 12.0]] {
        let at = e.place(p).expect("placed");
        assert!((at[0] - (p[0] / 2.0 + 6.0)).abs() < 0.05 && (at[1] - (p[1] / 2.0 + 2.0)).abs() < 0.05, "{p:?} -> {at:?}");
    }
    // Its devices count once: the overall plan's 3 copies in its outline are left out.
    assert_eq!((e.devices, e.overall_ignored), (5, 3), "{e:#?}");
    assert_eq!(l.double_counted, 0);
}

/// A view printed at another scale than its sheet's, on a sheet read at its own scale note (Q6958:
/// a 3/8" equipment room on a sheet of 1/4" room plans): registered by its walls at that ratio of
/// the overall plan's size. Here a 1/2" view on a sheet read at 1/4" lies at twice a 1/8" plan's
/// size, not the printed scales' four times.
#[test]
fn a_view_at_another_scale_than_its_sheets_registers_by_its_walls_at_that_ratio() {
    let (sheets, mut pages) = walled_set();
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        p.read.scale = 0.25;
        for v in p.read.views.iter_mut().chain(p.read.whole.as_mut()) {
            v.scale_text = Some("1/2\" = 1'-0\"".into());
        }
    }
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.method.as_str(), e.overall_sheet.as_str(), e.scale), ("lines", "E-1", Some(2.0)), "{e:#?}");
    for p in [[6.0, 6.0], [20.0, 20.0]] {
        let at = e.place(p).expect("placed");
        assert!((at[0] - (p[0] / 2.0 + 6.0)).abs() < 0.05 && (at[1] - (p[1] / 2.0 + 2.0)).abs() < 0.05, "{p:?} -> {at:?}");
    }
}

/// Placed by its walls alone, an enlarged plan goes onto the plan of its level its walls agree
/// with most (Q6549): the callout's trade plan leaves out a closet of the core, the level's
/// architectural plan draws every wall of it (drawn 40 units to the right), so it registers there.
#[test]
fn an_enlarged_plan_placed_by_walls_alone_takes_the_plan_whose_walls_agree_most() {
    let (sheets, mut pages) = walled_set();
    let e1 = pages.iter().find(|p| p.sheet.number == "E-1").map(|p| p.read.lines.clone()).unwrap_or_default();
    // A second closet in the core (E-1 units: x 9.5..11, y 6..7.5) the enlarged plan and the
    // architectural plan draw and the trade plan doesn't.
    let seg = |horiz: bool, at: f64, lo: f64, hi: f64| cadaddy_mepfix::linefit::AxisSeg { horiz, at, lo, hi };
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        p.read.lines.extend([seg(true, 8.0, 7.0, 10.0), seg(false, 10.0, 8.0, 11.0)]);
    }
    // The architectural plan: all of the floor's walls, 40 units to the right.
    let scale = pages.iter().find(|p| p.sheet.number == "E-1").map_or(0.0, |p| p.read.scale);
    let mut arch = printlinks::read_page(&cadaddy_doc::Drawing::default(), "A-101");
    arch.scale = scale;
    arch.lines = e1
        .iter()
        .map(|s| {
            let mut t = *s;
            if t.horiz {
                (t.lo, t.hi) = (t.lo + 40.0, t.hi + 40.0);
            } else {
                t.at += 40.0;
            }
            t
        })
        .chain([seg(true, 6.0, 49.5, 51.0), seg(false, 51.0, 6.0, 7.5)])
        .collect();
    pages.push(LinkPage { sheet: sheets.iter().find(|s| s.number == "A-101").cloned().unwrap_or_default(), read: arch });
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.method.as_str(), e.overall_sheet.as_str()), ("lines", "A-101"), "{e:#?}");
    for p in [[6.0, 6.0], [20.0, 20.0]] {
        let at = e.place(p).expect("placed");
        assert!((at[0] - (p[0] / 2.0 + 46.0)).abs() < 0.05 && (at[1] - (p[1] / 2.0 + 2.0)).abs() < 0.05, "{p:?} -> {at:?}");
    }
}

#[test]
fn an_enlarged_plan_whose_walls_lie_nowhere_on_its_plan_stays_unregistered() {
    let (sheets, mut pages) = walled_set();
    // E-1 without the core: its other walls only.
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read.lines.retain(|s| {
            let m = s.mid();
            !(m[0] > 7.9 && m[0] < 16.1 && m[1] > 3.9 && m[1] < 12.1)
        });
    }
    let l = printlinks::link_set(&sheets, &pages);
    let e = &l.enlarged[0];
    assert!(!e.registered, "{e:#?}");
    assert_eq!(l.enlarged_registered, 0);
}

/// A callout bubble the import made a symbol of (its sheet number the symbol's attribute) is
/// still the link to its enlarged plan, and says where it goes: the box it sits on (a numbered
/// note naming the enlarged plans in words doesn't).
#[test]
fn a_bubble_made_a_symbol_still_links_its_enlarged_plan() {
    let (sheets, mut pages) = the_set();
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read = printlinks::read_page(&linkset::e1_symbol_bubble(), "E-1");
    }
    let l = printlinks::link_set(&sheets, &pages);
    let to_e3: Vec<(&str, &str, &str)> = l
        .callouts
        .iter()
        .filter(|c| c.on_sheet == "E-1" && c.target_sheet == "E-3")
        .map(|c| (c.kind.as_str(), c.detail.as_str(), c.target_sheet.as_str()))
        .collect();
    assert!(to_e3.iter().any(|(k, d, _)| *d == "1" && *k != "enlarged_ref"), "{:#?}", l.callouts);
    let e = l.enlarged.iter().find(|e| e.sheet == "E-3").expect("the enlarged plan");
    assert!(e.registered && e.overall_sheet == "E-1", "{e:#?}");
    let b = e.boundary.expect("a boundary");
    let want = [7.5, 3.5, 16.5, 12.5];
    assert!(b.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.25), "boundary {b:?}, the drawn box {want:?}");
}

/// A callout bubble the import made a symbol of as a print draws it (Q6958: its circle a path of
/// short segments, its leader and its divider one straight path) links its enlarged plan like a
/// bubble drawn as a circle and a divider line, and its leader's box is the boundary.
#[test]
fn a_bubble_symbol_whose_leader_runs_on_as_its_divider_links_its_enlarged_plan() {
    let (sheets, mut pages) = the_set();
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read = printlinks::read_page(&linkset::e1_symbol_bubble_on_a_leader(), "E-1");
    }
    let l = printlinks::link_set(&sheets, &pages);
    assert!(
        l.callouts.iter().any(|c| c.on_sheet == "E-1" && c.target_sheet == "E-3" && c.detail == "1" && c.kind != "enlarged_ref"),
        "{:#?}",
        l.callouts
    );
    let e = l.enlarged.iter().find(|e| e.sheet == "E-3").expect("the enlarged plan");
    assert!(e.registered && e.overall_sheet == "E-1", "{e:#?}");
    let b = e.boundary.expect("a boundary");
    let want = [7.5, 3.5, 16.5, 12.5];
    assert!(b.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.25), "boundary {b:?}, the drawn box {want:?}");
}

/// An enlarged view whose title names no level, on a sheet the index files on another floor (a
/// sheet of every floor's enlarged views takes one of their levels, Q6958): the view shows the
/// level of the plan its callout is drawn on.
#[test]
fn a_view_titled_by_no_level_takes_its_callouts_level_not_its_sheets() {
    let (mut sheets, mut pages) = the_set();
    for s in sheets.iter_mut().chain(pages.iter_mut().map(|p| &mut p.sheet)).filter(|s| s.number == "E-3") {
        s.level = "4".into();
    }
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-3") {
        p.read = printlinks::read_page(&linkset::enlarged_sheet(Some(("ENLARGED CORE PLAN", true))), "E-3");
    }
    let l = printlinks::link_set(&sheets, &pages);
    let e = l.enlarged.iter().find(|e| e.sheet == "E-3").expect("the enlarged plan");
    assert_eq!((e.overall_sheet.as_str(), e.level.as_str()), ("E-1", "1"), "{e:#?}");
}

/// Two enlarged views on a sheet that names no level, a break line drawn on under the second
/// view's title (Q6700): each view is its own block, its devices its own (none counted twice);
/// the core plan, pointed at by no callout, registers by the grid lines it shares with the floor's
/// plan and takes that plan's level, and the second view, which nothing registers, takes the level
/// its sheet's other view registered onto.
#[test]
fn two_enlarged_views_joined_by_a_break_line_are_each_their_own() {
    let e3 = linkset::enlarged_sheet_two_views();
    let read = printlinks::read_page(&e3, "E-3");
    let region = |n: &str| read.views.iter().find(|v| v.number == n).and_then(|v| v.region);
    let (core, storage) = (region("1").expect("view 1"), region("2").expect("view 2"));
    assert_ne!(core, storage, "{:#?}", read.views);
    assert!(storage[0] >= 23.0 && storage[1] >= 3.0 && storage[3] <= 12.0, "{storage:?}");
    // The core plan's grid lines are read off it alone.
    let v1 = read.views.iter().find(|v| v.number == "1").expect("view 1");
    assert_eq!(v1.grid_x.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["2", "3", "4"], "{v1:#?}");
    let (sheets, mut pages) = with_e3(e3);
    for p in pages.iter_mut().filter(|p| p.sheet.number == "E-1") {
        p.read.callouts.retain(|c| c.target_sheet != "E-3");
    }
    let l = printlinks::link_set(&sheets, &pages);
    assert_eq!((devices_of(&l, "E-3", "1"), devices_of(&l, "E-3", "2")), (5, 2), "{:#?}", l.enlarged);
    let e = l.enlarged.iter().find(|e| e.detail == "1").expect("view 1");
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.overall_sheet.as_str(), e.level.as_str(), e.method.as_str(), e.scale), ("E-1", "1", "grids", Some(2.0)), "{e:#?}");
    // The storage room's view, which nothing places: its sheet's other view's level.
    let storage = l.enlarged.iter().find(|e| e.detail == "2").expect("view 2");
    assert_eq!(storage.level, "1", "{storage:#?}");
}

/// With no callout and no level, an enlarged power plan registers on its own sub-discipline's
/// plan of the floor (`EP501` on `EP201`), not on the lighting plan (`EL201`) that shares the
/// same grid lines (Q6802).
#[test]
fn an_enlarged_power_plan_registers_on_the_power_plan_not_the_lighting_plan() {
    let drawings = linkset::drawings();
    let e1 = drawings.iter().find(|(n, _)| *n == "E-1").map(|(_, d)| d.clone()).expect("E-1");
    let enlarged = linkset::enlarged_sheet(Some(("ENLARGED STORAGE POWER PLAN", true)));
    let sheet = |n: &str, ty: &str, level: &str| SetSheet {
        number: n.into(),
        title: String::new(),
        discipline: "E".into(),
        sheet_type: ty.into(),
        level: level.into(),
    };
    let sheets = vec![sheet("EP201", "plan", "1"), sheet("EL201", "plan", "1"), sheet("EP501", "enlarged_plan", "")];
    let pages: Vec<LinkPage> = [("EP201", &e1), ("EL201", &e1), ("EP501", &enlarged)]
        .iter()
        .map(|(n, d)| LinkPage { sheet: sheets.iter().find(|s| s.number == *n).cloned().unwrap_or_default(), read: printlinks::read_page(d, n) })
        .collect();
    let l = printlinks::link_set(&sheets, &pages);
    let e = l.enlarged.iter().find(|e| e.sheet == "EP501").expect("EP501's view");
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.overall_sheet.as_str(), e.method.as_str()), ("EP201", "grids"), "{e:#?}");
}

/// A plan sheet with its overall plan at 1/4" and, beside it, a detail of a part of the floor at
/// 1/2" that the overall plan calls out (its bubble `2` over the sheet's own number by the dashed
/// boundary drawn round that part): `called` keeps the bubble, `ratio` the detail's scale.
fn called_detail(called: bool, detail_scale: &str) -> SheetLinks {
    let sheet = SetSheet { number: "E-2".into(), title: "POWER PLAN".into(), discipline: "E".into(), sheet_type: "plan".into(), level: "1".into() };
    let view = |number: &str, title: &str, scale: &str, region: [f64; 4]| printlinks::PageView {
        number: number.into(),
        title: title.into(),
        scale_text: Some(scale.into()),
        region: Some(region),
        ..Default::default()
    };
    let device = |h: &str, at: [f64; 2]| printlinks::PageDevice { tag: "K1".into(), at, handle: h.into() };
    let mut read = printlinks::PageRead {
        views: vec![
            view("1", "POWER FLOOR PLAN", "1/4\" = 1'-0\"", [10.0, 1.0, 30.0, 15.0]),
            view("2", "POWER PLAN - SERVICE COUNTER DETAIL", detail_scale, [1.0, 2.0, 9.0, 8.0]),
        ],
        // The sheet's border and the counter's dashed outline on the overall plan.
        boxes: vec![[0.0, 0.0, 36.0, 24.0]],
        dash_boxes: vec![[18.0, 8.0, 22.0, 11.0]],
        // Two devices the detail draws, one the overall plan draws outside the counter.
        devices: vec![device("D1", [3.0, 4.0]), device("D2", [7.0, 6.0]), device("D3", [12.0, 12.0])],
        legend_types: ["K1".to_string()].into_iter().collect(),
        scale: 0.25,
        ..Default::default()
    };
    if called {
        read.callouts.push(printlinks::Callout {
            kind: "detail_bubble".into(),
            detail: "2".into(),
            target_sheet: "E-2".into(),
            at: [22.5, 11.5],
            radius: 0.25,
            size: 0.25,
            divider: true,
            shape_kind: "detail_bubble".into(),
            ..Default::default()
        });
    }
    let sheets = vec![sheet.clone()];
    printlinks::link_set(&sheets, &[LinkPage { sheet, read }])
}

/// Q6873: a detail of a part of the floor at a larger scale that the overall plan calls out is an
/// enlarged view of that part, though it is on the overall plan's own sheet and titled no
/// ENLARGED: placed into the callout's boundary at the printed scales' ratio (2:1), its devices
/// its own. Not called out, or printed at the overall plan's scale, it is no enlarged view.
#[test]
fn a_called_out_detail_on_the_overall_plans_own_sheet_registers_into_its_boundary() {
    let l = called_detail(true, "1/2\" = 1'-0\"");
    let e = l.enlarged.iter().find(|e| e.detail == "2").unwrap_or_else(|| panic!("{:#?}", l.enlarged));
    assert!(e.registered, "{e:#?}");
    assert_eq!((e.sheet.as_str(), e.overall_sheet.as_str(), e.method.as_str(), e.scale), ("E-2", "E-2", "boundary", Some(2.0)), "{e:#?}");
    assert_eq!(e.boundary, Some([18.0, 8.0, 22.0, 11.0]));
    assert_eq!(e.devices, 2, "{e:#?}");
    // The detail's middle lands on the counter's.
    let mid = e.place([5.0, 5.0]).unwrap_or_default();
    assert!((mid[0] - 20.0).abs() < 1e-6 && (mid[1] - 9.5).abs() < 1e-6, "{mid:?}");
    // The level's devices: the overall plan's one outside the counter and the detail's two, once.
    let level = l.levels.iter().find(|v| v.level == "1").map_or(0, |v| v.devices);
    assert_eq!(level, 3, "{:#?}", l.levels);
    assert!(called_detail(false, "1/2\" = 1'-0\"").enlarged.is_empty());
    assert!(called_detail(true, "1/4\" = 1'-0\"").enlarged.is_empty());
    // A construction detail's plan section (3" of a 1/4" plan) is no enlarged view either.
    assert!(called_detail(true, "3\" = 1'-0\"").enlarged.is_empty());
}
