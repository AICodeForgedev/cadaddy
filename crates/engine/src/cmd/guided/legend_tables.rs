//! The legends' tables: their rows, keyed lines, page templates and glyphs, and the kinds they give the devices.

use super::*;
use cadaddy_mepfix::kind::Kind;

/// One SYMBOL | DESCRIPTION table of a legend: its SYMBOL header, where its descriptions start,
/// how far down it reaches, and its description lines.
pub(super) struct LegendTable<'a> {
    pub(super) head: &'a cadaddy_mepfix::sheet_facts::TextItem,
    /// Its DESCRIPTION header's words (`DESCRIPTION - LOW VOLTAGE DEVICES`).
    pub(super) title: &'a str,
    pub(super) desc_x: f64,
    pub(super) below: f64,
    pub(super) rows: Vec<&'a cadaddy_mepfix::sheet_facts::TextItem>,
}

impl LegendTable<'_> {
    pub(super) fn h(&self) -> f64 {
        self.head.height.max(1e-6)
    }

    /// Whether `c` lies in the table's symbol column.
    pub(super) fn in_column(&self, c: cadaddy_geom::Vec2) -> bool {
        c.x > self.head.at.x - 3.0 * self.h() && c.x < self.desc_x && c.y < self.head.at.y && c.y > self.below
    }

    /// The description line a symbol in the column at `c` stands for: the one nearest its middle.
    pub(super) fn row_of(&self, c: cadaddy_geom::Vec2) -> Option<&cadaddy_mepfix::sheet_facts::TextItem> {
        let h = self.h();
        self.rows
            .iter()
            .filter(|t| (t.at.y - c.y).abs() <= 2.0 * t.height.max(h))
            .min_by(|a, b| (a.at.y - c.y).abs().total_cmp(&(b.at.y - c.y).abs()))
            .copied()
    }

    /// The loose linework of each row's symbol cell (left of its description, on its first
    /// line), for the rows that draw `least` objects or more.
    pub(super) fn loose_cells<'d>(
        &self,
        sub: &'d cadaddy_doc::Drawing,
        least: usize,
    ) -> Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<&'d cadaddy_doc::EntityKind>)> {
        self.loose_cells_of(sub, sub.model.iter().map(|e| &**e), least)
    }

    /// [`Self::loose_cells`] among `objects` of `d` (a sheet's own objects in a drawing of many).
    pub(super) fn loose_cells_of<'d>(
        &self,
        d: &'d cadaddy_doc::Drawing,
        objects: impl Iterator<Item = &'d cadaddy_doc::Entity>,
        least: usize,
    ) -> Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<&'d cadaddy_doc::EntityKind>)> {
        let h = self.h();
        let (x0, x1) = (self.head.at.x - 3.0 * h, self.desc_x - 0.5 * h);
        let drawn: Vec<(cadaddy_geom::Bounds2, &cadaddy_doc::EntityKind)> = objects
            .filter(|e| {
                matches!(
                    e.kind,
                    cadaddy_doc::EntityKind::Line(_)
                        | cadaddy_doc::EntityKind::Circle(_)
                        | cadaddy_doc::EntityKind::Arc(_)
                        | cadaddy_doc::EntityKind::LwPolyline(_)
                )
            })
            .filter_map(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                (!b.is_empty() && b.min.x >= x0 && b.max.x <= x1 && b.min.y > self.below && b.max.y < self.head.at.y).then_some((b, &e.kind))
            })
            .take(MAX_LEGEND_SYMBOLS)
            .collect();
        // Each row's band, and the objects drawn inside it.
        let bands: Vec<(f64, f64, f64)> = self
            .rows
            .iter()
            .map(|row| {
                let th = row.height.max(1e-6);
                (row.at.y - 1.0 * th, row.at.y + 1.8 * th, th)
            })
            .collect();
        let mut cells: Vec<Vec<usize>> = bands
            .iter()
            .map(|(y0, y1, _)| drawn.iter().enumerate().filter(|(_, (b, _))| b.min.y >= *y0 && b.max.y <= *y1).map(|(i, _)| i).collect())
            .collect();
        // A symbol drawn taller than its row's band (a camera's body under its row's words and its
        // lens over them, fix-lv-keyed-marks-beside-drawing): a small object of the column with its
        // middle in a row's band, or touching an object of a row's cell, is a part of that row's
        // symbol (of the row nearest its middle).
        let mut placed: BTreeSet<usize> = cells.iter().flatten().copied().collect();
        for _ in 0..LEGEND_CELL_GROW_PASSES {
            let mut grew = false;
            for (i, (b, _)) in drawn.iter().enumerate() {
                if placed.contains(&i) {
                    continue;
                }
                let mid = (b.min.y + b.max.y) / 2.0;
                let touches = |cell: &[usize], th: f64| {
                    let tol = 0.05 * th;
                    cell.iter()
                        .filter_map(|j| drawn.get(*j))
                        .any(|(o, _)| b.min.x <= o.max.x + tol && o.min.x <= b.max.x + tol && b.min.y <= o.max.y + tol && o.min.y <= b.max.y + tol)
                };
                let row = bands
                    .iter()
                    .zip(&cells)
                    .enumerate()
                    .filter(|(_, ((y0, y1, th), cell))| {
                        let small = (b.max.x - b.min.x).max(b.max.y - b.min.y) <= LEGEND_SYMBOL_H * th;
                        small && ((mid >= *y0 && mid <= *y1) || touches(cell, *th))
                    })
                    .min_by(|a, c| {
                        let d = |((y0, y1, _), _): &(&(f64, f64, f64), &Vec<usize>)| ((y0 + y1) / 2.0 - mid).abs();
                        d(&a.1).total_cmp(&d(&c.1))
                    })
                    .map(|(r, _)| r);
                if let Some(cell) = row.and_then(|r| cells.get_mut(r)) {
                    cell.push(i);
                    placed.insert(i);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        self.rows
            .iter()
            .zip(cells)
            .filter_map(|(row, cell)| {
                let cell: Vec<&cadaddy_doc::EntityKind> = cell.iter().filter_map(|i| drawn.get(*i)).map(|(_, k)| *k).collect();
                (cell.len() >= least.max(1)).then_some((*row, cell))
            })
            .collect()
    }
}

/// The SYMBOL | DESCRIPTION tables of a sheet's lettering: each SYMBOL header with the
/// DESCRIPTION header beside it on its row, down to the next SYMBOL header under it (or a long
/// way).
pub(super) fn legend_tables(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<LegendTable<'_>> {
    let heads: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
        texts.iter().filter(|t| t.value.trim().eq_ignore_ascii_case("SYMBOL")).take(20).collect();
    heads
        .into_iter()
        .filter_map(|head| {
            let h = head.height.max(1e-6);
            // Its description column: the DESCRIPTION header beside it, on its row.
            let desc = texts
                .iter()
                .filter(|t| t.value.trim().to_ascii_uppercase().starts_with("DESCRIPTION") && (t.at.y - head.at.y).abs() <= h && t.at.x > head.at.x)
                .min_by(|a, b| (a.at.x - head.at.x).total_cmp(&(b.at.x - head.at.x)))?;
            // The table: down to the next SYMBOL header under this one (or a long way).
            let below = texts
                .iter()
                .filter(|t| t.value.trim().eq_ignore_ascii_case("SYMBOL") && (t.at.x - head.at.x).abs() <= 2.0 * h && t.at.y < head.at.y - h)
                .map(|t| t.at.y)
                .fold(head.at.y - LEGEND_ROWS_H * h, f64::max);
            let rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                texts.iter().filter(|t| (t.at.x - desc.at.x).abs() <= 1.5 * h && t.at.y < head.at.y - 0.5 * h && t.at.y > below).collect();
            Some(LegendTable { head, title: desc.value.trim(), desc_x: desc.at.x, below, rows })
        })
        .collect()
}

/// The legends' device symbols as drawings to look for on the plans (Q6159): each row whose
/// words name a device kind ([`legend_kind`]), drawn by a symbol block (its pieces where the
/// sheet draws it) or loose in its cell. And the row that says a lower-case letter after a
/// circuit is a fixture's switch leg, when a legend has one (its sheet and words).
pub(super) fn legend_templates(pages: &[(String, cadaddy_doc::Drawing)]) -> (Vec<super::unitmarks::Template>, Option<(String, String)>) {
    let mut out: Vec<super::unitmarks::Template> = Vec::new();
    let mut leg_rule = None;
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        page_templates(sub, number, &texts, || sub.model.iter().map(|e| &**e), &mut out, &mut leg_rule);
    }
    (out, leg_rule)
}

