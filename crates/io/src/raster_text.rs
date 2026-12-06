//! Reading tables printed as pictures: a schedule pasted into a sheet as a raster image (a
//! spreadsheet's table, a scanned schedule, strips of one table cut into several images) holds
//! its rows only as pixels. This reads them back as lines of text the table readers take like
//! any text table.
//!
//! 1. **Rules**: long straight runs of ink, across and down, are the table's rules; they are
//!    taken out of the ink, so a letter touching a rule stands alone. A region is a table when
//!    three or more parallel rules of one extent are crossed by two or more rules the other way
//!    (a plan's walls seldom line up so). Only tables are read.
//! 2. **Direction**: a table pasted turned a quarter reads down the page; the letters' neighbours
//!    say which way its lines run, and the reading that matches the font best says which way up.
//! 3. **Lines and characters**: letter-sized blobs side by side form a line (never across a
//!    column rule); blobs over one another (a quote's two ticks, a colon) are one character.
//! 4. **Characters**: each is thinned to its centre line and matched against CADaddy's own stroke
//!    font (and a few sans-serif forms of its letters, drawn here), fitted to the character's
//!    width, by chamfer distance in the line's frame (baseline and cap height).
//! 5. **Shapes**: a print sets every `1` alike, so characters of one shape are one letter: each
//!    shape's reading is the best over all its copies, and a shape that reads as a letter that
//!    looks like a digit (`I`/`1`, `O`/`0`, `S`/`5`, ...) is the one its neighbours say it is
//!    (digits among digits, letters among letters).
//!
//! No outside model, font or data: the templates are the stroke font's. Every count and size is
//! capped (the images are hostile input).

use cadaddy_geom::Vec2;
use std::collections::HashMap;

/// Most pixels a picture read may have (a 36" x 24" sheet at 300 dpi is 78 M).
pub const MAX_PIXELS: usize = 120_000_000;
/// Most blobs looked at in one picture.
const MAX_COMPS: usize = 400_000;
/// Most lines read off one picture.
const MAX_LINES: usize = 50_000;
/// Most characters in one line.
const MAX_LINE_CHARS: usize = 300;
/// Most rules kept in each direction.
const MAX_RULES: usize = 20_000;
/// The characters read: what schedules print.
pub const CHARSET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-/.,'\"()&#%*:+=@";
/// Grid units per cap height in the matching frame.
const UNIT: f64 = 30.0;
const GRID_W: usize = 78;
const GRID_H: usize = 57;
/// Scores are in twentieths of a cap height (grid units scaled).
const SCORE_UNIT: f64 = UNIT / 20.0;
/// The baseline's row from the grid's bottom, in cap heights.
const BELOW: f64 = 0.45;
/// A character this sure (0–1) or less is unsure.
pub const UNSURE: f64 = 0.55;

/// Ink: `w × h`, row by row from the top.
#[derive(Clone, Debug, Default)]
pub struct Ink {
    pub w: usize,
    pub h: usize,
    pub on: Vec<bool>,
}

impl Ink {
    /// Ink where an RGBA picture is dark (transparent pixels are paper).
    pub fn from_rgba(rgba: &[u8], w: usize, h: usize) -> Option<Ink> {
        let n = w.checked_mul(h)?;
        if n > MAX_PIXELS || rgba.len() < n.checked_mul(4)? {
            return None;
        }
        let on = rgba
            .chunks_exact(4)
            .take(n)
            .map(|p| {
                let (r, g, b, a) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]), u32::from(p[3]));
                let grey = (r * 3 + g * 6 + b) / 10;
                // over white paper
                let shown = (grey * a + 255 * (255 - a)) / 255;
                shown < 128
            })
            .collect();
        Some(Ink { w, h, on })
    }

    #[inline]
    pub fn get(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.on.get(y as usize * self.w + x as usize).copied().unwrap_or(false)
    }

    #[inline]
    fn set(&mut self, x: usize, y: usize, v: bool) {
        if x < self.w
            && let Some(p) = self.on.get_mut(y * self.w + x)
        {
            *p = v;
        }
    }

    /// The part `[x0, x1) × [y0, y1)` turned `quarter` quarter turns clockwise.
    fn crop_turned(&self, b: [usize; 4], quarter: u8) -> Ink {
        let [x0, y0, x1, y1] = b;
        let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let (w, h) = if quarter % 2 == 1 { (ch, cw) } else { (cw, ch) };
        let mut out = Ink { w, h, on: vec![false; w * h] };
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = Turn { quarter, w: cw, h: ch }.source(x, y);
                if self.get((x0 + sx) as i64, (y0 + sy) as i64) {
                    out.set(x, y, true);
                }
            }
        }
        out
    }
}

/// A crop turned upright: maps its pixels back to the crop's.
#[derive(Clone, Copy, Debug)]
struct Turn {
    quarter: u8,
    /// The crop's size before turning.
    w: usize,
    h: usize,
}

impl Turn {
    /// The crop pixel the turned pixel (x, y) shows.
    fn source(&self, x: usize, y: usize) -> (usize, usize) {
        match self.quarter % 4 {
            0 => (x, y),
            // clockwise a quarter: turned (x, y) shows crop (y, h - 1 - x)
            1 => (y, self.h.saturating_sub(1 + x)),
            2 => (self.w.saturating_sub(1 + x), self.h.saturating_sub(1 + y)),
            _ => (self.w.saturating_sub(1 + y), x),
        }
    }

    /// A turned point (pixel edges, continuous) in the crop's frame.
    fn point(&self, x: f64, y: f64) -> (f64, f64) {
        let (w, h) = (self.w as f64, self.h as f64);
        match self.quarter % 4 {
            0 => (x, y),
            1 => (y, h - x),
            2 => (w - x, h - y),
            _ => (w - y, x),
        }
    }
}

/// A connected blob of ink (8-connected): its box (inclusive, pixels, y down) and pixel count.
#[derive(Clone, Copy, Debug, Default)]
struct Comp {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    n: usize,
}

impl Comp {
    fn w(&self) -> usize {
        self.x1 + 1 - self.x0
    }
    fn h(&self) -> usize {
        self.y1 + 1 - self.y0
    }
}

/// The blobs of `ink` (at most [`MAX_COMPS`]) and each pixel's blob (`u32::MAX` for paper).
fn components(ink: &Ink) -> (Vec<Comp>, Vec<u32>) {
    let (w, h) = (ink.w, ink.h);
    let mut label = vec![u32::MAX; ink.on.len()];
    let mut out: Vec<Comp> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..ink.on.len().min(w.saturating_mul(h)) {
        if label.get(start).copied() != Some(u32::MAX) || !ink.on.get(start).copied().unwrap_or(false) {
            continue;
        }
        if out.len() >= MAX_COMPS {
            break;
        }
        let id = out.len() as u32;
        if let Some(l) = label.get_mut(start) {
            *l = id;
        }
        stack.clear();
        stack.push(start);
        let mut c = Comp { x0: usize::MAX, y0: usize::MAX, x1: 0, y1: 0, n: 0 };
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            (c.x0, c.y0, c.x1, c.y1) = (c.x0.min(x), c.y0.min(y), c.x1.max(x), c.y1.max(y));
            c.n += 1;
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if (dx == 0 && dy == 0) || nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if ink.on.get(j).copied().unwrap_or(false) && label.get(j).copied() == Some(u32::MAX) {
                        if let Some(l) = label.get_mut(j) {
                            *l = id;
                        }
                        stack.push(j);
                    }
                }
            }
        }
        out.push(c);
    }
    (out, label)
}

/// A rule: a long straight run of ink, `at` across (its rows or columns `at[0]..=at[1]`),
/// `lo..=hi` along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub at: [usize; 2],
    pub lo: usize,
    pub hi: usize,
}

/// The rules of `ink` along rows (`down` false) or columns: runs at least `min_len` long,
/// pieces in neighbouring rows overlapping along joined into one rule.
fn rules(ink: &Ink, min_len: usize, down: bool) -> Vec<Rule> {
    let (n_lines, len) = if down { (ink.w, ink.h) } else { (ink.h, ink.w) };
    let at = |line: usize, k: usize| if down { ink.get(line as i64, k as i64) } else { ink.get(k as i64, line as i64) };
    let mut open: Vec<Rule> = Vec::new();
    let mut done: Vec<Rule> = Vec::new();
    for line in 0..n_lines {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut k = 0;
        while k < len {
            if !at(line, k) {
                k += 1;
                continue;
            }
            let s = k;
            while k < len && at(line, k) {
                k += 1;
            }
            if k - s >= min_len {
                runs.push((s, k - 1));
            }
        }
        let mut next_open: Vec<Rule> = Vec::new();
        for (lo, hi) in runs {
            // joins a rule open on the line before that it overlaps mostly
            let joined = open.iter().position(|r| {
                let ov = r.hi.min(hi) as i64 - r.lo.max(lo) as i64;
                ov > 0 && ov as f64 >= 0.8 * (hi - lo).min(r.hi - r.lo) as f64
            });
            match joined {
                Some(i) => {
                    let mut r = open.swap_remove(i);
                    r.at[1] = line;
                    r.lo = r.lo.min(lo);
                    r.hi = r.hi.max(hi);
                    next_open.push(r);
                }
                None => next_open.push(Rule { at: [line, line], lo, hi }),
            }
        }
        done.append(&mut open);
        open = next_open;
        if done.len() > MAX_RULES {
            break;
        }
    }
    done.append(&mut open);
    // thick runs are filled shapes (a black bar, a title band), not rules
    done.retain(|r| r.at[1] - r.at[0] < (r.hi - r.lo) / 4 + 1 && r.at[1] - r.at[0] <= 24);
    done.truncate(MAX_RULES);
    done
}

