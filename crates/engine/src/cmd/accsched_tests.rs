use super::*;
use cadaddy_geom::Vec2;

fn t(x: f64, y: f64, v: &str) -> TextItem {
    TextItem { value: v.to_string(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 }
}

fn acc() -> Vec<String> {
    super::super::tradeatoms::accessory_words()
}

fn marks(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.mark.as_str()).collect()
}

/// A made-up sheet: an accessory schedule (MARK, DESCRIPTION) with a finish legend printed beside
/// it on the same lines, and a keynote list to its right.
fn schedule_beside_legend() -> Vec<TextItem> {
    let mut v = vec![
        // The legend to the left, its rows level with the schedule's.
        t(0.0, 10.0, "BASE FINISH LEGEND"),
        t(0.0, 9.6, "MARK"),
        t(0.8, 9.6, "MATERIAL"),
        t(2.0, 9.6, "DESCRIPTION"),
        t(0.0, 9.2, "QB-2"),
        t(0.8, 9.2, "RUBBER BASE"),
        t(2.0, 9.2, "4 IN COVED, BLACK"),
        // The schedule.
        t(6.2, 10.0, "ACCESSORY SCHEDULE"),
        t(5.6, 9.6, "MARK"),
        t(6.3, 9.6, "DESCRIPTION"),
        // Keynotes to the right, numbered on the same lines.
        t(12.0, 10.0, "KEYNOTES"),
        t(11.6, 9.2, "1"),
        t(11.8, 9.2, "PROVIDE BLOCKING FOR GRAB BARS"),
        t(11.6, 9.0, "2"),
        t(11.8, 9.0, "SEALANT AT COUNTER"),
    ];
    let rows = [
        ("SA-1", "SOAP DISPENSER, SURFACE MOUNTED"),
        ("SA-2", "TOILET TISSUE DISPENSER, DOUBLE ROLL"),
        ("SA-3", "MIRROR, 24x36, STAINLESS FRAME, MOUNTED W/ BOTTOM AT 40\" MAX A.F.F."),
        ("SA-4", "GRAB BARS AT WATER CLOSET, SEE DETAIL"),
        ("SA-5", "ROBE HOOK (NOT APPLICABLE)"),
    ];
    let mut y = 9.2;
    for (m, d) in rows {
        v.push(t(5.6, y, m));
        v.push(t(6.3, y, d));
        y -= 0.2;
    }
    v
}

/// Q6798: an accessory schedule beside another table and a keynote list on the same lines is
/// read as its own rows only: each mark with its words, the height its words name, a row not used
/// kept as such; nothing of the legend or the keynotes.
#[test]
fn a_schedule_beside_other_tables_reads_its_own_rows() {
    let rows = read_sheet(&schedule_beside_legend(), "X-1");
    assert_eq!(marks(&rows), ["SA-1", "SA-2", "SA-3", "SA-4", "SA-5"], "{rows:#?}");
    let r1 = rows.first().map(|r| r.words.as_str());
    assert_eq!(r1, Some("SOAP DISPENSER, SURFACE MOUNTED"));
    assert!(rows.iter().all(|r| !r.words.contains("BLOCKING") && !r.words.contains("RUBBER")), "{rows:#?}");
    let mirror = rows.iter().find(|r| r.mark == "SA-3");
    assert_eq!(mirror.and_then(|r| r.height_in), Some(40.0));
    assert!(rows.iter().find(|r| r.mark == "SA-5").is_some_and(|r| r.not_used));
    assert!(rows.iter().filter(|r| r.mark != "SA-5").all(|r| !r.not_used));
    assert_eq!(rows.first().map(Row::source).as_deref(), Some("X-1 ACCESSORY SCHEDULE"));
    // Each row's trade by its words.
    let a = acc();
    for r in &rows {
        assert_eq!(trade_of(&r.words, &a), Some(Trade::Accessory), "{}", r.words);
    }
}