/// Each legend row's keyed lines (fix-lv-keyed-marks-beside-drawing), by its sheet and words
/// (upper case): the lines under the row in its table's description column that key a mark
/// (`C = CEILING MOUNTED DOME ...`, `W/B= EXTERIOR BULLET ...`, mepfix `keyed_line`), each
/// written as the row's words, a colon and the line's words (the lines it runs on to included).
pub(super) fn legend_keyed_lines(pages: &[(String, cadaddy_doc::Drawing)]) -> BTreeMap<(String, String), Vec<super::symtable::Key>> {
    let mut out: BTreeMap<(String, String), Vec<super::symtable::Key>> = BTreeMap::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for tb in legend_tables(&texts) {
            let h = tb.h();
            let mut rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = tb.rows.clone();
            rows.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            for (i, row) in rows.iter().enumerate() {
                let next = rows.get(i + 1).map_or(tb.below, |r| r.at.y);
                let th = row.height.max(1e-6);
                // The lettering under the row, down to the next row, in its description column.
                let mut under: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                    .iter()
                    .filter(|t| {
                        t.at.y < row.at.y - 0.3 * th
                            && t.at.y > next + 0.3 * th
                            && t.at.x >= tb.desc_x - 0.5 * h
                            && t.at.x <= tb.desc_x + KEYED_LINE_REACH_H * h
                    })
                    .take(MAX_KEYED_TEXTS)
                    .collect();
                under.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
                let mut lines: Vec<Vec<&cadaddy_mepfix::sheet_facts::TextItem>> = Vec::new();
                for t in under {
                    match lines.last_mut() {
                        Some(line) if line.first().is_some_and(|f| (f.at.y - t.at.y).abs() <= 0.5 * f.height.min(t.height).max(1e-9)) => line.push(t),
                        _ => lines.push(vec![t]),
                    }
                }
                let words = row.value.trim().trim_end_matches(':').trim();
                let mut keys: Vec<super::symtable::Key> = Vec::new();
                // The last key's line and where its words start (the lines it runs on to).
                let mut open: Option<f64> = None;
                for line in &lines {
                    if let Some((mark, said, x)) = cadaddy_mepfix::device_types::keyed_line(line) {
                        keys.push(super::symtable::Key {
                            mark,
                            line: format!("{words}: {said}"),
                            table: tb.title.to_string(),
                            sheet: number.clone(),
                        });
                        open = Some(x);
                    } else if let (Some(x), Some(k)) = (open, keys.last_mut())
                        && line.iter().map(|t| t.at.x).fold(f64::INFINITY, f64::min) >= x - TYPE_COLUMN_RUN_H * h
                    {
                        let more: Vec<&str> = run_on(line).into_iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).collect();
                        k.line = format!("{} {}", k.line, more.join(" ")).chars().take(MAX_KEYED_LINE).collect();
                    } else {
                        open = None;
                    }
                }
                if !keys.is_empty() {
                    out.entry((number.clone(), words.to_ascii_uppercase())).or_default().extend(keys);
                }
            }
        }
    }
    out
}