/// Takes the rules' pixels out of the ink (into `mask`).
fn remove_rules(ink: &mut Ink, mask: &mut Ink, rules: &[Rule], down: bool) {
    for r in rules {
        for a in r.at[0]..=r.at[1] {
            for k in r.lo..=r.hi {
                let (x, y) = if down { (a, k) } else { (k, a) };
                ink.set(x, y, false);
                mask.set(x, y, true);
            }
        }
    }
}

/// Lettering under this cap height (pixels) is too small to read (specks, a seal's texture).
const MIN_CAP_PX: f64 = 8.0;
/// A table's row is at most this many letters tall (a cell's lines wrapped, its padding).
const ROW_LETTERS: usize = 16;

/// Table regions: boxes `[x0, y0, x1, y1)` where three or more parallel rules of one extent are
/// crossed by two or more rules the other way.
fn tables(across: &[Rule], down: &[Rule], w: usize, h: usize) -> Vec<[usize; 4]> {
    let mut out: Vec<[usize; 4]> = Vec::new();
    for (rows, cols, rows_down) in [(across, down, false), (down, across, true)] {
        let tol = |len: usize| (len / 50).max(4);
        let mut used = vec![false; rows.len()];
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by_key(|&i| rows.get(i).map_or(0, |r| r.lo));
        for &i in &order {
            let Some(a) = rows.get(i).copied() else { continue };
            if used.get(i).copied().unwrap_or(true) {
                continue;
            }
            let t = tol(a.hi - a.lo);
            let same: Vec<usize> =
                order.iter().copied().filter(|&j| rows.get(j).is_some_and(|b| a.lo.abs_diff(b.lo) <= t && a.hi.abs_diff(b.hi) <= t)).collect();
            if same.len() < 3 {
                continue;
            }
            let first = same.iter().filter_map(|&j| rows.get(j)).map(|r| r.at[0]).min().unwrap_or(0);
            let last = same.iter().filter_map(|&j| rows.get(j)).map(|r| r.at[1]).max().unwrap_or(0);
            // crossing rules: inside the extent, spanning at least two of the rows' gaps
            let crossing = cols
                .iter()
                .filter(|c| {
                    c.at[0] + t >= a.lo
                        && c.at[1] <= a.hi + t
                        && c.lo + t >= first
                        && c.hi <= last + t
                        && same.iter().filter_map(|&j| rows.get(j)).filter(|r| r.at[0] + 2 >= c.lo && r.at[1] <= c.hi + 2).count() >= 2
                })
                .count();
            if crossing < 2 {
                continue;
            }
            for &j in &same {
                if let Some(u) = used.get_mut(j) {
                    *u = true;
                }
            }
            let b = if rows_down { [first, a.lo, last + 1, a.hi + 1] } else { [a.lo, first, a.hi + 1, last + 1] };
            out.push([b[0].min(w), b[1].min(h), b[2].min(w), b[3].min(h)]);
        }
    }
    // overlapping regions are one
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..out.len() {
            for j in i + 1..out.len() {
                let (Some(a), Some(b)) = (out.get(i).copied(), out.get(j).copied()) else { continue };
                if a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3] {
                    if let Some(x) = out.get_mut(i) {
                        *x = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
                    }
                    out.swap_remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    out
}

/// Least share of a table region's height (or width) that row-spaced rules span.
const MIN_ROW_COVERAGE: f64 = 0.5;

/// The share of a region spanned by gaps between its parallel rules that are a row's height (a
/// letter to [`ROW_LETTERS`] letters): its rows across, or (a table turned a quarter) down.
fn row_coverage(r: [usize; 4], across: &[Rule], down: &[Rule], letter: usize) -> f64 {
    let [x0, y0, x1, y1] = r;
    let share = |rules: &[Rule], down: bool| {
        let (lo, hi, from, to) = if down { (x0, x1, y0, y1) } else { (y0, y1, x0, x1) };
        let extent = hi.saturating_sub(lo);
        if extent == 0 {
            return 0.0;
        }
        // rules inside the region reaching a good part of its other extent
        let mut ats: Vec<usize> = rules
            .iter()
            .filter(|q| q.at[0] >= lo && q.at[1] <= hi && q.hi.min(to).saturating_sub(q.lo.max(from)) * 4 >= to.saturating_sub(from))
            .map(|q| q.at[0])
            .collect();
        ats.sort_unstable();
        ats.dedup_by(|a, b| a.abs_diff(*b) <= 3);
        let spanned: usize = ats
            .windows(2)
            .filter_map(|g| if let [a, b] = g { Some(b - a) } else { None })
            .filter(|d| *d >= letter && *d <= ROW_LETTERS * letter)
            .sum();
        spanned as f64 / extent as f64
    };
    share(across, false).max(share(down, true))
}

/// Regions grown by `pad` pixels each way (inside the picture), overlapping ones merged.
fn pad_regions(regions: &[[usize; 4]], pad: usize, w: usize, h: usize) -> Vec<[usize; 4]> {
    let mut out: Vec<[usize; 4]> =
        regions.iter().map(|r| [r[0].saturating_sub(pad), r[1].saturating_sub(pad), (r[2] + pad).min(w), (r[3] + pad).min(h)]).collect();
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..out.len() {
            for j in i + 1..out.len() {
                let (Some(a), Some(b)) = (out.get(i).copied(), out.get(j).copied()) else { continue };
                if a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3] {
                    if let Some(x) = out.get_mut(i) {
                        *x = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
                    }
                    out.swap_remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Templates and matching
// ---------------------------------------------------------------------------------------------

/// A template: sample points along a character's strokes (grid units, x centred on the
/// character), its distance field, and its width.
struct Template {
    ch: char,
    pts: Vec<[f64; 2]>,
    dist: Vec<f32>,
    width: f64,
    /// Lowest and highest point, grid units from the grid's bottom.
    lo: f64,
    hi: f64,
}

/// Sans-serif forms of letters the stroke font draws otherwise (as printed by spreadsheets and
/// office fonts): strokes in cap heights, x from the character's left.
const SANS: &[(char, &[&[(f64, f64)]])] = &[
    ('1', &[&[(0.12, 0.78), (0.42, 1.0), (0.42, 0.0)]]),
    ('I', &[&[(0.0, 0.0), (0.0, 1.0)]]),
    ('M', &[&[(0.0, 0.0), (0.0, 1.0), (0.42, 0.0), (0.84, 1.0), (0.84, 0.0)]]),
    ('W', &[&[(0.0, 1.0), (0.26, 0.0), (0.55, 1.0), (0.84, 0.0), (1.1, 1.0)]]),
    ('J', &[&[(0.5, 1.0), (0.5, 0.25), (0.42, 0.06), (0.25, 0.0), (0.08, 0.06), (0.0, 0.25)]]),
    (
        'G',
        &[&[
            (0.82, 0.72),
            (0.7, 0.92),
            (0.45, 1.0),
            (0.2, 0.92),
            (0.05, 0.72),
            (0.0, 0.5),
            (0.05, 0.28),
            (0.2, 0.08),
            (0.45, 0.0),
            (0.7, 0.08),
            (0.84, 0.25),
            (0.84, 0.45),
            (0.5, 0.45),
        ]],
    ),
    (
        'O',
        &[&[
            (0.45, 1.0),
            (0.2, 0.92),
            (0.05, 0.72),
            (0.0, 0.5),
            (0.05, 0.28),
            (0.2, 0.08),
            (0.45, 0.0),
            (0.7, 0.08),
            (0.85, 0.28),
            (0.9, 0.5),
            (0.85, 0.72),
            (0.7, 0.92),
            (0.45, 1.0),
        ]],
    ),
    (
        '0',
        &[&[
            (0.28, 1.0),
            (0.1, 0.9),
            (0.02, 0.7),
            (0.0, 0.5),
            (0.02, 0.3),
            (0.1, 0.1),
            (0.28, 0.0),
            (0.46, 0.1),
            (0.54, 0.3),
            (0.56, 0.5),
            (0.54, 0.7),
            (0.46, 0.9),
            (0.28, 1.0),
        ]],
    ),
    (
        'Q',
        &[
            &[
                (0.45, 1.0),
                (0.2, 0.92),
                (0.05, 0.72),
                (0.0, 0.5),
                (0.05, 0.28),
                (0.2, 0.08),
                (0.45, 0.0),
                (0.7, 0.08),
                (0.85, 0.28),
                (0.9, 0.5),
                (0.85, 0.72),
                (0.7, 0.92),
                (0.45, 1.0),
            ],
            &[(0.55, 0.2), (0.92, -0.08)],
        ],
    ),
    (
        'C',
        &[&[
            (0.82, 0.75),
            (0.68, 0.94),
            (0.45, 1.0),
            (0.2, 0.92),
            (0.05, 0.72),
            (0.0, 0.5),
            (0.05, 0.28),
            (0.2, 0.08),
            (0.45, 0.0),
            (0.68, 0.06),
            (0.82, 0.25),
        ]],
    ),
    ('(', &[&[(0.25, 1.08), (0.08, 0.8), (0.0, 0.4), (0.08, 0.0), (0.25, -0.28)]]),
    (')', &[&[(0.0, 1.08), (0.17, 0.8), (0.25, 0.4), (0.17, 0.0), (0.0, -0.28)]]),
    ('/', &[&[(0.0, -0.02), (0.36, 1.0)]]),
    (
        '3',
        &[&[
            (0.05, 0.88),
            (0.25, 1.0),
            (0.48, 0.98),
            (0.62, 0.85),
            (0.6, 0.66),
            (0.45, 0.55),
            (0.25, 0.53),
            (0.47, 0.51),
            (0.65, 0.4),
            (0.68, 0.2),
            (0.55, 0.04),
            (0.3, 0.0),
            (0.05, 0.08),
        ]],
    ),
    (
        '6',
        &[&[
            (0.6, 0.85),
            (0.45, 1.0),
            (0.25, 0.98),
            (0.08, 0.8),
            (0.0, 0.5),
            (0.02, 0.2),
            (0.15, 0.03),
            (0.33, 0.0),
            (0.52, 0.05),
            (0.62, 0.2),
            (0.62, 0.38),
            (0.5, 0.55),
            (0.32, 0.6),
            (0.12, 0.52),
            (0.02, 0.38),
        ]],
    ),
    ('-', &[&[(0.0, 0.36), (0.32, 0.36)]]),
    ('.', &[&[(0.0, 0.0)]]),
    (',', &[&[(0.05, 0.08), (0.05, 0.0), (0.0, -0.18)]]),
    (
        '8',
        &[
            &[(0.31, 1.0), (0.12, 0.93), (0.07, 0.77), (0.12, 0.61), (0.31, 0.55), (0.5, 0.61), (0.55, 0.77), (0.5, 0.93), (0.31, 1.0)],
            &[(0.31, 0.55), (0.08, 0.47), (0.02, 0.27), (0.08, 0.07), (0.31, 0.0), (0.54, 0.07), (0.6, 0.27), (0.54, 0.47), (0.31, 0.55)],
        ],
    ),
    (
        '&',
        &[&[
            (0.85, 0.0),
            (0.2, 0.68),
            (0.15, 0.85),
            (0.3, 1.0),
            (0.48, 0.92),
            (0.5, 0.75),
            (0.05, 0.38),
            (0.0, 0.18),
            (0.15, 0.02),
            (0.38, 0.0),
            (0.6, 0.12),
            (0.78, 0.38),
        ]],
    ),
    ('*', &[&[(0.3, 1.0), (0.3, 0.6)], &[(0.1, 0.9), (0.5, 0.7)], &[(0.5, 0.9), (0.1, 0.7)]]),
    (
        '%',
        &[
            &[(0.2, 1.0), (0.05, 0.9), (0.05, 0.65), (0.2, 0.55), (0.35, 0.65), (0.35, 0.9), (0.2, 1.0)],
            &[(0.75, 1.0), (0.15, 0.0)],
            &[(0.75, 0.45), (0.6, 0.35), (0.6, 0.1), (0.75, 0.0), (0.9, 0.1), (0.9, 0.35), (0.75, 0.45)],
        ],
    ),
];

fn templates() -> &'static [Template] {
    static T: std::sync::OnceLock<Vec<Template>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut out: Vec<Template> = CHARSET.chars().filter_map(|c| template_of(c, &stroke_font(c))).collect();
        for (c, strokes) in SANS {
            let s: Vec<Vec<Vec2>> = strokes.iter().map(|st| st.iter().map(|(x, y)| Vec2::new(x * UNIT, y * UNIT)).collect()).collect();
            if let Some(t) = template_of(*c, &s) {
                out.push(t);
            }
        }
        out
    })
}

/// The stroke font's strokes of `c` at cap height [`UNIT`].
fn stroke_font(c: char) -> Vec<Vec<Vec2>> {
    cadaddy_fonts::shape_stroke(&c.to_string(), UNIT, 1.0, 0.0).outlines()
}

fn template_of(c: char, strokes: &[Vec<Vec2>]) -> Option<Template> {
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in strokes.iter().flatten() {
        (x0, x1) = (x0.min(p.x), x1.max(p.x));
    }
    if !x0.is_finite() {
        return None;
    }
    let cx = (x0 + x1) / 2.0;
    let to_grid = |p: Vec2| [p.x - cx + GRID_W as f64 / 2.0, p.y + BELOW * UNIT];
    let mut pts = Vec::new();
    for s in strokes {
        for seg in s.windows(2) {
            let (Some(a), Some(b)) = (seg.first(), seg.get(1)) else { continue };
            let n = ((a.dist(*b) * 2.0).ceil() as usize).clamp(1, 400);
            for k in 0..=n {
                let t = k as f64 / n as f64;
                pts.push(to_grid(*a + (*b - *a) * t));
            }
        }
        if s.len() == 1
            && let Some(a) = s.first()
        {
            pts.push(to_grid(*a));
        }
    }
    let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p[1]), h.max(p[1])));
    let dist = field(&pts);
    Some(Template { ch: c, pts, dist, width: x1 - x0, lo, hi })
}

