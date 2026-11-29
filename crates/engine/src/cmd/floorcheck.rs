//! A storey's floor against its rooms and the floor area its documents print (Q6879).
//!
//! Every room of a storey stands on its floor: a room with no floor under most of it is reported
//! (the floor's outline left it out, or the room is outdoors). A cover or code sheet prints each
//! storey's floor area under a heading (`ACTUAL AREA:` then `FIRST FLOOR: 4,814 SF`,
//! `MEZZANINE: 905 SF`; rule data `levels.printed_area_words`): the built floor's area is reported
//! beside it.

use cadaddy_geom::Vec2;

/// A storey's floor area as a sheet prints it: its canonical level (`LEVEL 1`, `MEZZANINE`), the
/// label printed and the square feet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrintedArea {
    pub level: String,
    pub label: String,
    pub sq_ft: f64,
}

/// Most texts weighed for the printed areas.
const MAX_TEXTS: usize = 400_000;
/// Most headings looked under.
const MAX_HEADINGS: usize = 16;
/// How far under its heading a block's rows run, in the heading's text heights.
const BLOCK_DEPTH: f64 = 12.0;
/// How far right of its heading's start a block's rows reach, in text heights (a row's label and
/// its figure lettered apart).
const BLOCK_WIDTH: f64 = 40.0;
/// Two texts this near in height (of the heading's text height) letter one row.
const ROW_TOLERANCE: f64 = 0.45;