/// A line's texts left to right while they run on (each starts within [`RUN_ON_GAP_H`] heights of
/// where the one before ends, a letter [`RUN_ON_LETTER_W`] of its height wide): the next table
/// across the sheet (an abbreviations list beside the legend) is no part of the line.
pub(super) fn run_on<'a>(line: &[&'a cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<&'a cadaddy_mepfix::sheet_facts::TextItem> {
    let mut texts: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = line.to_vec();
    texts.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut out: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = Vec::new();
    for t in texts {
        if let Some(last) = out.last() {
            let end = last.at.x + RUN_ON_LETTER_W * last.height * last.value.chars().count() as f64;
            if t.at.x - end > RUN_ON_GAP_H * last.height.max(t.height) {
                break;
            }
        }
        out.push(t);
    }
    out
}

/// A letter's width over its height, and the gap (text heights) that ends a line ([`run_on`]).
pub(super) const RUN_ON_LETTER_W: f64 = 0.75;
pub(super) const RUN_ON_GAP_H: f64 = 3.0;

/// A keyed line's words start at most this many header heights right of the description column.
pub(super) const KEYED_LINE_REACH_H: f64 = 60.0;
/// A line running on from a keyed line starts no more than this many header heights left of
/// where the keyed line's words start.
pub(super) const TYPE_COLUMN_RUN_H: f64 = 1.0;
/// Texts under one legend row looked at, and a keyed line's length, at most.
pub(super) const MAX_KEYED_TEXTS: usize = 400;
pub(super) const MAX_KEYED_LINE: usize = 400;