/// Distance (grid units) from each grid cell to the nearest of `pts`.
fn field(pts: &[[f64; 2]]) -> Vec<f32> {
    let mut on = vec![false; GRID_W * GRID_H];
    for p in pts {
        let (x, y) = (p[0].floor(), p[1].floor());
        if x >= 0.0
            && y >= 0.0
            && (x as usize) < GRID_W
            && (y as usize) < GRID_H
            && let Some(o) = on.get_mut(y as usize * GRID_W + x as usize)
        {
            *o = true;
        }
    }
    distance(&on, GRID_W, GRID_H)
}

/// Chamfer distance field (weights 1 and 1.4).
///
/// Worked on a copy with a border one cell wide that stays far (as a cell off the grid reads), so
/// each cell's neighbours are read straight (Q6972: every character's shape makes one; a picture
/// of a sheet of tables has tens of thousands).
fn distance(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    let big = 1e6f32;
    let pw = w + 2;
    let mut d = vec![big; pw * (h + 2)];
    for (i, &o) in on.iter().enumerate().take(w * h) {
        if o && let Some(c) = d.get_mut((i / w + 1) * pw + i % w + 1) {
            *c = 0.0;
        }
    }
    // forward: from the cells before (left, above, above-left, above-right); then back from the
    // cells after
    for pass in 0..2 {
        for k in 0..h {
            let y = if pass == 0 { k + 1 } else { h - k };
            let (row, next) = (y * pw, if pass == 0 { (y - 1) * pw } else { (y + 1) * pw });
            for j in 0..w {
                let x = if pass == 0 { j + 1 } else { w - j };
                let (xs, xo) = if pass == 0 { (x - 1, x + 1) } else { (x + 1, x - 1) };
                let (Some(&v), Some(&a), Some(&b), Some(&c), Some(&e)) =
                    (d.get(row + x), d.get(row + xs), d.get(next + x), d.get(next + xs), d.get(next + xo))
                else {
                    continue;
                };
                let v = v.min(a + 1.0).min(b + 1.0).min(c + 1.4).min(e + 1.4);
                if let Some(cell) = d.get_mut(row + x) {
                    *cell = v;
                }
            }
        }
    }
    (0..h).flat_map(|y| (0..w).map(move |x| (y + 1) * pw + x + 1)).map(|i| d.get(i).copied().unwrap_or(big)).collect()
}

fn sample(d: &[f32], p: [f64; 2]) -> f64 {
    let (x, y) = (p[0].floor(), p[1].floor());
    if x < 0.0 || y < 0.0 || x as usize >= GRID_W || y as usize >= GRID_H {
        return 8.0 * SCORE_UNIT;
    }
    // a point within a cell's reach of a stroke is on it (the grid's own coarseness)
    d.get(y as usize * GRID_W + x as usize).map_or(8.0 * SCORE_UNIT, |&v| (f64::from(v) - 0.75).clamp(0.0, 8.0 * SCORE_UNIT))
}