/// The words of a text, upper case, punctuation dropped, one space between.
fn words(t: &str) -> String {
    t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The storeys' floor areas the sheets print (`texts`: text, insertion point, height): under each
/// heading of `levels.printed_area_words`, the rows that name a level and give an area
/// (`First Floor: 4,814 sf`, the label and the figure one text or two), until a row that doesn't.
/// A level printed twice keeps its first figure.
pub(crate) fn printed_level_areas(texts: &[(String, Vec2, f64)]) -> Vec<PrintedArea> {
    let headings: Vec<String> = cadaddy_mepfix::wordrules::words("levels.printed_area_words").iter().map(|w| words(w)).collect();
    let texts = texts.get(..texts.len().min(MAX_TEXTS)).unwrap_or_default();
    let mut out: Vec<PrintedArea> = Vec::new();
    let heads = texts.iter().filter(|(t, at, h)| {
        let w = words(t);
        at.is_finite() && h.is_finite() && *h > 0.0 && headings.iter().any(|k| !k.is_empty() && (w == *k || w.starts_with(&format!("{k} "))))
    });
    for (_, at, h) in heads.take(MAX_HEADINGS) {
        // The rows under it, top down.
        let mut below: Vec<&(String, Vec2, f64)> = texts
            .iter()
            .filter(|(t, p, _)| {
                !t.trim().is_empty()
                    && p.is_finite()
                    && p.y < at.y - ROW_TOLERANCE * h
                    && p.y > at.y - BLOCK_DEPTH * h
                    && p.x > at.x - 2.0 * h
                    && p.x < at.x + BLOCK_WIDTH * h
            })
            .collect();
        below.sort_by(|a, b| b.1.y.total_cmp(&a.1.y).then(a.1.x.total_cmp(&b.1.x)));
        let mut rows: Vec<Vec<&(String, Vec2, f64)>> = Vec::new();
        for t in below {
            match rows.last_mut() {
                Some(row) if row.first().is_some_and(|f| (f.1.y - t.1.y).abs() <= ROW_TOLERANCE * h) => row.push(t),
                _ => rows.push(vec![t]),
            }
        }
        let mut found = 0usize;
        for mut row in rows {
            row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            let line = row.iter().map(|t| t.0.trim()).collect::<Vec<_>>().join(" ");
            let read = read_row(&line);
            match read {
                Some((level, label, sq_ft)) => {
                    found += 1;
                    if !out.iter().any(|p| p.level == level) {
                        out.push(PrintedArea { level, label, sq_ft });
                    }
                }
                // The block ends at the first row that isn't one (a row before any is the
                // heading's second line).
                None if found > 0 => break,
                None => {}
            }
        }
    }
    out
}

/// A row of a printed-area block: the level its label names (canonical), the label and the
/// square feet (`Mezzanine: 905 sf`). None for a row naming no level or giving no area.
fn read_row(line: &str) -> Option<(String, String, f64)> {
    let first_digit = line.find(|c: char| c.is_ascii_digit())?;
    let (label, figure) = match line.split_once(':') {
        Some((l, f)) if l.len() <= first_digit => (l, f),
        _ => line.split_at(first_digit),
    };
    let label = label.trim().trim_end_matches(['-', '=']).trim();
    let sq_ft = super::perceive::geometry::area_figure_sf(figure.trim())?;
    let (level, kind) = cadaddy_walk3d::levels::canonical_level(label)?;
    use cadaddy_walk3d::levels::DatumKind as K;
    matches!(kind, K::Floor | K::Basement | K::Mezzanine | K::Penthouse).then(|| (level, label.to_string(), sq_ft))
}

/// A room's share of floor under it below which it is reported.
const ROOM_ON_FLOOR: f64 = 0.5;
/// The sample spacing over a room's outline, feet.
const SAMPLE_FT: f64 = 1.0;
/// Most samples taken over one room.
const MAX_SAMPLES: usize = 20_000;

/// Whether `p` lies inside the triangle `t`.
fn in_triangle(p: Vec2, t: &[Vec2; 3]) -> bool {
    let s = |a: Vec2, b: Vec2| (b - a).cross(p - a);
    let (d0, d1, d2) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
    let neg = d0 < 0.0 || d1 < 0.0 || d2 < 0.0;
    let pos = d0 > 0.0 || d1 > 0.0 || d2 > 0.0;
    !(neg && pos)
}

/// Whether `p` lies inside the polygon `outline` (even–odd).
fn in_outline(p: Vec2, outline: &[Vec2]) -> bool {
    let mut inside = false;
    let mut prev = outline.last().copied().unwrap_or(p);
    for &q in outline {
        if (q.y > p.y) != (prev.y > p.y) && p.x < (prev.x - q.x) * (p.y - q.y) / (prev.y - q.y) + q.x {
            inside = !inside;
        }
        prev = q;
    }
    inside
}

/// The share of a room's outline (plan, sheet units) over its floor's up-facing triangles
/// (`floor`), sampled every [`SAMPLE_FT`] (`upf` units a foot); None for an outline too small or
/// broken to sample.
pub(crate) fn share_on_floor(outline: &[Vec2], floor: &[[Vec2; 3]], upf: f64) -> Option<f64> {
    if outline.len() < 3 || outline.iter().any(|p| !p.is_finite()) || !(upf.is_finite() && upf > 0.0) {
        return None;
    }
    let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in outline {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let area = (hi.x - lo.x) * (hi.y - lo.y);
    let step = (SAMPLE_FT * upf).max((area / MAX_SAMPLES as f64).sqrt());
    if !(step.is_finite() && step > 0.0) {
        return None;
    }
    // The floor's triangles near the room only.
    let near: Vec<&[Vec2; 3]> = floor
        .iter()
        .filter(|t| {
            let (x0, x1) = (t[0].x.min(t[1].x).min(t[2].x), t[0].x.max(t[1].x).max(t[2].x));
            let (y0, y1) = (t[0].y.min(t[1].y).min(t[2].y), t[0].y.max(t[1].y).max(t[2].y));
            x1 >= lo.x && x0 <= hi.x && y1 >= lo.y && y0 <= hi.y
        })
        .collect();
    let (mut all, mut on) = (0usize, 0usize);
    let mut y = lo.y + step / 2.0;
    while y < hi.y && all < MAX_SAMPLES {
        let mut x = lo.x + step / 2.0;
        while x < hi.x && all < MAX_SAMPLES {
            let p = Vec2::new(x, y);
            if in_outline(p, outline) {
                all += 1;
                if near.iter().any(|t| in_triangle(p, t)) {
                    on += 1;
                }
            }
            x += step;
        }
        y += step;
    }
    (all > 0).then(|| on as f64 / all as f64)
}

/// Whether a room with `share` of its outline over its floor ([`share_on_floor`]) is off it.
pub(crate) fn off_floor(share: f64) -> bool {
    share < ROOM_ON_FLOOR
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str, x: f64, y: f64) -> (String, Vec2, f64) {
        (s.to_string(), Vec2::new(x, y), 12.0)
    }

    /// Q6879: the code sheet's `Actual Area:` block, each storey's label and figure one text or
    /// two, read per level; the rows after the block (another heading, a total of no level) are
    /// not.
    #[test]
    fn the_code_sheets_actual_area_per_storey_is_read() {
        let texts = vec![
            t("Allowable area for group A-2:", 2394.0, 1552.0),
            t("Tabular allowable area (table 503): 6,000 sf", 2394.0, 1533.0),
            t("Actual Area:", 2394.0, 1302.0),
            t("First Floor:", 2394.0, 1282.0),
            t("4,814 sf", 2490.0, 1282.0),
            t("Mezzanine: 905 sf", 2394.0, 1263.0),
            t("Actual Height", 2394.0, 1225.0),
            t("30'-0\"", 2394.0, 1205.0),
            t("Mezz. dining/drinking area: 816 sf", 2394.0, 1070.0),
        ];
        let got = printed_level_areas(&texts);
        assert_eq!(
            got,
            vec![
                PrintedArea { level: "LEVEL 1".into(), label: "First Floor".into(), sq_ft: 4814.0 },
                PrintedArea { level: "MEZZANINE".into(), label: "Mezzanine".into(), sq_ft: 905.0 },
            ]
        );
        // No heading: nothing (a room's printed area is no storey's).
        assert!(printed_level_areas(&texts[3..6]).is_empty());
        assert!(printed_level_areas(&[]).is_empty());
        assert!(printed_level_areas(&[t("ACTUAL AREA", f64::NAN, 0.0), t("Level 2: 1 sf", 0.0, -12.0)]).is_empty());
    }

    /// Q6879: a room with no floor under most of it is off its floor; one standing on it isn't.
    #[test]
    fn a_room_with_no_floor_under_it_is_off_its_floor() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // The floor: 40' × 30' (two triangles).
        let floor = [[p(0.0, 0.0), p(40.0, 0.0), p(40.0, 30.0)], [p(0.0, 0.0), p(40.0, 30.0), p(0.0, 30.0)]];
        let on = [p(5.0, 5.0), p(15.0, 5.0), p(15.0, 15.0), p(5.0, 15.0)];
        let half = [p(35.0, 5.0), p(45.0, 5.0), p(45.0, 15.0), p(35.0, 15.0)];
        let off = [p(-12.0, 5.0), p(-2.0, 5.0), p(-2.0, 15.0), p(-12.0, 15.0)];
        let share = |o: &[Vec2]| share_on_floor(o, &floor, 12.0).unwrap();
        assert!((share(&on) - 1.0).abs() < 1e-9 && !off_floor(share(&on)));
        assert!((share(&half) - 0.5).abs() < 0.05);
        assert!(share(&off) == 0.0 && off_floor(share(&off)));
        assert_eq!(share_on_floor(&on[..2], &floor, 12.0), None);
        assert_eq!(share_on_floor(&[p(f64::NAN, 0.0), p(1.0, 0.0), p(1.0, 1.0)], &floor, 12.0), None);
    }
}