/// The keyed lines of a legend row (`row` on `sheet`, [`legend_keyed_lines`]).
pub(super) fn row_keys(keyed: &BTreeMap<(String, String), Vec<super::symtable::Key>>, sheet: &str, row: &str) -> Vec<super::symtable::Key> {
    keyed.get(&(sheet.to_string(), row.trim().to_ascii_uppercase())).cloned().unwrap_or_default()
}

/// One sheet's legend drawings into `out` ([`legend_templates`]): its lettering `texts` and its
/// objects (`objects`, of `d`), and the leg rule's row into `leg_rule` when none is there yet.
pub(super) fn page_templates<'d, I: Iterator<Item = &'d cadaddy_doc::Entity>>(
    d: &'d cadaddy_doc::Drawing,
    number: &str,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    objects: impl Fn() -> I,
    out: &mut Vec<super::unitmarks::Template>,
    leg_rule: &mut Option<(String, String)>,
) {
    let tables = legend_tables(texts);
    // The letters in the symbols' boxes the import kept as their blocks' attributes.
    let tags = if tables.is_empty() { Vec::new() } else { symbol_lettering(objects()) };
    for tb in &tables {
        if leg_rule.is_none()
            && let Some(row) = tb.rows.iter().find(|r| says_leg_rule(&r.value))
        {
            *leg_rule = Some((number.to_string(), row.value.trim().to_string()));
        }
        let mut cells: Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<super::unitmarks::Piece>)> = Vec::new();
        for e in objects().filter(|e| matches!(e.kind, cadaddy_doc::EntityKind::Insert(_))).take(MAX_LEGEND_SYMBOLS) {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if b.is_empty() || !tb.in_column(b.center()) {
                continue;
            }
            let Some(row) = tb.row_of(b.center()) else { continue };
            let mut pieces = Vec::new();
            for part in super::modify::explode_kind(d, e).unwrap_or_default().iter().take(MAX_TEMPLATE_PARTS) {
                super::unitmarks::pieces(&part.kind, &mut pieces);
            }
            cells.push((row, pieces));
        }
        // (One object may draw a symbol: a closed polyline's triangle.)
        for (row, cell) in tb.loose_cells_of(d, objects(), 1) {
            let mut pieces = Vec::new();
            for k in cell.into_iter().take(MAX_TEMPLATE_PARTS) {
                super::unitmarks::pieces(k, &mut pieces);
            }
            cells.push((row, pieces));
        }
        // A table of low voltage devices: its symbols are on no power circuit.
        let low_voltage = tb.title.to_ascii_uppercase().contains("LOW VOLTAGE");
        for (row, pieces) in cells {
            let Some((kind, ifc)) = legend_kind(&row.value) else { continue };
            let pieces = without_fill_specks(pieces);
            if let Some(mut tp) = super::unitmarks::Template::new(&row.value, number, kind, ifc, &pieces, row.height) {
                tp.low_voltage = low_voltage;
                // The lettering printed inside its drawing (`CR` in a card reader's box, `P` in a
                // pull station's, `H` in a heat sensor's hexagon): legends draw several devices the
                // same and tell them apart by it, so a copy on a plan is the row's only with it
                // (fix-lv-keyed-marks-beside-drawing).
                tp.letters = letters_inside(texts.iter().chain(&tags), &pieces);
                if !out.contains(&tp) {
                    out.push(tp);
                }
            }
        }
    }
}