/// Thins a small bitmap to its centre lines (Zhang–Suen).
fn thin(px: &mut [bool], w: usize, h: usize) {
    let at = |px: &[bool], x: i64, y: i64| {
        x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && px.get(y as usize * w + x as usize).copied().unwrap_or(false)
    };
    for _ in 0..64 {
        let mut changed = false;
        for step in 0..2 {
            let mut del = Vec::new();
            for y in 0..h as i64 {
                for x in 0..w as i64 {
                    if !at(px, x, y) {
                        continue;
                    }
                    let n = [
                        at(px, x, y - 1),
                        at(px, x + 1, y - 1),
                        at(px, x + 1, y),
                        at(px, x + 1, y + 1),
                        at(px, x, y + 1),
                        at(px, x - 1, y + 1),
                        at(px, x - 1, y),
                        at(px, x - 1, y - 1),
                    ];
                    let b = n.iter().filter(|v| **v).count();
                    // 3, not Zhang and Suen's 2: a stroke two pixels wide on a slant isn't
                    // thinned away (Lü and Wang's correction)
                    if !(3..=6).contains(&b) {
                        continue;
                    }
                    let a = (0..8).filter(|&i| !n[i] && n[(i + 1) % 8]).count();
                    if a != 1 {
                        continue;
                    }
                    let (p2, p4, p6, p8) = (n[0], n[2], n[4], n[6]);
                    let ok = if step == 0 { !p4 || !p6 || (!p2 && !p8) } else { !p2 || !p8 || (!p4 && !p6) };
                    if ok {
                        del.push(y as usize * w + x as usize);
                    }
                }
            }
            if !del.is_empty() {
                changed = true;
            }
            for i in del {
                if let Some(p) = px.get_mut(i) {
                    *p = false;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// One character to read: its centre-line points in the grid (x centred on the character), its
/// width and height in grid units, and its lowest and highest grid row.
#[derive(Clone, Debug)]
struct Shape {
    pts: Vec<[f64; 2]>,
    dist: Vec<f32>,
    width: f64,
    lo: f64,
    hi: f64,
    /// The character's pixels (its box, row by row), for telling shapes apart.
    bits: Vec<bool>,
    /// Its ink pixel count.
    ink: usize,
    /// Its box in its own pixels, for grouping copies.
    w: usize,
    h: usize,
}

/// The shape of the ink of `comps` (upright pixels) in a line with baseline `base` (y, pixel
/// rows, down) and cap height `cap` pixels.
fn shape(ink: &Ink, comps: &[Comp], ch: &Char, base: f64, cap: f64, pen: f64) -> Option<Shape> {
    let (mut y0, mut y1) = (usize::MAX, 0);
    for c in ch.comps.iter().filter_map(|&i| comps.get(i)) {
        (y0, y1) = (y0.min(c.y0), y1.max(c.y1));
    }
    // the character's columns (a part of a blob when touching letters were cut apart)
    let (x0, x1) = (ch.lo.max(0.0) as usize, (ch.hi.max(1.0) as usize).saturating_sub(1));
    if x0 > x1 || y0 > y1 || cap <= 0.0 {
        return None;
    }
    let inked = |y: usize| (x0..=x1).any(|x| ink.get(x as i64, y as i64));
    while y0 < y1 && !inked(y0) {
        y0 += 1;
    }
    while y1 > y0 && !inked(y1) {
        y1 -= 1;
    }
    let (w, h) = (x1 + 1 - x0, y1 + 1 - y0);
    if w.saturating_mul(h) > 1 << 20 {
        return None;
    }
    let mut px: Vec<bool> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| ink.get((x0 + x) as i64, (y0 + y) as i64)).collect();
    let bits = px.clone();
    let n_ink = bits.iter().filter(|b| **b).count();
    thin(&mut px, w, h);
    let k = UNIT / cap;
    let cx = (x0 as f64 + x1 as f64 + 1.0) / 2.0;
    let mut pts = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if px.get(y * w + x).copied().unwrap_or(false) {
                let gx = ((x0 + x) as f64 + 0.5 - cx) * k + GRID_W as f64 / 2.0;
                let gy = (base - ((y0 + y) as f64 + 0.5)) * k + BELOW * UNIT;
                pts.push([gx, gy]);
            }
        }
    }
    if pts.is_empty() {
        return None;
    }
    let dist = field(&pts);
    let lo = (base - (y1 as f64 + 1.0 - pen / 2.0)) * k + BELOW * UNIT;
    let hi = (base - (y0 as f64 + pen / 2.0)) * k + BELOW * UNIT;
    Some(Shape { pts, dist, width: (w as f64 - pen).max(0.0) * k, lo, hi, bits, ink: n_ink, w, h })
}

/// How far `s` is from template `t` (lower is closer), fitted to the shape's width.
fn score(s: &Shape, t: &Template) -> f64 {
    // the template's width scaled to the shape's (a font's letters are wider or narrower); a
    // bar (an `I`, a `1`'s stem) has no width to scale
    let floor = 0.12 * UNIT;
    let sx = (s.width.max(floor) / t.width.max(floor)).clamp(0.4, 2.5);
    let fit = if s.width < floor || t.width < floor { 1.0 } else { sx };
    let mid = GRID_W as f64 / 2.0;
    let mut best = f64::INFINITY;
    for dy in [-0.05 * UNIT, 0.0, 0.05 * UNIT] {
        let a = t.pts.iter().map(|p| sample(&s.dist, [mid + (p[0] - mid) * fit, p[1] + dy])).sum::<f64>() / t.pts.len().max(1) as f64;
        let b = s.pts.iter().map(|p| sample(&t.dist, [mid + (p[0] - mid) / fit, p[1] - dy])).sum::<f64>() / s.pts.len().max(1) as f64;
        let v = (0.5 * (a + b) + 0.5 * a.max(b)) / SCORE_UNIT + 3.0 * dy.abs() / UNIT;
        best = best.min(v);
    }
    // a narrow mark against a wide letter (or the other way) is less likely
    let width_miss = 0.9 * sx.ln().abs();
    // where it sits: a comma below the baseline, a quote above the middle
    let place = ((s.lo - t.lo).abs() + (s.hi - t.hi).abs()) / UNIT;
    best + width_miss + 1.2 * place
}

/// Whether two characters are copies of one shape: their pixels, laid over one another (with a
/// pixel's shift either way), differ in few places.
fn same_shape(a: &Shape, b: &Shape) -> bool {
    let limit = (0.08 * a.ink.max(b.ink) as f64).max(3.0) as usize;
    let mut best = usize::MAX;
    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            let mut diff = 0usize;
            let (w, h) = (a.w.max(b.w) as i64 + 1, a.h.max(b.h) as i64 + 1);
            let at = |s: &Shape, x: i64, y: i64| {
                x >= 0 && y >= 0 && (x as usize) < s.w && (y as usize) < s.h && s.bits.get(y as usize * s.w + x as usize).copied().unwrap_or(false)
            };
            for y in -1..h {
                for x in -1..w {
                    if at(a, x, y) != at(b, x + dx, y + dy) {
                        diff += 1;
                    }
                }
                if diff > limit {
                    break;
                }
            }
            best = best.min(diff);
        }
    }
    best <= limit
}

/// The best readings of a shape: (character, score), best first.
fn readings(s: &Shape) -> Vec<(char, f64)> {
    let mut best: HashMap<char, f64> = HashMap::new();
    for t in templates() {
        let v = score(s, t);
        let e = best.entry(t.ch).or_insert(f64::INFINITY);
        if v < *e {
            *e = v;
        }
    }
    let mut out: Vec<(char, f64)> = best.into_iter().collect();
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    out
}

fn confidence(score: f64) -> f64 {
    (1.0 - score / 4.0).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------------------------

/// A character in a line: its blobs, its extent along, and its shape's group.
#[derive(Clone, Debug)]
struct Char {
    comps: Vec<usize>,
    lo: f64,
    hi: f64,
    shape: usize,
    /// How much of its left and right side is a straight upright stroke at its box's edge (0–1):
    /// fonts set more room beside a stem than beside a round or a slant.
    stems: [f64; 2],
}

#[derive(Clone, Debug)]
struct Line {
    chars: Vec<Char>,
    /// The baseline and cap height of the lettering's centre lines (pixels, y down).
    base: f64,
    cap: f64,
    /// The lettering's stroke width, pixels.
    pen: f64,
    /// The gap (cap heights, beside narrow characters less their room) that parts words.
    space: f64,
}

/// Letter-sized blobs side by side, never across a column rule (`mask`), as lines.
fn lines(comps: &[Comp], cand: &[usize], mask: &Ink) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = cand.to_vec();
    order.sort_by_key(|&i| comps.get(i).map_or(0, |c| c.x0));
    let n = order.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        for _ in 0..p.len() {
            match p.get(r) {
                Some(&q) if q != r => r = q,
                _ => break,
            }
        }
        // every step on the way points at the root (paths stay short)
        let mut j = i;
        for _ in 0..p.len() {
            match p.get(j).copied() {
                Some(q) if q != r => {
                    if let Some(x) = p.get_mut(j) {
                        *x = r;
                    }
                    j = q;
                }
                _ => break,
            }
        }
        r
    }
    let tallest = order.iter().filter_map(|&i| comps.get(i)).map(Comp::h).max().unwrap_or(0);
    for k in 0..n {
        let Some(a) = order.get(k).and_then(|&i| comps.get(i)).copied() else { continue };
        let mut best: Option<(usize, usize)> = None;
        for (j, &bi) in order.iter().enumerate().skip(k + 1) {
            let Some(b) = comps.get(bi).copied() else { continue };
            if b.x0 > a.x1 + tallest {
                break;
            }
            let h = a.h().max(b.h());
            let gap = b.x0 as i64 - a.x1 as i64 - 1;
            if gap > (0.9 * h as f64) as i64 {
                continue;
            }
            let ov = a.y1.min(b.y1) as i64 - a.y0.max(b.y0) as i64 + 1;
            let small = a.h().min(b.h());
            // a small mark (a quote, a comma, a period) beside a letter: its middle within the
            // letter's height and a third of it above or below
            let beside = |p: &Comp, q: &Comp| {
                let (m, qh) = ((p.y0 + p.y1) as f64 / 2.0, q.h() as f64);
                p.h() as f64 <= 0.7 * qh && m >= q.y0 as f64 - 0.35 * qh && m <= q.y1 as f64 + 0.35 * qh
            };
            let similar = ov as f64 >= 0.6 * small as f64 && small as f64 >= 0.45 * h as f64;
            let mark = beside(&a, &b) || beside(&b, &a);
            if !(similar || mark) {
                continue;
            }
            // a column rule between them parts them
            if gap > 0 {
                let ymid = ((a.y0.max(b.y0) + a.y1.min(b.y1)) / 2) as i64;
                if (a.x1 + 1..b.x0).any(|x| mask.get(x as i64, ymid)) {
                    continue;
                }
            }
            if best.is_none_or(|(_, g)| (gap.max(0) as usize) < g) {
                best = Some((j, gap.max(0) as usize));
            }
            // overlapping ones always join
            if gap < 0 {
                let (ra, rb) = (root(&mut parent, k), root(&mut parent, j));
                if let Some(p) = parent.get_mut(ra) {
                    *p = rb;
                }
            }
        }
        if let Some((j, _)) = best {
            let (ra, rb) = (root(&mut parent, k), root(&mut parent, j));
            if let Some(p) = parent.get_mut(ra) {
                *p = rb;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for k in 0..n {
        let r = root(&mut parent, k);
        if let Some(&ci) = order.get(k) {
            groups.entry(r).or_default().push(ci);
        }
    }
    groups.into_values().collect()
}

/// A line's characters (blobs overlapping along are one), baseline and cap height.
fn make_line(ink: &Ink, comps: &[Comp], members: &[usize]) -> Option<Line> {
    let mut ms: Vec<&Comp> = members.iter().filter_map(|&i| comps.get(i)).collect();
    if ms.is_empty() {
        return None;
    }
    let tallest = ms.iter().map(|c| c.h()).max().unwrap_or(0) as f64;
    let mut tall: Vec<&&Comp> = ms.iter().filter(|c| c.h() as f64 >= 0.7 * tallest).collect();
    tall.sort_by_key(|c| c.y1);
    let bottom = tall.get(tall.len() / 2).map_or(0.0, |c| c.y1 as f64 + 1.0);
    tall.sort_by_key(|c| c.y0);
    let top = tall.get(tall.len() / 2).map_or(0.0, |c| c.y0 as f64);
    let pen = pen(ink, &ms);
    // the centre lines lie half a stroke inside the ink's edges
    let base = bottom - pen / 2.0;
    let cap = (bottom - top - pen).max(2.0);
    ms.sort_by_key(|c| c.x0);
    let mut idx: Vec<usize> = members.to_vec();
    idx.sort_by_key(|&i| comps.get(i).map_or(0, |c| c.x0));
    let mut chars: Vec<Char> = Vec::new();
    for &i in &idx {
        let Some(c) = comps.get(i) else { continue };
        let (lo, hi) = (c.x0 as f64, c.x1 as f64 + 1.0);
        if let Some(last) = chars.last_mut() {
            let ov = last.hi.min(hi) - last.lo.max(lo);
            let narrow = (last.hi - last.lo).min(hi - lo).max(1.0);
            if ov > 0.5 * narrow || ((lo + hi) / 2.0 < last.hi && ov > 0.0) {
                last.comps.push(i);
                last.lo = last.lo.min(lo);
                last.hi = last.hi.max(hi);
                continue;
            }
        }
        chars.push(Char { comps: vec![i], lo, hi, shape: usize::MAX, stems: [0.0; 2] });
    }
    if chars.len() > MAX_LINE_CHARS {
        return None;
    }
    Some(Line { chars, base, cap, pen, space: 0.35 })
}

/// The best score a character reads at.
fn best_score(ink: &Ink, comps: &[Comp], c: &Char, l: &Line) -> f64 {
    shape(ink, comps, c, l.base, l.cap, l.pen).and_then(|s| readings(&s).first().map(|r| r.1)).unwrap_or(f64::INFINITY)
}

/// Cuts a line's wide blobs that read badly into the letters they are made of: at the thinnest
/// columns, keeping a cut when both halves read clearly better than the whole.
/// Lines handed to a thread at a time by [`split_touching_all`], and the most threads.
const SPLIT_LINES_AT_ONCE: usize = 4;
const SPLIT_THREADS: usize = 8;

/// [`split_touching`] on every line. Each line's cuts depend on that line alone (the region's ink
/// and blobs are only read), so the lines are cut on several threads, a few at a time, with the
/// same result as one after another (Q6972: a picture of a sheet of tables has thousands of
/// lines, most of them linework read as wide blobs, each scored a dozen times).
fn split_touching_all(ink: &Ink, comps: &[Comp], ls: &mut [Line]) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, SPLIT_THREADS).min(ls.len().div_ceil(SPLIT_LINES_AT_ONCE));
        if threads >= 2 {
            let work = std::sync::Mutex::new(ls.chunks_mut(SPLIT_LINES_AT_ONCE));
            std::thread::scope(|scope| {
                let run = || {
                    loop {
                        // the guard goes at the end of this statement: the lines are cut unlocked
                        let next = work.lock().ok().and_then(|mut w| w.next());
                        let Some(lines) = next else { break };
                        for l in lines {
                            split_touching(ink, comps, l);
                        }
                    }
                };
                for _ in 1..threads {
                    if std::thread::Builder::new().name("picture-lines".into()).spawn_scoped(scope, run).is_err() {
                        break;
                    }
                }
                // this thread too; the rest, if a thread couldn't be made, here
                run();
            });
            return;
        }
    }
    for l in ls.iter_mut() {
        split_touching(ink, comps, l);
    }
}

