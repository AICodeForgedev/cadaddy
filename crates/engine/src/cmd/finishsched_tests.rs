use super::*;

fn t(x: f64, y: f64, v: &str) -> TextItem {
    TextItem { value: v.to_string(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 }
}

/// Horizontal rules at `ys` from `x0` to `x1`, and column rules at `xs` from the lowest to the
/// highest of `ys`.
fn grid(xs: &[f64], ys: &[f64]) -> Vec<(Vec2, Vec2)> {
    let lo = ys.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (x0, x1) = (xs.first().copied().unwrap_or(0.0), xs.last().copied().unwrap_or(0.0));
    xs.iter().map(|x| (Vec2::new(*x, lo), Vec2::new(*x, hi))).chain(ys.iter().map(|y| (Vec2::new(x0, *y), Vec2::new(x1, *y)))).collect()
}

/// A made-up room finish schedule (rooms 210-212) with its wall sides under one WALL heading, and
/// a material legend keying its marks to products.
fn schedule_sheet() -> (Vec<TextItem>, Vec<(Vec2, Vec2)>) {
    let mut v = vec![
        t(0.5, 10.0, "ROOM FINISH SCHEDULE"),
        t(0.1, 9.5, "NO."),
        t(0.8, 9.5, "ROOM NAME"),
        t(2.6, 9.5, "FLOOR"),
        t(3.3, 9.5, "BASE"),
        t(4.0, 9.5, "WALL"),
        t(6.1, 9.5, "CEILING"),
        t(4.0, 9.4, "N"),
        t(4.5, 9.4, "E"),
        t(5.0, 9.4, "S"),
        t(5.5, 9.4, "W"),
    ];
    let rows = [
        ("210", "PUMP ROOM", "XC-1", "N/A", "QP-2", "OPEN TO STRUCTURE"),
        ("211", "LOCKER ROOM", "XC-1", "N/A", "QP-2", "QP-1"),
        ("212", "LOUNGE", "XT-3", "XB-6", "QP-2", "QP-1"),
    ];
    let mut y = 9.1;
    for (n, name, fl, ba, wa, ce) in rows {
        v.push(t(0.1, y, n));
        v.push(t(0.8, y, name));
        v.push(t(2.6, y, fl));
        v.push(t(3.3, y, ba));
        for x in [4.0, 4.5, 5.0, 5.5] {
            v.push(t(x, y, wa));
        }
        v.push(t(6.1, y, ce));
        y -= 0.4;
    }
    let mut segs = grid(&[0.0, 0.7, 2.5, 3.2, 3.9, 6.0, 7.5], &[9.7, 9.3, 8.9, 8.5, 8.1]);
    // The wall heading's sides.
    segs.extend(grid(&[4.4, 4.9, 5.4], &[9.45, 8.1]).into_iter().filter(|(a, b)| (a.x - b.x).abs() < 1e-9));
    segs.push((Vec2::new(3.9, 9.45), Vec2::new(6.0, 9.45)));
    // The legend beside it.
    v.extend([
        t(9.0, 10.0, "MATERIAL LEGEND"),
        t(8.1, 9.5, "MARK"),
        t(9.1, 9.5, "PRODUCT"),
        t(11.1, 9.5, "NOTES"),
        t(8.1, 9.1, "XC-1"),
        t(9.1, 9.1, "SEALED CONCRETE"),
        t(11.1, 9.1, "PENETRATING HARDENER"),
        t(8.1, 8.7, "XT-3"),
        t(9.1, 8.7, "PORCELAIN TILE"),
        t(8.1, 8.3, "XB-6"),
        t(9.1, 8.3, "RUBBER BASE"),
        t(11.1, 8.3, "6\" HIGH, COVED"),
        t(8.1, 7.9, "QP-1"),
        t(9.1, 7.9, "PAINT"),
        t(11.1, 7.9, "ON GYP. BD. CEILINGS"),
        t(8.1, 7.5, "QP-2"),
        t(9.1, 7.5, "PAINT"),
        t(11.1, 7.5, "ON MASONRY WALLS"),
    ]);
    segs.extend(grid(&[8.0, 9.0, 11.0, 13.0], &[9.7, 9.3, 8.9, 8.5, 8.1, 7.7, 7.3]));
    (v, segs)
}

fn spec_with(rooms: &[(&str, &str)]) -> BuildingSpec {
    let mut sp = BuildingSpec::default();
    for (n, name) in rooms {
        sp.rooms.push(cadaddy_walk3d::SpecRoom { name: name.to_string(), number: Some(n.to_string()), ..Default::default() });
    }
    sp
}

#[test]
fn a_room_finish_schedule_and_its_legend_are_read() {
    let (v, segs) = schedule_sheet();
    let f = read_sheet(&v, &segs, "A-9");
    assert_eq!(f.rows.len(), 3, "{f:#?}");
    let r = f.rows.iter().find(|r| r.number == "210").unwrap_or_else(|| panic!("{f:#?}"));
    assert_eq!((r.floor.as_str(), r.base.as_str(), r.ceiling.as_str()), ("XC-1", "N/A", "OPEN TO STRUCTURE"), "{r:#?}");
    assert_eq!(r.walls, ["QP-2"], "the four sides' one finish, once");
    let codes: Vec<&str> = f.codes.iter().map(|c| c.code.as_str()).collect();
    assert_eq!(codes, ["XC-1", "XT-3", "XB-6", "QP-1", "QP-2"], "{f:#?}");
}

#[test]
fn rooms_take_their_rows_finishes_with_the_legends_products() {
    let (v, segs) = schedule_sheet();
    let f = read_sheet(&v, &segs, "A-9");
    let mut sp = spec_with(&[("210", "PUMP ROOM"), ("211", "LOCKER ROOM"), ("212", "LOUNGE"), ("213", "STORAGE")]);
    let a = apply(&mut sp, f);
    assert_eq!(a.by_row, 3);
    assert_eq!(a.open_ceilings, 1);
    let room = |n: &str| sp.rooms.iter().find(|r| r.number.as_deref() == Some(n)).cloned().unwrap_or_default();
    let pump = room("210");
    assert_eq!(pump.materials.floor.as_deref(), Some("XC-1 SEALED CONCRETE"));
    assert_eq!(pump.base.as_deref(), Some("N/A"));
    assert!(no_finish(pump.base.as_deref().unwrap_or_default()));
    assert!(open_ceiling(pump.materials.ceiling.as_deref().unwrap_or_default()));
    assert_eq!(pump.materials.wall.as_deref(), Some("QP-2 PAINT"));
    let lounge = room("212");
    assert_eq!(lounge.materials.floor.as_deref(), Some("XT-3 PORCELAIN TILE"));
    assert_eq!(lounge.base.as_deref(), Some("6\" XB-6 RUBBER BASE"), "the legend's base height first");
    assert!(paint_finish(lounge.materials.ceiling.as_deref().unwrap_or_default()));
    // A room with no row stays as it was.
    let storage = room("213");
    assert!(storage.materials.floor.is_none() && storage.base.is_none());
}

/// A set with no schedule by room: its finish plan prints each room's floor and base marks under
/// its tag, the legends titled by surface key them.
#[test]
fn a_finish_plans_marks_under_a_rooms_tag_give_its_finishes() {
    let mut v = vec![
        t(0.5, 10.0, "FLOOR FINISH SCHEDULE"),
        t(0.1, 9.5, "MARK"),
        t(1.1, 9.5, "MATERIAL"),
        t(3.1, 9.5, "DESCRIPTION"),
        t(0.1, 9.1, "ZF-1"),
        t(1.1, 9.1, "RESIN FLOOR"),
        t(3.1, 9.1, "SEE SPEC"),
        t(0.5, 8.0, "BASE FINISH SCHEDULE"),
        t(0.1, 7.5, "MARK"),
        t(1.1, 7.5, "MATERIAL"),
        t(3.1, 7.5, "DESCRIPTION"),
        t(0.1, 7.1, "ZB-1"),
        t(1.1, 7.1, "RESIN BASE"),
        t(3.1, 7.1, "6\" HIGH BASE, MATCH FLOOR"),
    ];
    let mut segs = grid(&[0.0, 1.0, 3.0, 6.0], &[9.7, 9.3, 8.9]);
    segs.extend(grid(&[0.0, 1.0, 3.0, 6.0], &[7.7, 7.3, 6.9]));
    // The finish plan: room 320's tag, its marks stacked under its number; room 321's marks are
    // well off its tag (another room's), and a legend sample of the marks stands alone.
    v.extend([t(20.0, 5.0, "PANTRY"), t(20.1, 4.75, "320"), t(20.1, 4.5, "ZF-1"), t(20.1, 4.25, "ZB-1")]);
    v.extend([t(30.0, 5.0, "OFFICE"), t(30.1, 4.75, "321"), t(33.0, 3.0, "ZF-1")]);
    v.extend([t(40.0, 2.0, "ZF-1"), t(40.0, 1.6, "ZB-1")]);
    let mut f = read_sheet(&v, &segs, "A-6");
    assert_eq!(f.codes.len(), 2, "{f:#?}");
    assert_eq!(f.codes.iter().map(|c| c.surface).collect::<Vec<_>>(), [Some(Surface::Floor), Some(Surface::Base)]);
    let numbers: BTreeSet<String> = ["320".to_string(), "321".to_string()].into();
    f.tags = tag_marks(&v, &numbers, &code_set(&f), "A-6");
    assert_eq!(f.tags.len(), 1, "{:#?}", f.tags);
    let mut sp = spec_with(&[("320", "PANTRY"), ("321", "OFFICE")]);
    let a = apply(&mut sp, f);
    assert_eq!(a.by_tag, 1);
    let pantry = sp.rooms.first().cloned().unwrap_or_default();
    assert_eq!(pantry.materials.floor.as_deref(), Some("ZF-1 RESIN FLOOR"));
    assert_eq!(pantry.base.as_deref(), Some("6\" ZB-1 RESIN BASE"));
    let office = sp.rooms.get(1).cloned().unwrap_or_default();
    assert!(office.materials.floor.is_none(), "a mark off its tag is no room's");
}

/// A row no spec room is (a room the build traces from the plan's labels alone) is kept for the
/// room of its number.
#[test]
fn a_row_no_spec_room_has_is_kept_for_the_room_of_its_number() {
    let (v, segs) = schedule_sheet();
    let mut sp = spec_with(&[("210", "PUMP ROOM"), ("212", "LOUNGE")]);
    let a = apply(&mut sp, read_sheet(&v, &segs, "A-9"));
    assert_eq!((a.by_row, a.unmatched.clone()), (2, vec!["211".to_string()]));
    assert_eq!(sp.room_finishes.len(), 1);
    let kept = spec_room(&sp, "L1", "LOCKERS", "211").cloned().unwrap_or_default();
    assert_eq!(kept.materials.floor.as_deref(), Some("XC-1 SEALED CONCRETE"));
    assert_eq!(kept.finishes_source.as_deref(), Some("A-9 ROOM FINISH SCHEDULE"));
    assert!(no_finish(kept.base.as_deref().unwrap_or_default()));
    // A spec room of the number comes first.
    assert_eq!(spec_room(&sp, "L1", "", "212").map(|r| r.name.as_str()), Some("LOUNGE"));
    assert!(spec_room(&sp, "L1", "", "299").is_none());
}

#[test]
fn a_room_given_a_finish_keeps_it() {
    let (v, segs) = schedule_sheet();
    let mut sp = spec_with(&[("212", "LOUNGE")]);
    if let Some(r) = sp.rooms.first_mut() {
        r.materials.floor = Some("CPT-9".into());
    }
    apply(&mut sp, read_sheet(&v, &segs, "A-9"));
    assert_eq!(sp.rooms.first().and_then(|r| r.materials.floor.as_deref()), Some("CPT-9"));
}

#[test]
fn marks_and_words() {
    for m in ["SC-01", "PT-4", "QT-B", "FRP-1", "ACT1", "EB-1"] {
        assert!(mark_like(m), "{m}");
    }
    for m in ["N/A", "PAINT", "100", "OPEN TO", "-", "SEALED-CONCRETE"] {
        assert!(!mark_like(m), "{m}");
    }
    assert!(open_ceiling("OPEN TO  STRUCTURE") && open_ceiling("exposed") && !open_ceiling("PT-01 PAINT"));
    assert!(no_finish("N/A") && no_finish(" - ") && !no_finish("RB-1"));
    assert_eq!(base_height_in("6\" HIGH BASE, MATCH FLOOR"), Some(6.0));
    assert_eq!(base_height_in("5x6 COVE BASE"), None);
}

/// A real set's finish pages, for a look (`FINISH_PDF=<file> FINISH_PAGES=11,10`, the rooms'
/// numbers in `FINISH_ROOMS`, texts holding `FINISH_GREP` listed): what is read.
#[test]
#[ignore = "reads a print set named by the environment"]
fn probe_real_pages() {
    let (Ok(pdf), Ok(pages)) = (std::env::var("FINISH_PDF"), std::env::var("FINISH_PAGES")) else { return };
    let Ok(bytes) = std::fs::read(&pdf) else { return };
    let numbers: BTreeSet<String> = std::env::var("FINISH_ROOMS").unwrap_or_default().split(',').map(|s| s.trim().to_ascii_uppercase()).collect();
    let mut all = Finishes::default();
    let mut texts_of = Vec::new();
    for p in pages.split(',').filter_map(|p| p.trim().parse::<u64>().ok()) {
        let Ok((d, _)) = cadaddy_io::pdf_read::read_json(&bytes, &serde_json::json!({"page": p, "text": true, "images": false})) else { continue };
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&d);
        let segs = gridtable::segments(&d);
        for tt in texts.iter().filter(|t| finish_title(&t.value)) {
            let tb =
                gridtable::read_at(&texts, &segs, tt, &format!("p{p}")).or_else(|| gridtable::read_past_legend(&texts, &segs, tt, &format!("p{p}")));
            eprintln!("p{p} title {:?} at {:?} h {}: {:#?}", tt.value, tt.at, tt.height, tb.map(|t| (t.headers, t.rows)));
        }
        if let Ok(rx) = std::env::var("FINISH_GREP") {
            for x in texts.iter().filter(|x| x.value.contains(rx.as_str())) {
                eprintln!("p{p} text {:?} at ({:.1}, {:.1}) h {:.2} rot {:.2}", x.value, x.at.x, x.at.y, x.height, x.rotation);
            }
        }
        let f = read_sheet(&texts, &segs, &format!("p{p}"));
        all.rows.extend(f.rows);
        all.codes.extend(f.codes);
        texts_of.push((p, texts));
    }
    let codes = code_set(&all);
    for (p, texts) in &texts_of {
        all.tags.extend(tag_marks(texts, &numbers, &codes, &format!("p{p}")));
    }
    all.settle_surfaces();
    eprintln!("READ {all:#?}");
}