/// Q6798: a key of numbers with no header (an elevation sheet's equipment key, the numbers left
/// of the words and the title centred over them) is read the same way; a mark printed level with
/// the end of the row above it stays its own row.
#[test]
fn a_numbered_key_with_no_header_is_read() {
    let mut v = vec![t(10.6, 20.0, "EQUIPMENT KEY")];
    let rows = [
        ("1", "SOLID PLASTIC PARTITIONS"),
        ("2", "HAND DRYER, SEE ELECTRICAL"),
        ("3", "GRAB BARS, STAINLESS STEEL"),
        ("4", "COAT HOOK, MOUNTED AT 48\" AFF"),
        ("5", "TOILET TISSUE DISPENSER"),
    ];
    let mut y = 19.6;
    for (m, d) in rows {
        v.push(t(9.9, y, m));
        v.push(t(10.1, y, d));
        y -= 0.25;
    }
    // Numbered bubbles on the elevations far off: no row.
    v.push(t(2.0, 18.0, "3"));
    v.push(t(4.0, 18.0, "5"));
    let got = read_sheet(&v, "X-2");
    assert_eq!(marks(&got), ["1", "2", "3", "4", "5"], "{got:#?}");
    assert_eq!(got.iter().find(|r| r.mark == "4").and_then(|r| r.height_in), Some(48.0));
    let a = acc();
    let trades: Vec<Option<Trade>> = got.iter().map(|r| trade_of(&r.words, &a)).collect();
    assert_eq!(trades.first().copied().flatten(), Some(Trade::Partition));
    assert!(trades.iter().skip(1).all(|t| *t == Some(Trade::Accessory)), "{trades:?}");
}

/// Q6798: a schedule with a QTY column, single-letter marks and a description wrapped onto a
/// second line: the quantity is the QTY cell's, the wrapped line stays in its row.
#[test]
fn a_qty_column_and_a_wrapped_row() {
    let mut v = vec![
        t(3.0, 30.0, "TOILET ROOM FIXTURE SCHEDULE"),
        t(1.0, 29.6, "MARK"),
        t(1.5, 29.6, "QTY"),
        t(2.0, 29.6, "DESCRIPTION"),
        t(5.0, 29.6, "MANUFACTURER"),
        t(7.0, 29.6, "MODEL"),
    ];
    let rows = [
        ("K", "2", "36\" GRAB BAR", "MAKER ONE"),
        ("M", "1", "PAPER TOWEL DISPENSER", "MAKER TWO"),
        ("P", "1", "LAVATORY, WALL HUNG", "MAKER THREE"),
    ];
    let mut y = 29.2;
    for (m, q, d, mf) in rows {
        v.push(t(1.0, y, m));
        v.push(t(1.5, y, q));
        v.push(t(2.0, y, d));
        v.push(t(5.0, y + 0.05, mf));
        v.push(t(7.0, y, "Z-100"));
        y -= 0.3;
    }
    // The first row's maker wrapped onto a second line.
    v.push(t(5.0, 29.1, "WASHROOM CO"));
    let got = read_sheet(&v, "X-3");
    assert_eq!(marks(&got), ["K", "M", "P"], "{got:#?}");
    assert_eq!(got.iter().map(|r| r.qty).collect::<Vec<_>>(), [Some(2.0), Some(1.0), Some(1.0)]);
    let k = got.first().map(|r| r.words.clone()).unwrap_or_default();
    assert!(k.contains("36\" GRAB BAR") && k.contains("MAKER ONE") && k.contains("WASHROOM CO") && k.contains("Z-100"), "{k}");
    assert!(!k.starts_with('2'), "the QTY is not part of the words: {k}");
    // The lavatory is a plumbing fixture: no trade of these.
    let a = acc();
    assert_eq!(got.get(2).and_then(|r| trade_of(&r.words, &a)), None);
}

/// Q6798: a countertop and millwork schedule's rows: the counter by its words, the cabinet by its
/// words; a row naming neither takes its table's.
#[test]
fn countertops_and_casework_by_their_words() {
    let a = acc();
    assert_eq!(trade_of("SERVICE COUNTER, STAINLESS STEEL W/ BACKSPLASH", &a), Some(Trade::Countertop));
    assert_eq!(trade_of("PLASTIC LAMINATE BASE CABINET", &a), Some(Trade::Casework));
    assert_eq!(trade_of("WHITE MELAMINE FINISH", &a), None);
    assert_eq!(trade_of("CASEWORK SCHEDULE", &a), Some(Trade::Casework));
    assert_eq!(trade_of("TOILET COMPARTMENTS, POWDER COATED", &a), Some(Trade::Partition));
    assert_eq!(trade_of("URINAL SCREEN", &a), Some(Trade::Partition));
    // A mounting note's heading is no schedule; a schedule's title is.
    assert!(!is_title("TOILET ACCESSORY NOTES"));
    assert!(!is_title("TOILET ROOM ACCESSORY MOUNTING HEIGHTS"));
    assert!(is_title("TOILET ACCESSORIES"));
    assert!(is_title("COUNTERTOP / MILLWORK SCHEDULE"));
}