fn split_touching(ink: &Ink, comps: &[Comp], l: &mut Line) {
    let wide = |c: &Char| c.hi - c.lo > 0.95 * l.cap + l.pen;
    if !l.chars.iter().any(wide) {
        return;
    }
    let mut out: Vec<Char> = Vec::with_capacity(l.chars.len() + 4);
    let mut work: Vec<(Char, usize)> = l.chars.drain(..).rev().map(|c| (c, 0)).collect();
    while let Some((c, depth)) = work.pop() {
        if !wide(&c) || depth >= 3 || out.len() > MAX_LINE_CHARS {
            out.push(c);
            continue;
        }
        let whole = best_score(ink, comps, &c, l);
        if whole < 0.7 {
            out.push(c);
            continue;
        }
        // ink per column, and its thinnest columns away from the ends
        let (y0, y1) = (l.base - l.cap - l.pen, l.base + l.pen);
        let count = |x: usize| (y0.max(0.0) as usize..=y1.max(0.0) as usize).filter(|&y| ink.get(x as i64, y as i64)).count();
        let margin = 0.25 * l.cap;
        let (lo, hi) = ((c.lo + margin) as usize, (c.hi - margin).max(0.0) as usize);
        let mut cols: Vec<(usize, usize)> = (lo..hi).map(|x| (count(x), x)).collect();
        cols.sort_unstable();
        let mut best: Option<(f64, usize)> = None;
        for &(_, x) in cols.iter().take(5) {
            let cut = x as f64 + 0.5;
            let left = Char { lo: c.lo, hi: cut, ..c.clone() };
            let right = Char { lo: cut, hi: c.hi, ..c.clone() };
            let (sl, sr) = (best_score(ink, comps, &left, l), best_score(ink, comps, &right, l));
            if sl.max(sr) + 0.15 < whole && best.is_none_or(|b| sl + sr < b.0) {
                best = Some((sl + sr, x));
            }
        }
        match best {
            Some((_, x)) => {
                let cut = x as f64 + 0.5;
                work.push((Char { lo: cut, hi: c.hi, ..c.clone() }, depth + 1));
                work.push((Char { lo: c.lo, hi: cut, ..c }, depth + 1));
            }
            None => out.push(c),
        }
    }
    l.chars = out;
}

/// The commonest short run of ink across rows and down columns of these blobs: the stroke width.
fn pen(ink: &Ink, comps: &[&Comp]) -> f64 {
    let mut hist = [0usize; 24];
    for c in comps.iter().take(64) {
        for y in c.y0..=c.y1 {
            let mut run = 0usize;
            for x in c.x0..=c.x1 + 1 {
                if x <= c.x1 && ink.get(x as i64, y as i64) {
                    run += 1;
                } else if run > 0 {
                    if let Some(hc) = hist.get_mut(run) {
                        *hc += 1;
                    }
                    run = 0;
                }
            }
        }
        for x in c.x0..=c.x1 {
            let mut run = 0usize;
            for y in c.y0..=c.y1 + 1 {
                if y <= c.y1 && ink.get(x as i64, y as i64) {
                    run += 1;
                } else if run > 0 {
                    if let Some(hc) = hist.get_mut(run) {
                        *hc += 1;
                    }
                    run = 0;
                }
            }
        }
    }
    hist.iter().enumerate().skip(1).max_by_key(|(_, n)| **n).map_or(1.0, |(i, _)| i as f64)
}

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

/// A line of text read off a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadLine {
    pub text: String,
    /// 0–1: the mean of its characters' match confidence.
    pub confidence: f64,
    /// Where its baseline starts, picture pixels (x right, y down).
    pub origin: [f64; 2],
    /// The direction the text runs, as a unit vector in picture pixels (y down).
    pub dir: [f64; 2],
    /// Cap height, pixels.
    pub height: f64,
    /// Length along the line, pixels.
    pub length: f64,
}

/// What a picture read gave.
#[derive(Clone, Debug, Default)]
pub struct PictureRead {
    pub lines: Vec<ReadLine>,
    /// Table regions found, picture pixels `[x0, y0, x1, y1)`.
    pub tables: Vec<[usize; 4]>,
    /// The rules found (across, down).
    pub rules: [usize; 2],
    /// The tables' rules as centre lines `[x0, y0, x1, y1]`, picture pixels: the table's
    /// structure for readers that take a table's columns from its rules.
    pub segments: Vec<[f64; 4]>,
}

/// A shape group: copies of one shape and its reading.
struct Group {
    rep: Shape,
    members: usize,
    readings: Vec<(char, f64)>,
}

/// Look-alikes: a letter and the digit drawn nearly alike.
const LOOK_ALIKE: &[(char, char)] =
    &[('S', '3'), ('I', '1'), ('O', '0'), ('S', '5'), ('B', '8'), ('Z', '2'), ('G', '6'), ('D', '0'), ('Q', '0'), ('T', '7'), ('A', '4'), ('L', '1')];