/// A legend drawing's pieces without the specks a fill leaves (a filled triangle's edge read as a
/// stroke a twentieth of the symbol long, at a corner that differs from copy to copy on the
/// plans): straight pieces shorter than [`FILL_SPECK_SHARE`] of the drawing's size, when there
/// are one or two of them and [`MIN_PIECES_LEFT`] or more pieces are left
/// (fix-lv-keyed-marks-beside-drawing).
pub(super) fn without_fill_specks(pieces: Vec<super::unitmarks::Piece>) -> Vec<super::unitmarks::Piece> {
    use super::unitmarks::Piece;
    let b = pieces.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
        let q = match *p {
            Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
        };
        [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
    });
    let size = (b[2] - b[0]).max(b[3] - b[1]);
    if !(size.is_finite() && size > 0.0) {
        return pieces;
    }
    let speck = |p: &Piece| matches!(*p, Piece::Seg(a, b) if a.dist(b) < FILL_SPECK_SHARE * size);
    let specks = pieces.iter().filter(|p| speck(p)).count();
    // Many short strokes are drawing (a letter drawn as strokes, a strobe's rays), not specks.
    if specks == 0 || specks > MAX_FILL_SPECKS || pieces.len() - specks < MIN_PIECES_LEFT {
        return pieces;
    }
    pieces.into_iter().filter(|p| !speck(p)).collect()
}

/// A straight piece of a legend drawing shorter than this share of its size is a fill's speck.
pub(super) const FILL_SPECK_SHARE: f64 = 0.08;
/// Specks are left out only while this many pieces are left.
pub(super) const MIN_PIECES_LEFT: usize = 3;
/// A drawing with more short strokes than this draws with them: none is a speck.
pub(super) const MAX_FILL_SPECKS: usize = 2;

/// The short lettering printed inside a legend drawing's box (its `pieces`): each text of one to
/// [`MAX_INSIDE_LETTERS`] letters or digits whose middle is inside the box, upper case, once each.
pub(super) fn letters_inside<'t>(
    texts: impl Iterator<Item = &'t cadaddy_mepfix::sheet_facts::TextItem>,
    pieces: &[super::unitmarks::Piece],
) -> Vec<String> {
    let b = pieces.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
        let q = match *p {
            super::unitmarks::Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            super::unitmarks::Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
        };
        [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
    });
    if !b.iter().all(|v| v.is_finite()) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        let v = t.value.trim().to_ascii_uppercase();
        let n = v.chars().count();
        if !(1..=MAX_INSIDE_LETTERS).contains(&n) || !v.chars().all(|c| c.is_ascii_alphanumeric()) || out.contains(&v) {
            continue;
        }
        let m = super::symtable::text_middle(t);
        if m.x >= b[0] && m.x <= b[2] && m.y >= b[1] && m.y <= b[3] && out.len() < 4 {
            out.push(v);
        }
    }
    out
}

/// The visible attribute lettering of the symbol blocks among `objects` (a PDF import keeps the
/// letters in a symbol's box, `DH` in a door holder's, as its block's attribute), as texts.
pub(super) fn symbol_lettering<'d>(objects: impl Iterator<Item = &'d cadaddy_doc::Entity>) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    let mut out = Vec::new();
    for e in objects {
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().filter(|a| !a.invisible) {
            let t = &a.text;
            let value = t.value.trim();
            let at = t.insert.xy();
            if value.is_empty() || !at.is_finite() || !(t.height.is_finite() && t.height > 0.0) {
                continue;
            }
            if out.len() >= MAX_SYMBOL_LETTERING {
                return out;
            }
            let rotation = if t.rotation.is_finite() { t.rotation } else { 0.0 };
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value: value.to_string(), at, height: t.height, rotation });
        }
    }
    out
}

/// Symbol blocks' lettering read from one sheet, at most.
pub(super) const MAX_SYMBOL_LETTERING: usize = 50_000;

/// Lettering inside a legend drawing: at most this many characters.
pub(super) const MAX_INSIDE_LETTERS: usize = 4;

/// What the legends' drawings say a symbol block a circuit label is printed by is (Q6719).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LabelledGlyph {
    /// The legend's receptacle (or another outlet's) drawing is found in it.
    Outlet,
    /// Another legend row's drawing is (its words, its sheet): an exhaust fan's, a motor's.
    Other(String, String),
    /// No legend drawing is found in it.
    Unmatched,
    /// Nothing to tell by: no lettering height, nothing drawn.
    Unknown,
}

