//! Tables printed as pictures on a PDF page (Q6895): the raster images a page paints, strips of
//! one table that butt edge to edge put back together, read by [`crate::raster_text`]. The
//! lines read land on the page where the picture prints them, as text the table readers take
//! like any other (in [`PICTURE_TEXT_STYLE`], so a reader knows they were read off a picture).

use crate::raster_text::{self, Ink, PictureRead};
use cadaddy_render::images::Raster;
use std::sync::{Arc, Mutex, OnceLock};

/// The text style of a line read off a picture.
pub const PICTURE_TEXT_STYLE: &str = "PDF-SHX-OCR-PICTURE";
/// The text style of a line read off a picture that reads unsure (under [`SURE`]).
pub const PICTURE_UNSURE_STYLE: &str = "PDF-SHX-OCR-PICTURE-UNSURE";
/// The layer lines read off pictures go on (off when the pictures themselves are drawn: the
/// picture shows the lettering; on when they aren't: the reading is all there is).
pub const PICTURE_TEXT_LAYER: &str = "PDF-PICTURE-TEXT";
/// A reading this sure (0–1) or more is sure.
pub const SURE: f64 = 0.7;

/// Whether a text style is a reading off a picture.
pub fn is_picture_style(style: &str) -> bool {
    style.get(..PICTURE_TEXT_STYLE.len()).is_some_and(|s| s.eq_ignore_ascii_case(PICTURE_TEXT_STYLE))
}

/// A picture's smallest side on the page, points: smaller ones are logos, seals and icons.
const MIN_SIDE_PT: f64 = 36.0;
/// A picture's fewest pixels worth reading.
const MIN_PIXELS: u64 = 40_000;
/// Most pictures put together and read on one page.
const MAX_PICTURES: usize = 400;
/// A picture this share of whose pixels are mid-greys or colours is a photograph or a rendering,
/// not a printed table (whose pixels are paper and ink, and a few edge pixels between).
const MAX_MID_TONES: f64 = 0.25;

/// The share of a picture's (sampled) shown pixels that are neither paper nor ink.
fn mid_tones(r: &Raster) -> f64 {
    let (mut mid, mut all) = (0usize, 0usize);
    for p in r.rgba.chunks_exact(4).step_by(7) {
        if p[3] < 128 {
            continue;
        }
        let g = (u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10;
        all += 1;
        if (70..=185).contains(&g) {
            mid += 1;
        }
    }
    if all == 0 { 0.0 } else { mid as f64 / all as f64 }
}

/// Readings kept for pictures read before (a job reads a page many times).
const CACHE: usize = 24;

/// A picture painted on the page: its pixels and the matrix taking its unit square to page
/// points (row 0 of the pixels at the top, `y = 1`).
pub(crate) struct Placed<'a> {
    pub m: [f64; 6],
    pub raster: &'a Raster,
}

/// Whether a picture placed by `m` is big enough on the page to hold a table.
pub(crate) fn worth_reading(m: &[f64; 6]) -> bool {
    let [a, b, c, d, ..] = *m;
    let (u, v) = (a.hypot(b), c.hypot(d));
    u.is_finite() && v.is_finite() && u.min(v) >= MIN_SIDE_PT
}

/// A line read off a picture, in page points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PictureText {
    /// Where its baseline starts.
    pub at: (f64, f64),
    /// The unit direction it reads in.
    pub dir: (f64, f64),
    /// Cap height.
    pub height: f64,
    pub value: String,
    pub confidence: f64,
}

/// A table rule read off a picture: its ends, page points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PictureRule {
    pub a: (f64, f64),
    pub b: (f64, f64),
}

/// What reading a page's pictures gave.
#[derive(Clone, Debug, Default)]
pub(crate) struct PictureReport {
    /// Pictures (after strips were put together) looked at.
    pub pictures: usize,
    /// Tables found in them.
    pub tables: usize,
    /// Pictures too large to read.
    pub too_large: usize,
    /// The tables' rules.
    pub rules: Vec<PictureRule>,
}