/// Reads the ruled tables of a picture. `min_cap` is the smallest cap height (pixels) read.
pub fn read_tables(ink: &Ink) -> PictureRead {
    let mut out = PictureRead::default();
    if ink.w == 0 || ink.h == 0 || ink.w.saturating_mul(ink.h) > MAX_PIXELS || ink.on.len() < ink.w * ink.h {
        return out;
    }
    // a letter's height: the median of the small blobs
    let (comps0, _) = components(ink);
    // (specks under a legible letter's height left out)
    let mut hs: Vec<usize> = comps0.iter().filter(|c| c.h() as f64 >= MIN_CAP_PX && c.h() <= 200 && c.w() <= 3 * c.h()).map(Comp::h).collect();
    hs.sort_unstable();
    let letter = hs.get(hs.len() / 2).copied().unwrap_or(20).max(6);
    let min_len = (letter * 4).max(40);
    let across = rules(ink, min_len, false);
    let down = rules(ink, min_len, true);
    out.rules = [across.len(), down.len()];
    let mut regions = tables(&across, &down, ink.w, ink.h);
    // a table is rows of lettering: rules a few letters apart run through most of it (a sheet's
    // frame round a small title block, a picture's repeated edges are no table)
    regions.retain(|r| row_coverage(*r, &across, &down, letter) >= MIN_ROW_COVERAGE);
    if regions.is_empty() {
        return out;
    }
    // a table's header and title rows sit just outside its rule clusters (a band between two
    // ruled blocks, a title over the frame): each region padded, and those that then touch
    // made one
    let regions = pad_regions(&regions, (letter * 3).max(12), ink.w, ink.h);
    out.tables = regions.clone();
    let inside = |x: f64, y: f64| regions.iter().any(|r| x >= r[0] as f64 && x <= r[2] as f64 && y >= r[1] as f64 && y <= r[3] as f64);
    for r in &across {
        let y = (r.at[0] + r.at[1] + 1) as f64 / 2.0;
        let (x0, x1) = (r.lo as f64, r.hi as f64 + 1.0);
        if inside((x0 + x1) / 2.0, y) {
            out.segments.push([x0, y, x1, y]);
        }
    }
    for r in &down {
        let x = (r.at[0] + r.at[1] + 1) as f64 / 2.0;
        let (y0, y1) = (r.lo as f64, r.hi as f64 + 1.0);
        if inside(x, (y0 + y1) / 2.0) {
            out.segments.push([x, y0, x, y1]);
        }
    }
    let mut clean = ink.clone();
    let mut mask = Ink { w: ink.w, h: ink.h, on: vec![false; ink.on.len()] };
    remove_rules(&mut clean, &mut mask, &across, false);
    remove_rules(&mut clean, &mut mask, &down, true);
    // which way the picture reads: its regions' letters say together (one picture is pasted
    // one way); then which way up, by how well the letters read either way
    let (side, stacked) = regions.iter().map(|r| direction(&clean, *r)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let quarter: u8 = if stacked > side * 2 { 1 } else { 0 };
    let per_region = (400 / regions.len().max(1)).max(40);
    let mut best: Option<(f64, Vec<(Vec<Line>, Ink, Turn, [usize; 4])>)> = None;
    for q in [quarter, (quarter + 2) % 4] {
        let mut read: Vec<(Vec<Line>, Ink, Turn, [usize; 4])> = Vec::new();
        let mut scores: Vec<f64> = Vec::new();
        for r in &regions {
            let up = clean.crop_turned(*r, q);
            let m = mask.crop_turned(*r, q);
            let (comps, _) = components(&up);
            let max_h = (letter as f64 * 4.0) as usize;
            let cand: Vec<usize> =
                (0..comps.len()).filter(|&i| comps.get(i).is_some_and(|c| c.h() <= max_h && c.w() <= 3 * max_h && c.n >= 3)).collect();
            let mut ls: Vec<Line> = lines(&comps, &cand, &m).iter().filter_map(|g| make_line(&up, &comps, g)).collect();
            ls.truncate(MAX_LINES);
            let mut n = 0usize;
            'sample: for l in &ls {
                if l.chars.len() < 3 {
                    continue;
                }
                for c in &l.chars {
                    if let Some(s) = shape(&up, &comps, c, l.base, l.cap, l.pen) {
                        scores.push(readings(&s).first().map_or(4.0, |r| r.1));
                        n += 1;
                    }
                    if n >= per_region {
                        break 'sample;
                    }
                }
            }
            read.push((ls, up, Turn { quarter: q, w: r[2] - r[0], h: r[3] - r[1] }, *r));
        }
        scores.sort_by(f64::total_cmp);
        let median = scores.get(scores.len() / 2).copied().unwrap_or(f64::INFINITY);
        if best.as_ref().is_none_or(|b| median < b.0) {
            best = Some((median, read));
        }
    }
    let mut all = best.map(|b| b.1).unwrap_or_default();
    // touching letters (`TT`, `/T`) are one blob: cut where the cut halves read better
    for (ls, up, _, _) in all.iter_mut() {
        let (comps, _) = components(up);
        split_touching_all(up, &comps, ls);
    }
    for (ls, up, _, _) in all.iter_mut() {
        for l in ls.iter_mut() {
            measure_stems(up, l);
        }
        let space = space_of(ls);
        for l in ls.iter_mut() {
            l.space = space;
        }
    }
    // shapes of every character, grouped by look
    let mut groups: Vec<Group> = Vec::new();
    let mut by_size: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut per_region: Vec<Vec<Comp>> = Vec::new();
    for (ls, up, _, _) in all.iter_mut() {
        let (comps, _) = components(up);
        for l in ls.iter_mut() {
            for c in l.chars.iter_mut() {
                let Some(s) = shape(up, &comps, c, l.base, l.cap, l.pen) else { continue };
                // the same shape: size within a pixel or two, picture close, same place on the line
                let near: Vec<usize> = (s.w.saturating_sub(2)..=s.w + 2)
                    .flat_map(|w| (s.h.saturating_sub(2)..=s.h + 2).map(move |h| (w, h)))
                    .filter_map(|k| by_size.get(&k))
                    .flatten()
                    .copied()
                    .collect();
                let found = near.into_iter().find(|&g| {
                    groups
                        .get(g)
                        .is_some_and(|gr| (gr.rep.lo - s.lo).abs() < 0.12 * UNIT && (gr.rep.hi - s.hi).abs() < 0.12 * UNIT && same_shape(&gr.rep, &s))
                });
                c.shape = match found {
                    Some(g) => {
                        if let Some(gr) = groups.get_mut(g) {
                            gr.members += 1;
                        }
                        g
                    }
                    None => {
                        let g = groups.len();
                        by_size.entry((s.w, s.h)).or_default().push(g);
                        let readings = readings(&s);
                        groups.push(Group { rep: s, members: 1, readings });
                        g
                    }
                };
            }
        }
        per_region.push(comps);
    }
    // neighbours' votes: a look-alike among digits is a digit, among letters a letter
    let top: Vec<char> = groups.iter().map(|g| g.readings.first().map_or('?', |r| r.0)).collect();
    let alike = |c: char| LOOK_ALIKE.iter().any(|(a, b)| *a == c || *b == c);
    // each character's context: (digit, letter) weight of its neighbours in its word
    // the run of look-alikes a character is in, and the sure characters either side of it in
    // its word: (digits, letters) among those two
    let context = |l: &Line, i: usize| -> (f64, f64) {
        let mut v = (0.0, 0.0);
        for step in [-1i64, 1] {
            let mut k = i as i64;
            while let (Some(c), Some(n)) = (l.chars.get(k as usize), usize::try_from(k + step).ok().and_then(|j| l.chars.get(j))) {
                let gap = if step < 0 { c.lo - n.hi } else { n.lo - c.hi };
                if gap > word_gap(l, c, n) {
                    break;
                }
                let nc = top.get(n.shape).copied().unwrap_or('?');
                if alike(nc) {
                    k += step;
                    continue;
                }
                if nc.is_ascii_digit() {
                    v.0 += 1.0;
                } else if nc.is_ascii_uppercase() {
                    v.1 += 1.0;
                }
                break;
            }
        }
        v
    };
    let mut votes: Vec<(f64, f64)> = vec![(0.0, 0.0); groups.len()];
    for (ls, _, _, _) in &all {
        for l in ls {
            for (i, c) in l.chars.iter().enumerate() {
                if !alike(top.get(c.shape).copied().unwrap_or('?')) {
                    continue;
                }
                // only words that settle it (sure characters agreeing on both sides) vote
                let (d, t) = context(l, i);
                if let Some(v) = votes.get_mut(c.shape) {
                    if d >= 2.0 && t == 0.0 {
                        v.0 += 1.0;
                    } else if t >= 2.0 && d == 0.0 {
                        v.1 += 1.0;
                    }
                }
            }
        }
    }
    // the look-alike of a group's reading, if it reads nearly as well
    let partner = |g: usize, want_digit: bool, margin: f64| -> Option<(char, f64)> {
        let gr = groups.get(g)?;
        let &(c, s) = gr.readings.first()?;
        if c.is_ascii_digit() == want_digit {
            return Some((c, s));
        }
        gr.readings
            .iter()
            .find(|(o, _)| LOOK_ALIKE.iter().any(|(a, b)| (*a == c && *b == *o) || (*b == c && *a == *o)) && o.is_ascii_digit() == want_digit)
            .filter(|(_, os)| *os < s + margin)
            .copied()
    };
    // a character's reading: its own word's say first (a shape a font draws alike for a letter
    // and a digit is either), then its shape's copies' say
    let read_char = |l: &Line, i: usize| -> (char, f64) {
        let Some(c) = l.chars.get(i) else { return ('?', 4.0) };
        let g = c.shape;
        let Some(&(ch, sc)) = groups.get(g).and_then(|gr| gr.readings.first()) else { return ('?', 4.0) };
        if !alike(ch) {
            return (ch, sc);
        }
        // the word's say: sure characters on both sides agreeing
        let (d, t) = context(l, i);
        if d >= 2.0 && t == 0.0 {
            return partner(g, true, 0.6).unwrap_or((ch, sc));
        }
        if t >= 2.0 && d == 0.0 {
            return partner(g, false, 0.6).unwrap_or((ch, sc));
        }
        let (vd, vt) = votes.get(g).copied().unwrap_or((0.0, 0.0));
        if vd >= 3.0 * vt && vd >= 2.0 {
            return partner(g, true, 0.4).unwrap_or((ch, sc));
        }
        if vt >= 3.0 * vd && vt >= 2.0 {
            return partner(g, false, 0.4).unwrap_or((ch, sc));
        }
        (ch, sc)
    };
    for (ls, _, turn, r) in &all {
        for l in ls {
            // a gap of two cap heights parts the line
            let mut start = 0usize;
            for k in 0..=l.chars.len() {
                let split = k == l.chars.len()
                    || l.chars.get(k).zip(k.checked_sub(1).and_then(|p| l.chars.get(p))).is_some_and(|(c, p)| c.lo - p.hi > 2.0 * l.cap);
                if !split {
                    continue;
                }
                let (from, to) = (start, k);
                start = k;
                let part = l.chars.get(from..to).unwrap_or(&[]);
                if part.is_empty() {
                    continue;
                }
                let mut text = String::new();
                let mut conf = 0.0;
                let mut last: Option<char> = None;
                for i in from..to {
                    let (Some(c), prev) = (l.chars.get(i), i.checked_sub(1).filter(|p| *p >= from).and_then(|p| l.chars.get(p))) else { continue };
                    let (ch, s) = read_char(l, i);
                    if let Some(p) = prev
                        && c.lo - p.hi > word_gap_read(l, p, c, last.unwrap_or(' '), ch)
                    {
                        text.push(' ');
                    }
                    last = Some(ch);
                    text.push(if confidence(s) < 0.15 { '?' } else { ch });
                    conf += confidence(s);
                }
                let conf = conf / part.len() as f64;
                let text = fix_quotes(&text);
                // nothing worth a text: specks under a legible size, marks alone, a lone bar
                let bare = text.trim();
                if bare.is_empty() || conf < 0.3 || l.cap < MIN_CAP_PX || !bare.chars().any(|c| c.is_ascii_alphanumeric()) || bare == "I" {
                    continue;
                }
                let (lo, hi) = (part.first().map_or(0.0, |c| c.lo), part.last().map_or(0.0, |c| c.hi));
                // back to the picture: the turned crop's frame, then the region's place
                let (ox, oy) = turn.point(lo, l.base);
                let (ex, ey) = turn.point(hi, l.base);
                let (ax, ay) = (r[0] as f64 + ox, r[1] as f64 + oy);
                let (bx, by) = (r[0] as f64 + ex, r[1] as f64 + ey);
                let len = (bx - ax).hypot(by - ay);
                let dir = if len > 1e-9 { [(bx - ax) / len, (by - ay) / len] } else { [1.0, 0.0] };
                out.lines.push(ReadLine { text, confidence: conf, origin: [ax, ay], dir, height: l.cap, length: len });
            }
        }
    }
    out
}