/// The legend drawings `glyphs` found in a symbol block's insert `e` (its lettering `text_h`
/// high): an outlet's first, else another row's, else none ([`LabelledGlyph`]).
pub(super) fn labelled_glyph(d: &cadaddy_doc::Drawing, e: &cadaddy_doc::Entity, glyphs: &[super::unitmarks::Template], text_h: f64) -> LabelledGlyph {
    if !(text_h.is_finite() && text_h > 0.0) {
        return LabelledGlyph::Unknown;
    }
    let b = cadaddy_doc::entity_bounds(d, e, 0);
    if b.is_empty() {
        return LabelledGlyph::Unknown;
    }
    let mut pieces = Vec::new();
    for part in super::modify::explode_kind(d, e).unwrap_or_default().iter().take(MAX_LABELLED_PARTS) {
        super::unitmarks::pieces(&part.kind, &mut pieces);
    }
    if pieces.is_empty() {
        return LabelledGlyph::Unknown;
    }
    let scene = super::unitmarks::Scene::new(pieces, 4.0 * text_h);
    let area = [b.min.x - text_h, b.min.y - text_h, b.max.x + text_h, b.max.y + text_h];
    let found = super::unitmarks::find_symbols(glyphs, &scene, area, text_h);
    let rows: Vec<&super::unitmarks::Template> = found.iter().filter_map(|f| glyphs.get(f.template)).collect();
    if rows.iter().any(|tp| tp.ifc == "IfcOutlet") {
        return LabelledGlyph::Outlet;
    }
    // (A low voltage outlet's drawing carries no power circuit: the label is a receptacle's drawn
    // by it, as the device reading takes it.)
    match rows.iter().find(|tp| !tp.low_voltage && !super::keynotes::lv_kind(&tp.kind)) {
        Some(tp) => LabelledGlyph::Other(tp.row.clone(), tp.sheet.clone()),
        None if rows.is_empty() => LabelledGlyph::Unmatched,
        None => LabelledGlyph::Unknown,
    }
}

/// Objects of one labelled symbol block looked at, at most.
pub(super) const MAX_LABELLED_PARTS: usize = 256;

/// Objects of one legend symbol looked at, at most.
pub(super) const MAX_TEMPLATE_PARTS: usize = 64;

/// Whether a legend row says a lower-case letter by a circuit is the switch leg of the fixture
/// it feeds ("LOWER CASE LETTERING INDICATES SWITCHING SCHEME (I.E. CONNECT LIGHT FIXTURE TO
/// SWITCH LEG "A")").
pub(super) fn says_leg_rule(row: &str) -> bool {
    let u = row.to_ascii_uppercase();
    u.contains("LOWER CASE") && (u.contains("SWITCH") || u.contains("LEG"))
}

/// A legend table's rows reach at most this many header heights down.
pub(super) const LEGEND_ROWS_H: f64 = 150.0;
/// A part of a legend symbol is at most this many of its row's lettering heights across.
pub(super) const LEGEND_SYMBOL_H: f64 = 3.0;
/// Passes a row's cell grows by the parts touching it, at most.
pub(super) const LEGEND_CELL_GROW_PASSES: usize = 4;
/// Symbols looked at on one legend sheet, at most.
pub(super) const MAX_LEGEND_SYMBOLS: usize = 50_000;

/// Each device whose symbol is a legend row's: that row's kind and IFC class, the row its source.
/// How many took one.
pub(super) fn kinds_from_legend(
    d: &cadaddy_doc::Drawing,
    legend: &BTreeMap<Shape, (String, String)>,
    devices: &mut [super::readers::ReadDevice],
) -> usize {
    let mut n = 0usize;
    let mut shapes: BTreeMap<String, Option<Shape>> = BTreeMap::new();
    for dv in devices.iter_mut() {
        if !(dv.kind.is_empty() || dv.kind == Kind::Device) {
            continue;
        }
        let Some(cadaddy_doc::EntityKind::Insert(ins)) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)).map(|e| &e.kind)
        else {
            continue;
        };
        let shape = shapes.entry(ins.block.clone()).or_insert_with(|| symbol_shape(d, &ins.block));
        let Some((desc, sheet)) = shape.as_ref().and_then(|sh| legend.get(sh)) else { continue };
        let Some((kind, ifc)) = legend_kind(desc) else { continue };
        dv.kind = kind.into();
        dv.ifc_class = ifc.into();
        dv.kind_source = format!("{sheet} legend: {desc}");
        n += 1;
    }
    n
}