/// A picture's frame on the page: unit vectors along its rows (`ex`) and down its columns
/// (`ey`), the size of a pixel along each (points), and its top-left corner in frame pixels.
#[derive(Clone, Copy, Debug)]
struct Frame {
    ex: (f64, f64),
    ey: (f64, f64),
    sx: f64,
    sy: f64,
    /// Top-left corner: page point · ex / sx, · ey / sy.
    x: f64,
    y: f64,
    w: usize,
    h: usize,
}

fn frame(p: &Placed) -> Option<Frame> {
    let [a, b, c, d, e, f] = p.m;
    let (lu, lv) = (a.hypot(b), c.hypot(d));
    let (w, h) = (p.raster.width as usize, p.raster.height as usize);
    if !(lu > 1e-9 && lv > 1e-9 && lu.is_finite() && lv.is_finite()) || w == 0 || h == 0 {
        return None;
    }
    let ex = (a / lu, b / lu);
    let ey = (-c / lv, -d / lv);
    // rows and columns square to each other (a skewed picture isn't read)
    if (ex.0 * ey.0 + ex.1 * ey.1).abs() > 1e-3 {
        return None;
    }
    let (sx, sy) = (lu / w as f64, lv / h as f64);
    // the top-left corner: the origin moved up the picture's height
    let tl = (e + c, f + d);
    Some(Frame { ex, ey, sx, sy, x: (tl.0 * ex.0 + tl.1 * ex.1) / sx, y: (tl.0 * ey.0 + tl.1 * ey.1) / sy, w, h })
}

/// Whether two frames are of one grid of pixels (same directions and pixel size).
fn same_grid(a: &Frame, b: &Frame) -> bool {
    let dot = |p: (f64, f64), q: (f64, f64)| p.0 * q.0 + p.1 * q.1;
    dot(a.ex, b.ex) > 0.9999 && dot(a.ey, b.ey) > 0.9999 && (a.sx / b.sx - 1.0).abs() < 0.03 && (a.sy / b.sy - 1.0).abs() < 0.03
}

/// Whether two pictures of one grid touch or overlap (within a few pixels).
fn touch(a: &Frame, b: &Frame) -> bool {
    let pad = 3.0;
    a.x - pad <= b.x + b.w as f64 && b.x - pad <= a.x + a.w as f64 && a.y - pad <= b.y + b.h as f64 && b.y - pad <= a.y + a.h as f64
}

fn cache() -> &'static Mutex<Vec<(u64, Arc<PictureRead>)>> {
    static C: OnceLock<Mutex<Vec<(u64, Arc<PictureRead>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Vec::new()))
}

/// FNV-1a over the ink and its size.
fn fingerprint(ink: &Ink) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for b in (ink.w as u64).to_le_bytes().into_iter().chain((ink.h as u64).to_le_bytes()) {
        eat(b);
    }
    for chunk in ink.on.chunks(8) {
        let mut byte = 0u8;
        for (i, on) in chunk.iter().enumerate() {
            if *on {
                byte |= 1 << i;
            }
        }
        eat(byte);
    }
    h
}

/// Reads a picture's tables, or takes the reading of the same picture read before.
fn read_cached(ink: &Ink) -> Arc<PictureRead> {
    let key = fingerprint(ink);
    if let Ok(c) = cache().lock()
        && let Some((_, r)) = c.iter().find(|(k, _)| *k == key)
    {
        return Arc::clone(r);
    }
    let r = Arc::new(raster_text::read_tables(ink));
    if let Ok(mut c) = cache().lock() {
        if c.len() >= CACHE {
            c.remove(0);
        }
        c.push((key, Arc::clone(&r)));
    }
    r
}