/// The gap between two characters of a line that parts words: a third of the cap height
/// between letters, more beside a narrow one (a `1` or a `I` sits in a wide cell of its own).
fn word_gap(l: &Line, a: &Char, b: &Char) -> f64 {
    l.space * l.cap + room(l, a) + room(l, b) + STEM_ROOM * l.cap * (a.stems[1] + b.stems[0])
}

/// [`word_gap`] between two characters read: digits are set in cells of one width (a `1` beside
/// a `0` has room to spare), so between two digits a gap must be wider to part numbers.
fn word_gap_read(l: &Line, a: &Char, b: &Char, ca: char, cb: char) -> f64 {
    let g = word_gap(l, a, b);
    if ca.is_ascii_digit() && cb.is_ascii_digit() { g + 0.25 * l.cap } else { g }
}

/// The extra room a font sets beside a stem, cap heights.
const STEM_ROOM: f64 = 0.1;

/// Measures each character's [`Char::stems`].
fn measure_stems(ink: &Ink, l: &mut Line) {
    let (y0, y1) = ((l.base - l.cap).max(0.0) as usize, l.base.max(0.0) as usize);
    let rows = (y1.saturating_sub(y0) + 1) as f64;
    let reach = l.pen.max(1.0) as usize;
    for c in l.chars.iter_mut() {
        let (lo, hi) = (c.lo.max(0.0) as usize, (c.hi.max(1.0) as usize).saturating_sub(1));
        if hi <= lo + 2 * reach {
            c.stems = [0.0; 2];
            continue;
        }
        let near = |y: usize, from_left: bool| {
            (0..reach.max(1) + 1).any(|d| {
                let x = if from_left { lo + d } else { hi.saturating_sub(d) };
                ink.get(x as i64, y as i64)
            })
        };
        let left = (y0..=y1).filter(|&y| near(y, true)).count() as f64 / rows;
        let right = (y0..=y1).filter(|&y| near(y, false)).count() as f64 / rows;
        // a stem runs most of the height
        let stem = |f: f64| ((f - 0.5) / 0.4).clamp(0.0, 1.0);
        c.stems = [stem(left), stem(right)];
    }
}

/// The room a narrow character (a `1`, an `I`, a period) has beside its ink in a font's cell:
/// gaps beside it are that much wider between letters of one word.
fn room(l: &Line, c: &Char) -> f64 {
    ((0.5 * l.cap + l.pen) - (c.hi - c.lo)).max(0.0) / 2.0
}

/// The gap that parts words in these lines: the split of all their letter gaps (each in cap
/// heights, less the room beside narrow characters) into the close and the wide (Otsu's
/// threshold), kept between a quarter and two thirds of a cap height.
fn space_of(ls: &[Line]) -> f64 {
    let mut gaps: Vec<f64> = Vec::new();
    for l in ls {
        for w in l.chars.windows(2) {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
            let g = (b.lo - a.hi - room(l, a) - room(l, b) - STEM_ROOM * l.cap * (a.stems[1] + b.stems[0])) / l.cap;
            if g.is_finite() && (-0.1..1.5).contains(&g) {
                gaps.push(g);
            }
        }
        if gaps.len() > 100_000 {
            break;
        }
    }
    if gaps.len() < 8 {
        return 0.35;
    }
    gaps.sort_by(f64::total_cmp);
    let n = gaps.len() as f64;
    let total: f64 = gaps.iter().sum();
    let (mut best, mut at) = (f64::NEG_INFINITY, 0.35);
    let mut left = 0.0;
    for (i, g) in gaps.iter().enumerate().take(gaps.len() - 1) {
        left += g;
        let (n0, n1) = ((i + 1) as f64, n - (i + 1) as f64);
        let (m0, m1) = (left / n0, (total - left) / n1);
        let between = n0 * n1 * (m0 - m1) * (m0 - m1);
        if between > best {
            best = between;
            at = (g + gaps.get(i + 1).copied().unwrap_or(*g)) / 2.0;
        }
    }
    let mut hist = [0usize; 30];
    for g in &gaps {
        if let Some(h) = hist.get_mut(((g + 0.1) * 20.0).max(0.0) as usize) {
            *h += 1;
        }
    }

    at.clamp(0.25, 0.67)
}

/// Two ticks read as two quotes side by side are a double quote.
fn fix_quotes(s: &str) -> String {
    s.replace("''", "\"")
}