#[test]
fn heights_its_words_name() {
    assert_eq!(height_in("ROBE HOOKS, MOUNTED AT 48\" AFF"), Some(48.0));
    assert_eq!(height_in("BOTTOM OF REFLECTIVE SURFACE AT 40\" MAX A.F.F."), Some(40.0));
    assert_eq!(height_in("MIRROR 18\" x 36\""), None);
    assert_eq!(height_in("TOP AT 3'-4\" AFF"), Some(40.0));
    assert_eq!(height_in(""), None);
}

/// Q6798: a print's import that runs the key and QTY headings together (`TAG Count`) and a row's
/// count into its description (`2 PAPER TOWEL DISPENSER`): the header is still read, the count
/// still the QTY and no word.
#[test]
fn a_merged_key_and_qty_heading() {
    let mut v = vec![t(3.0, 40.0, "RESTROOM FIXTURE SCHEDULE"), t(1.0, 39.6, "TAG Count"), t(2.0, 39.6, "DESCRIPTION"), t(4.0, 39.6, "MODEL")];
    v.push(t(1.0, 39.2, "Q"));
    v.push(t(1.32, 39.2, "2 PAPER TOWEL DISPENSER"));
    v.push(t(4.0, 39.2, "Z-7"));
    v.push(t(1.0, 38.9, "R"));
    v.push(t(1.32, 38.9, "1"));
    v.push(t(2.0, 38.9, "SOAP DISPENSER"));
    let got = read_sheet(&v, "X-4");
    assert_eq!(marks(&got), ["Q", "R"], "{got:#?}");
    assert_eq!(got.iter().map(|r| r.qty).collect::<Vec<_>>(), [Some(2.0), Some(1.0)], "{got:#?}");
    assert_eq!(got.first().map(|r| r.words.as_str()), Some("PAPER TOWEL DISPENSER Z-7"));
}

#[test]
fn heights_measured_to_a_part() {
    assert_eq!(mounting("GRAB BAR MAKER ONE Q-100 36\" TO TOP"), Some((36.0, Some("top"))));
    assert_eq!(mounting("MIRROR 40\" TO BOTTOM"), Some((40.0, Some("bottom"))));
    assert_eq!(mounting("NAPKIN DISPOSAL 32\" AFF TO TOP OF DISPENSOR"), Some((32.0, Some("top"))));
    assert_eq!(mounting("ROBE HOOK 48\" AFF"), Some((48.0, None)));
    assert_eq!(mounting("18\" GRAB BAR"), None);
}

/// Q6798: a row whose mark the import ran together with its first cell (`XA-10 SOAP DISPENSER`)
/// is its own row, not the words of the row under it.
#[test]
fn a_mark_run_together_with_its_words() {
    let mut v = vec![t(2.0, 50.0, "TOILET ACCESSORIES"), t(1.0, 49.6, "MARK"), t(1.6, 49.6, "ITEM"), t(4.0, 49.6, "MAKER")];
    v.push(t(1.0, 49.2, "XA-9"));
    v.push(t(1.6, 49.2, "COAT HOOK"));
    v.push(t(1.0, 49.0, "XA-10 SOAP DISPENSER"));
    v.push(t(4.0, 49.0, "MAKER TWO"));
    v.push(t(1.0, 48.8, "XA-11"));
    v.push(t(1.6, 48.8, "ROOM SIGN"));
    let got = read_sheet(&v, "X-6");
    assert_eq!(marks(&got), ["XA-9", "XA-10", "XA-11"], "{got:#?}");
    assert_eq!(got.get(1).map(|r| r.words.as_str()), Some("SOAP DISPENSER MAKER TWO"));
    assert_eq!(got.get(2).map(|r| r.words.as_str()), Some("ROOM SIGN"));
}

/// Q6798: headings printed with a colon (`#:`, `MOUNTING HEIGHTS:`) are the header: a row runs
/// out to its last column (the height measured to the bar's top).
#[test]
fn headings_with_colons() {
    let v = vec![
        t(1.0, 60.0, "FIXTURE & ACCESSORY LEGEND"),
        t(1.0, 59.8, "#:"),
        t(1.4, 59.8, "TYPE:"),
        t(3.4, 59.8, "MANUFACTURER:"),
        t(5.6, 59.8, "MOUNTING HEIGHTS:"),
        t(1.0, 59.4, "QA-3"),
        t(1.4, 59.4, "GRAB BAR"),
        t(3.4, 59.4, "MAKER ONE"),
        t(5.6, 59.4, "36\" TO TOP"),
    ];
    let got = read_sheet(&v, "X-7");
    assert_eq!(marks(&got), ["QA-3"], "{got:#?}");
    assert_eq!(got.first().map(|r| (r.words.as_str(), r.height_in)), Some(("GRAB BAR MAKER ONE 36\" TO TOP", Some(36.0))));
}