/// Reads the tables the page's pictures print: pictures of one grid that touch (strips of one
/// table) are read as one.
pub(crate) fn read(placed: &[Placed]) -> (Vec<PictureText>, PictureReport) {
    let mut report = PictureReport::default();
    let frames: Vec<(usize, Frame)> = placed
        .iter()
        .enumerate()
        .take(MAX_PICTURES)
        .filter(|(_, p)| worth_reading(&p.m))
        .filter_map(|(i, p)| frame(p).map(|f| (i, f)))
        .filter(|(_, f)| (f.w as u64) * (f.h as u64) >= MIN_PIXELS / 8)
        .collect();
    // groups: pictures of one grid that touch, transitively
    let n = frames.len();
    let mut group: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in i + 1..n {
            let (Some((_, a)), Some((_, b))) = (frames.get(i), frames.get(j)) else { continue };
            if same_grid(a, b) && touch(a, b) {
                let (gi, gj) = (group.get(i).copied().unwrap_or(i), group.get(j).copied().unwrap_or(j));
                if gi != gj {
                    for g in group.iter_mut() {
                        if *g == gj {
                            *g = gi;
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut roots: Vec<usize> = group.clone();
    roots.sort_unstable();
    roots.dedup();
    for root in roots {
        let members: Vec<&(usize, Frame)> = frames.iter().enumerate().filter(|(k, _)| group.get(*k) == Some(&root)).map(|(_, f)| f).collect();
        let Some((_, first)) = members.first().copied() else { continue };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (_, f) in &members {
            (x0, y0) = (x0.min(f.x), y0.min(f.y));
            (x1, y1) = (x1.max(f.x + f.w as f64), y1.max(f.y + f.h as f64));
        }
        let (cw, ch) = ((x1 - x0).round(), (y1 - y0).round());
        if !(cw.is_finite() && ch.is_finite() && cw >= 1.0 && ch >= 1.0) || (cw as u64) * (ch as u64) < MIN_PIXELS {
            continue;
        }
        // a photograph or rendering: judged on the whole picture (one strip of a table can run
        // down a column screened grey)
        let (mut mid, mut all) = (0.0, 0.0);
        for (i, _) in &members {
            if let Some(p) = placed.get(*i) {
                let n = f64::from(p.raster.width) * f64::from(p.raster.height);
                mid += mid_tones(p.raster) * n;
                all += n;
            }
        }
        if all > 0.0 && mid / all > MAX_MID_TONES {
            continue;
        }
        report.pictures += 1;
        if cw * ch > raster_text::MAX_PIXELS as f64 {
            report.too_large += 1;
            continue;
        }
        let (cw, ch) = (cw as usize, ch as usize);
        let mut ink = Ink { w: cw, h: ch, on: vec![false; cw * ch] };
        for (i, f) in &members {
            let Some(p) = placed.get(*i) else { continue };
            let (ox, oy) = ((f.x - x0).round() as i64, (f.y - y0).round() as i64);
            let Some(part) = Ink::from_rgba(&p.raster.rgba, f.w, f.h) else { continue };
            for y in 0..f.h {
                let ty = oy + y as i64;
                if ty < 0 || ty as usize >= ch {
                    continue;
                }
                for x in 0..f.w {
                    let tx = ox + x as i64;
                    if tx >= 0
                        && (tx as usize) < cw
                        && part.on.get(y * f.w + x).copied().unwrap_or(false)
                        && let Some(o) = ink.on.get_mut(ty as usize * cw + tx as usize)
                    {
                        *o = true;
                    }
                }
            }
        }
        let read = read_cached(&ink);
        report.tables += read.tables.len();
        // canvas pixel → page point
        let to_page = |x: f64, y: f64| {
            let (fx, fy) = ((x0 + x) * first.sx, (y0 + y) * first.sy);
            (fx * first.ex.0 + fy * first.ey.0, fx * first.ex.1 + fy * first.ey.1)
        };
        for s in &read.segments {
            report.rules.push(PictureRule { a: to_page(s[0], s[1]), b: to_page(s[2], s[3]) });
        }
        for l in &read.lines {
            let at = to_page(l.origin[0], l.origin[1]);
            let end = to_page(l.origin[0] + l.dir[0], l.origin[1] + l.dir[1]);
            let (dx, dy) = (end.0 - at.0, end.1 - at.1);
            let len = dx.hypot(dy);
            if !(len > 0.0 && at.0.is_finite() && at.1.is_finite()) {
                continue;
            }
            // the cap height across the line: up the picture is (dir.y, -dir.x) in pixels
            let up = (l.dir[1] * first.sx, -l.dir[0] * first.sy);
            let height = l.height * up.0.hypot(up.1);
            out.push(PictureText { at, dir: (dx / len, dy / len), height, value: l.text.clone(), confidence: l.confidence });
        }
    }
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster_text::tests::{table, turned};

    fn raster_of(ink: &Ink) -> Raster {
        let rgba: Vec<u8> = ink.on.iter().flat_map(|on| if *on { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        Raster::new(ink.w as u32, ink.h as u32, rgba).expect("raster")
    }

    fn rows() -> Vec<&'static [&'static str]> {
        vec![
            &["CKT", "BREAKER", "DESCRIPTION"],
            &["1", "20A-1P", "LIGHTING ROOM 104"],
            &["3", "30A-2P", "WATER HEATER WH-1"],
            &["5", "20A-1P", "SPARE"],
        ]
    }

    #[test]
    fn strips_of_one_table_read_as_one_picture() {
        // the table turned a quarter (as a sheet pasted sideways) and cut into strips across
        // its lines, each strip its own image; placed so the page shows the table upright
        let ink = turned(&table(&rows(), &[90, 200, 520], 22.0));
        let (w, h) = (ink.w, ink.h);
        let strips = 3;
        let mut parts = Vec::new();
        for s in 0..strips {
            let (y0, y1) = (s * h / strips, (s + 1) * h / strips);
            let part = Ink { w, h: y1 - y0, on: ink.on[y0 * w..y1 * w].to_vec() };
            parts.push((y0, raster_of(&part)));
        }
        // 0.24 pt per pixel (300 dpi), placed turned back: the picture's rows run up the page
        // (u = page +y) and its columns to the right (down the picture = page +x)
        let px = 0.24;
        let placed: Vec<Placed> = parts
            .iter()
            .map(|(y0, r)| {
                let (wu, hv) = (r.width as f64 * px, r.height as f64 * px);
                // the top-left pixel at (100 + y0 px, 400); the origin a picture height on
                Placed { m: [0.0, wu, -hv, 0.0, 100.0 + *y0 as f64 * px + hv, 400.0], raster: r }
            })
            .collect();
        let _ = h;
        let (texts, report) = read(&placed);
        assert_eq!(report.pictures, 1, "{report:?}");
        assert_eq!(report.tables, 1);
        let values: Vec<&str> = texts.iter().map(|t| t.value.as_str()).collect();
        for want in ["LIGHTING ROOM 104", "WATER HEATER WH-1", "20A-1P", "DESCRIPTION"] {
            assert!(values.contains(&want), "{want} not in {values:?}");
        }
        // upright on the page
        let t = texts.iter().find(|t| t.value == "DESCRIPTION").expect("read");
        assert!(t.dir.0 > 0.99, "{:?}", t.dir);
        assert!((t.height - 22.0 * px).abs() < 1.0, "{}", t.height);
        // left to right on the page in the table's order
        let x = |v: &str| texts.iter().find(|t| t.value == v).map_or(f64::NAN, |t| t.at.0);
        assert!(x("CKT") < x("BREAKER") && x("BREAKER") < x("DESCRIPTION"));
        let y = |v: &str| texts.iter().find(|t| t.value == v).map_or(f64::NAN, |t| t.at.1);
        assert!(y("CKT") > y("LIGHTING ROOM 104"), "rows run down the page");
    }

    /// A one-page PDF painting `rows` (true = black) as a 1-bit CCITT Group 4 image, `px` points
    /// a pixel, its top-left at (36, 756).
    fn fax_pdf(rows: &[Vec<bool>], px: f64) -> Vec<u8> {
        let (w, h) = (rows.first().map_or(0, Vec::len), rows.len());
        let data = crate::pdf_ccitt::tests::encode_g4(rows, w);
        let (wu, hv) = (w as f64 * px, h as f64 * px);
        let content = format!("q {wu:.3} 0 0 {hv:.3} 36 {:.3} cm /Im1 Do Q\n", 756.0 - hv);
        let mut objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        ];
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns {w} /Rows {h} >> /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        image.extend(&data);
        image.extend(b"\nendstream");
        objs.push(image);
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            out.extend(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// Q6895: a schedule printed as a 1-bit CCITT fax picture (as scanned sheets and pasted
    /// spreadsheet tables are stored) is decoded and read into text where it prints, in the
    /// picture-reading style, with its rules as lines; the reading is off when asked.
    #[test]
    fn a_fax_picture_of_a_table_imports_as_text_and_rules() {
        let ink = table(&rows(), &[90, 200, 520], 22.0);
        let bits: Vec<Vec<bool>> = (0..ink.h).map(|y| (0..ink.w).map(|x| ink.get(x as i64, y as i64)).collect()).collect();
        let pdf = fax_pdf(&bits, 0.24);
        let (d, report) = crate::pdf_read::read_json(&pdf, &serde_json::json!({"page": 1, "images": false})).expect("read");
        let texts: Vec<(String, String, String)> = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                cadaddy_doc::EntityKind::Text(t) => Some((t.value.clone(), t.style.clone(), e.common.layer.to_string())),
                _ => None,
            })
            .collect();
        for want in ["LIGHTING ROOM 104", "WATER HEATER WH-1", "20A-1P", "BREAKER"] {
            let t = texts.iter().find(|t| t.0 == want).unwrap_or_else(|| panic!("{want} not in {texts:?} ({report})"));
            assert!(is_picture_style(&t.1), "{t:?}");
            assert!(crate::pdf_read::is_ocr_style(&t.1), "readers that skip OCR readings skip these too");
            assert_eq!(t.2, PICTURE_TEXT_LAYER);
        }
        let rules =
            d.model.iter().filter(|e| matches!(e.kind, cadaddy_doc::EntityKind::Line(_)) && e.common.layer.to_string() == PICTURE_TEXT_LAYER).count();
        assert!(rules >= 5 + 4, "the table's 5 row rules and 4 column rules: {rules}");
        assert!(report["notes"].to_string().contains("tables printed as pictures"), "{report}");
        // read where the picture prints them: the header row above the rows
        let y = |v: &str| {
            d.model
                .iter()
                .find_map(|e| match &e.kind {
                    cadaddy_doc::EntityKind::Text(t) if t.value == v => Some(t.insert.y),
                    _ => None,
                })
                .unwrap_or(f64::NAN)
        };
        assert!(y("BREAKER") > y("SPARE"));
        // asked not to read pictures: nothing read
        let (d, _) = crate::pdf_read::read_json(&pdf, &serde_json::json!({"page": 1, "images": false, "pictureText": false})).expect("read");
        assert!(!d.model.iter().any(|e| matches!(&e.kind, cadaddy_doc::EntityKind::Text(t) if is_picture_style(&t.style))));
    }

    /// Q6972: a job imports each sheet once per stage; a page's pictures are decoded and read
    /// the first time only, and every later import of the page gives the same reading.
    #[test]
    fn a_page_read_again_does_not_decode_its_pictures_again() {
        // rows of its own, so no other test has read this file before
        let rows: Vec<&[&str]> = vec![&["MARK", "SIZE", "REMARKS"], &["7", "40A-3P", "PUMP P-9 FEED"], &["9", "15A-1P", "EXIT SIGNS EAST"]];
        let ink = table(&rows, &[90, 200, 520], 22.0);
        let bits: Vec<Vec<bool>> = (0..ink.h).map(|y| (0..ink.w).map(|x| ink.get(x as i64, y as i64)).collect()).collect();
        let pdf = fax_pdf(&bits, 0.24);
        // read again with another option that doesn't change the pictures (not the page reading
        // kept for the same options)
        let read = |markups: bool| {
            let before = crate::pdf_read::PICTURE_DECODES.with(std::cell::Cell::get);
            let (d, _) = crate::pdf_read::read_json(&pdf, &serde_json::json!({"page": 1, "images": false, "markups": markups})).expect("read");
            let decoded = crate::pdf_read::PICTURE_DECODES.with(std::cell::Cell::get) - before;
            let mut texts: Vec<String> = d
                .model
                .iter()
                .filter_map(|e| match &e.kind {
                    cadaddy_doc::EntityKind::Text(t) if is_picture_style(&t.style) => Some(t.value.clone()),
                    _ => None,
                })
                .collect();
            texts.sort();
            (decoded, texts)
        };
        let (first_decodes, first) = read(true);
        assert_eq!(first_decodes, 1, "the picture is decoded the first time");
        assert!(first.iter().any(|t| t == "PUMP P-9 FEED"), "{first:?}");
        let (again_decodes, again) = read(false);
        assert_eq!(again_decodes, 0, "the page's pictures were read before");
        assert_eq!(again, first, "the same reading");
    }

    /// A table cut in strips where one strip runs down a column screened grey: the picture as a
    /// whole is paper and ink, so it is read (the strip alone looks like a photograph).
    #[test]
    fn a_strip_down_a_screened_column_is_read_with_the_rest() {
        let ink = table(&rows(), &[90, 200, 520], 22.0);
        let (w, h) = (ink.w, ink.h);
        // three strips side by side; the narrow middle one is screened grey under its ink
        let cuts = [0, w / 2, w / 2 + w / 5, w];
        let mut parts = Vec::new();
        for k in 0..3 {
            let (x0, x1) = (cuts[k], cuts[k + 1]);
            let rgba: Vec<u8> = (0..h)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let g = if ink.get(x as i64, y as i64) {
                        0
                    } else if k == 1 {
                        150
                    } else {
                        255
                    };
                    [g, g, g, 255]
                })
                .collect();
            parts.push((x0, Raster::new((x1 - x0) as u32, h as u32, rgba).expect("raster")));
        }
        assert!(mid_tones(&parts[1].1) > MAX_MID_TONES, "the strip alone looks like a photograph");
        let px = 0.24;
        let placed: Vec<Placed> = parts
            .iter()
            .map(|(x0, r)| Placed { m: [r.width as f64 * px, 0.0, 0.0, h as f64 * px, 20.0 + *x0 as f64 * px, 300.0], raster: r })
            .collect();
        let (texts, report) = read(&placed);
        assert_eq!(report.pictures, 1, "{report:?}");
        let values: Vec<&str> = texts.iter().map(|t| t.value.as_str()).collect();
        assert!(values.contains(&"LIGHTING ROOM 104") && values.contains(&"20A-1P"), "{values:?}");
    }

    /// A photograph (mid-tones all over) with ruled edges in it is no table: not read.
    #[test]
    fn photographs_are_not_read() {
        let ink = table(&rows(), &[90, 200, 520], 22.0);
        let rgba: Vec<u8> = ink
            .on
            .iter()
            .enumerate()
            .flat_map(|(i, on)| {
                let g = if *on { 0 } else { 90 + ((i * 2_654_435_761) >> 9) as u8 % 80 };
                [g, g, g, 255]
            })
            .collect();
        let r = Raster::new(ink.w as u32, ink.h as u32, rgba).expect("raster");
        let placed = [Placed { m: [ink.w as f64 * 0.24, 0.0, 0.0, ink.h as f64 * 0.24, 10.0, 10.0], raster: &r }];
        let (texts, report) = read(&placed);
        assert!(texts.is_empty() && report.pictures == 0, "{report:?}");
    }

    #[test]
    fn small_pictures_are_not_read() {
        let r = raster_of(&table(&rows(), &[90, 200, 520], 22.0));
        // a 30-point logo
        let placed = [Placed { m: [30.0, 0.0, 0.0, 30.0, 10.0, 10.0], raster: &r }];
        let (texts, report) = read(&placed);
        assert!(texts.is_empty());
        assert_eq!(report.pictures, 0);
    }
}