/// Which way a region's text runs: how many close neighbours its letter-sized blobs have side
/// by side, and over one another.
fn direction(ink: &Ink, r: [usize; 4]) -> (usize, usize) {
    let crop = ink.crop_turned(r, 0);
    let (comps, _) = components(&crop);
    let small: Vec<&Comp> = comps.iter().filter(|c| c.h() >= 4 && c.w() >= 2 && c.h() <= 120 && c.w() <= 120).collect();
    // close neighbours side by side, and over one another
    let mut idx: Vec<&Comp> = small.clone();
    idx.sort_by_key(|c| c.x0);
    let mut side = 0usize;
    for (k, a) in idx.iter().enumerate() {
        for b in idx.iter().skip(k + 1).take(40) {
            if b.x0 > a.x1 + a.h() {
                break;
            }
            let gap = b.x0 as i64 - a.x1 as i64;
            let ov = a.y1.min(b.y1) as i64 - a.y0.max(b.y0) as i64;
            if gap >= 0 && (gap as f64) < 0.35 * a.h().max(b.h()) as f64 && ov as f64 > 0.6 * a.h().min(b.h()) as f64 {
                side += 1;
            }
        }
    }
    idx.sort_by_key(|c| c.y0);
    let mut stacked = 0usize;
    for (k, a) in idx.iter().enumerate() {
        for b in idx.iter().skip(k + 1).take(40) {
            if b.y0 > a.y1 + a.w() {
                break;
            }
            let gap = b.y0 as i64 - a.y1 as i64;
            let ov = a.x1.min(b.x1) as i64 - a.x0.max(b.x0) as i64;
            if gap >= 0 && (gap as f64) < 0.35 * a.w().max(b.w()) as f64 && ov as f64 > 0.6 * a.w().min(b.w()) as f64 {
                stacked += 1;
            }
        }
    }
    (side, stacked)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The distance field as it was first written (every neighbour read through a bounds check):
    /// the reference the faster one must match exactly.
    fn distance_reference(on: &[bool], w: usize, h: usize) -> Vec<f32> {
        let big = 1e6f32;
        let mut d: Vec<f32> = on.iter().map(|&o| if o { 0.0 } else { big }).collect();
        let get = |d: &[f32], x: i64, y: i64| -> f32 {
            if x < 0 || y < 0 || x as usize >= w || y as usize >= h { big } else { d.get(y as usize * w + x as usize).copied().unwrap_or(big) }
        };
        for pass in 0..2 {
            let ys: Vec<i64> = if pass == 0 { (0..h as i64).collect() } else { (0..h as i64).rev().collect() };
            let xs: Vec<i64> = if pass == 0 { (0..w as i64).collect() } else { (0..w as i64).rev().collect() };
            let s = if pass == 0 { -1 } else { 1 };
            for &y in &ys {
                for &x in &xs {
                    let v = get(&d, x, y)
                        .min(get(&d, x + s, y) + 1.0)
                        .min(get(&d, x, y + s) + 1.0)
                        .min(get(&d, x + s, y + s) + 1.4)
                        .min(get(&d, x - s, y + s) + 1.4);
                    if let Some(c) = d.get_mut(y as usize * w + x as usize) {
                        *c = v;
                    }
                }
            }
        }
        d
    }

    /// Q6972: the lines' touching letters are cut the same on several threads as on one (each
    /// line's cuts depend on that line alone).
    #[test]
    fn touching_letters_cut_alike_on_threads_and_on_one() {
        let (w, h) = (1000usize, 34 * 16);
        let mut ink = Ink { w, h, on: vec![false; w * h] };
        for k in 0..16 {
            // a wide pen: neighbouring letters run into one another
            letter(&mut ink, "TTWMHXTTAVWTMM", 10.0, 26.0 + 34.0 * k as f64, 20.0, 5.0);
        }
        let mask = Ink { w, h, on: vec![false; w * h] };
        let (comps, _) = components(&ink);
        let cand: Vec<usize> = (0..comps.len()).filter(|&i| comps.get(i).is_some_and(|c| c.n >= 3)).collect();
        let ls: Vec<Line> = lines(&comps, &cand, &mask).iter().filter_map(|g| make_line(&ink, &comps, g)).collect();
        assert!(ls.len() >= 8, "lines: {}", ls.len());
        assert!(ls.iter().any(|l| l.chars.iter().any(|c| c.hi - c.lo > 0.95 * l.cap + l.pen)), "blobs wide enough to try cutting");
        let mut one = ls.clone();
        for l in one.iter_mut() {
            split_touching(&ink, &comps, l);
        }
        let mut many = ls.clone();
        split_touching_all(&ink, &comps, &mut many);
        assert_eq!(format!("{one:?}"), format!("{many:?}"));
        assert!(one.iter().zip(&ls).any(|(a, b)| a.chars.len() > b.chars.len()), "some blob was cut");
    }

    /// Q6972: the distance field read straight off a bordered copy is the same, to the bit, as
    /// the one read cell by cell through bounds checks (every character's shape makes one).
    #[test]
    fn distance_field_matches_the_reference_exactly() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for (w, h, density) in [(GRID_W, GRID_H, 40), (GRID_W, GRID_H, 3), (1, 1, 2), (5, 1, 2), (1, 7, 3), (13, 9, 1000), (31, 17, 9)] {
            for _ in 0..20 {
                let on: Vec<bool> = (0..w * h).map(|_| next() % density == 0).collect();
                let want = distance_reference(&on, w, h);
                let got = distance(&on, w, h);
                assert_eq!(got.len(), want.len());
                assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "{w}x{h}");
            }
        }
        // nothing inked: every cell far
        assert!(distance(&[false; 12], 4, 3).iter().all(|v| *v == 1e6));
    }

    /// Draws `s` in the stroke font with a pen `pen` px wide at cap height `cap`, at (x, y) (the
    /// baseline's start, y down), into `ink`.
    pub(crate) fn letter(ink: &mut Ink, s: &str, x: f64, y: f64, cap: f64, pen: f64) {
        let sh = cadaddy_fonts::shape_stroke(s, cap, 1.0, 0.0);
        for st in sh.outlines() {
            for seg in st.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let n = (a.dist(b) * 3.0).ceil().max(1.0) as usize;
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let (px, py) = (x + a.x + (b.x - a.x) * t, y - (a.y + (b.y - a.y) * t));
                    let r = pen / 2.0;
                    let mut yy = (py - r).floor();
                    while yy <= py + r {
                        let mut xx = (px - r).floor();
                        while xx <= px + r {
                            if (xx + 0.5 - px).hypot(yy + 0.5 - py) <= r.max(0.6) && xx >= 0.0 && yy >= 0.0 {
                                ink.set(xx as usize, yy as usize, true);
                            }
                            xx += 1.0;
                        }
                        yy += 1.0;
                    }
                }
            }
        }
    }

    pub(crate) fn rule(ink: &mut Ink, x0: usize, y0: usize, x1: usize, y1: usize) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                ink.set(x, y, true);
            }
        }
    }

    /// A ruled table of `rows` (cells left to right), `cap` px lettering, columns `widths` px.
    pub(crate) fn table(rows: &[&[&str]], widths: &[usize], cap: f64) -> Ink {
        let row_h = (cap * 2.2) as usize;
        let w: usize = widths.iter().sum::<usize>() + 40;
        let h = rows.len() * row_h + 40;
        let mut ink = Ink { w, h, on: vec![false; w * h] };
        let x0 = 20;
        let y0 = 20;
        for r in 0..=rows.len() {
            rule(&mut ink, x0, y0 + r * row_h, x0 + widths.iter().sum::<usize>(), y0 + r * row_h + 1);
        }
        let mut x = x0;
        for c in 0..=widths.len() {
            rule(&mut ink, x, y0, x + 1, y0 + rows.len() * row_h);
            x += widths.get(c).copied().unwrap_or(0);
        }
        for (r, row) in rows.iter().enumerate() {
            let mut x = x0;
            for (c, cell) in row.iter().enumerate() {
                letter(&mut ink, cell, (x + 8) as f64, (y0 + r * row_h) as f64 + row_h as f64 / 2.0 + cap / 2.0, cap, (cap / 8.0).max(1.5));
                x += widths.get(c).copied().unwrap_or(0);
            }
        }
        ink
    }

    /// The ink turned a quarter clockwise.
    pub(crate) fn turned(ink: &Ink) -> Ink {
        ink.crop_turned([0, 0, ink.w, ink.h], 1)
    }

    #[test]
    fn a_ruled_table_reads_cell_by_cell() {
        let rows: &[&[&str]] = &[
            &["CKT", "BREAKER", "DESCRIPTION"],
            &["1", "20A-1P", "LIGHTING ROOM 104"],
            &["3", "30A-2P", "WATER HEATER WH-1"],
            &["5", "20A-1P", "SPARE"],
        ];
        let ink = table(rows, &[90, 200, 520], 22.0);
        let r = read_tables(&ink);
        assert_eq!(r.tables.len(), 1, "{r:?}");
        let texts: Vec<&str> = r.lines.iter().map(|l| l.text.as_str()).collect();
        for want in ["CKT", "BREAKER", "DESCRIPTION", "1", "20A-1P", "LIGHTING ROOM 104", "3", "30A-2P", "WATER HEATER WH-1", "5", "SPARE"] {
            assert!(texts.contains(&want), "{want} not in {texts:?}");
        }
        let l = r.lines.iter().find(|l| l.text == "BREAKER").expect("read");
        assert!((l.dir[0] - 1.0).abs() < 1e-9 && l.dir[1].abs() < 1e-9);
        assert!((l.height - 22.0).abs() < 3.0, "{}", l.height);
    }

    #[test]
    fn a_table_turned_a_quarter_reads_down_the_picture() {
        let rows: &[&[&str]] = &[
            &["CKT", "BREAKER", "DESCRIPTION"],
            &["1", "20A-1P", "LIGHTING ROOM 104"],
            &["3", "30A-2P", "WATER HEATER WH-1"],
            &["5", "20A-1P", "SPARE"],
        ];
        let ink = turned(&table(rows, &[90, 200, 520], 22.0));
        let r = read_tables(&ink);
        let l = r.lines.iter().find(|l| l.text == "LIGHTING ROOM 104").unwrap_or_else(|| panic!("{:?}", r.lines));
        // turned a quarter clockwise: the text runs down the picture
        assert!(l.dir[1] > 0.99, "{:?}", l.dir);
    }

    /// A cell's line of more than 64 characters reads as one line (letters were chained into lines
    /// by a union-find whose root search stopped at 64 steps, cutting long lines in two).
    #[test]
    fn a_long_line_reads_as_one() {
        let long = "WALL MOUNTED STAINLESS STEEL WATER CLOSET - STANDARD HEIGHT - FLUSH VALVE - SEE ARCHITECTURAL";
        let ink = table(&[&["TAG", "DESCRIPTION"], &["WC-2", long], &["WC-3", "FLOOR MOUNTED"]], &[90, 1700], 16.0);
        let r = read_tables(&ink);
        let texts: Vec<&str> = r.lines.iter().map(|l| l.text.as_str()).collect();
        assert!(texts.contains(&long), "{texts:?}");
    }

    /// A drawing's frame (its border, a title block's long lines far apart) is no table, though
    /// three long rules of one extent are crossed by others.
    #[test]
    fn a_sheet_frame_is_no_table() {
        let (w, h) = (1200, 800);
        let mut ink = Ink { w, h, on: vec![false; w * h] };
        for y in [10, 400, 789] {
            rule(&mut ink, 10, y, 1189, y + 1);
        }
        for x in [10, 600, 1188] {
            rule(&mut ink, x, 10, x + 1, 790);
        }
        letter(&mut ink, "GENERAL NOTES", 40.0, 200.0, 20.0, 2.5);
        letter(&mut ink, "SHEET A-101", 640.0, 600.0, 20.0, 2.5);
        let r = read_tables(&ink);
        assert!(r.tables.is_empty() && r.lines.is_empty(), "{r:?}");
    }

    #[test]
    fn a_picture_without_a_table_reads_nothing() {
        let mut ink = Ink { w: 400, h: 200, on: vec![false; 80_000] };
        letter(&mut ink, "NOT A TABLE", 20.0, 100.0, 20.0, 2.0);
        rule(&mut ink, 10, 150, 390, 151);
        assert!(read_tables(&ink).lines.is_empty());
    }

    #[test]
    fn hostile_pictures_do_not_panic() {
        let _ = read_tables(&Ink::default());
        let _ = read_tables(&Ink { w: 10, h: 10, on: vec![true; 3] });
        let _ = read_tables(&Ink { w: 50, h: 50, on: vec![true; 2500] });
        let noise: Vec<bool> = (0..300 * 300).map(|i: usize| (i.wrapping_mul(2_654_435_761) >> 7).is_multiple_of(3)).collect();
        let _ = read_tables(&Ink { w: 300, h: 300, on: noise });
    }
}
