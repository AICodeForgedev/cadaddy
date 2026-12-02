//! Walls the build reads off a plan that can't all be walls (Q6583).
//!
//! A plan draws counters, equipment, service windows and repeated linework beside its walls, and
//! read as face pairs they become walls: a small one-room-deep building came out with several
//! times the walls it can hold, and its board, tape and paint priced on them. Three rules:
//! 1. while the plan is read (`wallgen`), two readings of one wall whose bodies overlap are one
//!    wall, a pair walled in on both sides is the air between two walls, and a pair inside a
//!    closed outline deeper than any wall and no deeper than casework
//!    ([`Rules::casework_depth_max_in`]) is the thing drawn there;
//! 2. after the build, a storey whose walls total more than it can hold (its outline's
//!    perimeter, plus its floor cut into the smallest rooms the rules allow,
//!    [`overbuilt_levels`]) is a high finding and an always-asked question before the takeoff;
//! 3. a level's wall board over its walls' area times their faces ([`board_over`]) is a suspect
//!    line of the takeoff;
//! 4. while the plan is read, a group of wall pieces standing free inside the building (no end
//!    meeting another wall, the outside or a door) no longer than
//!    [`Rules::free_standing_max_ft`] is the equipment, shelving or casework drawn there (Q6637,
//!    `wallgen/freestanding.rs`); and a group of pieces each shorter than a room's side hung on
//!    one wall line, its other ends free in the room (stubs, small outlines against a wall: no
//!    door, room name, wall type or a wall ahead of a free end within
//!    [`Rules::hung_free_end_clear_ft`]), is the equipment standing against the wall (Q6670);
//! 5. a storey whose rooms cover far less than its floor ([`under_roomed_levels`]: rooms built to
//!    their casework, or rooms left out) is a finding (Q6487).
//!
//! The numbers are rule data: `wallcheck.json`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

const RULES: &str = include_str!("wallcheck.json");

/// The question for a storey with more walls than it can hold (always asked).
pub const OVERBUILT_QUESTION: &str = "More walls than the storey can hold: level";
/// The answer that keeps the walls as built.
pub const KEEP: &str = "Keep them: the walls are as drawn";
/// The answer that says they need reading again.
pub const RECHECK: &str = "Some are casework or equipment: check the plan's walls (wallgen.plan)";

/// The rule data (`wallcheck.json`).
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// A closed outline deeper than any wall and at most this deep (inches) across its narrowest
    /// side is casework or equipment (a counter, a cabinet run, an appliance): what pairs up
    /// inside it is no wall.
    pub casework_depth_max_in: f64,
    /// The side of the rooms a storey's floor is cut into at its densest (feet): a floor cut all
    /// into such rooms holds the most walls a storey can. 8' (a quarter of a foot of inside walls
    /// to a square foot) is over any building's: guest rooms, offices and closets mixed run about
    /// 0.1-0.2; a storey over it is reading equipment or casework as walls (Q6637: a kitchen's
    /// at 0.37 passed the 5' rule's 0.4).
    pub min_room_side_ft: f64,
    /// A storey's walls over what it can hold by more than this share are reported (0: any).
    pub max_over_ratio: f64,
    /// Faces of a wall that take board.
    pub wall_faces: f64,
    /// A level's wall board over its walls' area times their faces by more than this ratio is
    /// suspect.
    pub board_over_ratio: f64,
    /// A storey with fewer feet of walls is not weighed (a penthouse, a canopy: too little to say).
    pub min_level_walls_ft: f64,
    /// A storey whose built rooms cover less than this share of its floor is reported (a
    /// building's rooms are most of its floor; walls, shafts and chases the rest).
    pub min_room_share: f64,
    /// A group of wall pieces standing free inside the building (no end meeting another wall,
    /// the outside or a door) at most this long on its longest side (feet) is equipment, shelving
    /// or casework (Q6637); longer, a free-standing wall.
    #[serde(default = "free_standing_max_ft")]
    pub free_standing_max_ft: f64,
    /// It stands at least this far (feet) inside the building's outside walls: by them it is a
    /// piece of the outside.
    #[serde(default = "free_standing_shell_clear_ft")]
    pub free_standing_shell_clear_ft: f64,
    /// Free pieces walling in a space at least this across both ways (feet) are a room's walls
    /// (a shaft, a closet, a walk-in), whatever stands against them.
    #[serde(default = "free_standing_room_min_ft")]
    pub free_standing_room_min_ft: f64,
    /// An opening's width (feet): a short piece hung on a wall whose free end comes this close
    /// to a wall ahead of it, or to a door, is a wall leaving a way through; farther, with nothing
    /// there, it is equipment or casework standing against the wall (Q6670).
    #[serde(default = "hung_free_end_clear_ft")]
    pub hung_free_end_clear_ft: f64,
    /// A wall read off a plan agrees with its type's legend thickness within this (inches);
    /// farther apart, its drawn faces are weighed against the plan's wall pen (Q6764).
    #[serde(default = "type_fit_in")]
    pub type_fit_in: f64,
    /// A plan's wall pen is the lightest pen drawing at least this share of its walls' faces (by
    /// length): a face drawn lighter is a layer line inside a wall read as its face (Q6764).
    #[serde(default = "wall_pen_share")]
    pub wall_pen_share: f64,
    /// A plan's cut pen (Q6857) is the pen at which its long walls (a room's side or longer)
    /// drawn in it or a heavier one first make this share of their length; a short piece drawn
    /// lighter than it on both faces, which no wall needs, is equipment or casework below the cut.
    #[serde(default = "cut_pen_share")]
    pub cut_pen_share: f64,
    /// A wall no tag types and whose drawn thickness matches no legend type within
    /// [`Self::type_fit_in`] takes the nearest legend type of its use within this (inches);
    /// farther, it is left untyped and reported (Q6812).
    #[serde(default = "type_nearest_in")]
    pub type_nearest_in: f64,
    /// A plan's note of a wall or soffit above an opening (`LINE OF WALL ABOVE`) is about the
    /// dashed outline within this of it (feet), unless its leader lands on one (Q6823).
    #[serde(default = "wall_above_note_reach_ft")]
    pub wall_above_note_reach_ft: f64,
    /// A room traced more than this share off the area printed in it (`245 SF` under its tag)
    /// is reported: its walls were read or closed wrong, or the print's figure is (Q6708).
    #[serde(default = "printed_area_gap")]
    pub printed_area_gap: f64,
}

fn printed_area_gap() -> f64 {
    0.15
}

fn wall_above_note_reach_ft() -> f64 {
    6.0
}

fn type_nearest_in() -> f64 {
    1.5
}

fn type_fit_in() -> f64 {
    0.25
}

fn wall_pen_share() -> f64 {
    0.25
}

fn cut_pen_share() -> f64 {
    0.5
}

fn hung_free_end_clear_ft() -> f64 {
    3.0
}

fn free_standing_room_min_ft() -> f64 {
    3.0
}

fn free_standing_max_ft() -> f64 {
    16.0
}

fn free_standing_shell_clear_ft() -> f64 {
    2.0
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            casework_depth_max_in: 48.0,
            min_room_side_ft: 8.0,
            max_over_ratio: 0.0,
            wall_faces: 2.0,
            board_over_ratio: 1.25,
            min_level_walls_ft: 40.0,
            min_room_share: 0.5,
            free_standing_max_ft: free_standing_max_ft(),
            free_standing_shell_clear_ft: free_standing_shell_clear_ft(),
            free_standing_room_min_ft: free_standing_room_min_ft(),
            hung_free_end_clear_ft: hung_free_end_clear_ft(),
            type_fit_in: type_fit_in(),
            wall_pen_share: wall_pen_share(),
            cut_pen_share: cut_pen_share(),
            type_nearest_in: type_nearest_in(),
            wall_above_note_reach_ft: wall_above_note_reach_ft(),
            printed_area_gap: printed_area_gap(),
        }
    }
}

pub fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// A storey with more walls than it can hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Overbuilt {
    pub level: String,
    /// Its walls' length, feet.
    pub walls_ft: f64,
    /// The most walls it can hold, feet.
    pub can_hold_ft: f64,
    /// Its outline's perimeter and its floor area (feet, square feet).
    pub perimeter_ft: f64,
    pub area_sq_ft: f64,
}

/// A plan box `[x0, y0, x1, y1]` (drawing units).
pub type PlanBox = [f64; 4];

/// A built floor: its level, its plan box and its plan area (drawing units squared; 0 or not
/// finite: its box's). An irregular slab (an L, a notch, a patio's walls inside its box) covers
/// far less than its box (Q6670: a storey's slab measured by its box held its kitchen's equipment
/// as walls).
pub type Floor = (String, PlanBox, f64);

/// A floor's area, square feet: its plan area, at most its box's.
fn floor_sq_ft(b: &PlanBox, area: f64, upf: f64) -> f64 {
    let boxed = (b[2] - b[0]).abs() * (b[3] - b[1]).abs() / (upf * upf);
    if finite_pos(area) { (area / (upf * upf)).min(boxed) } else { boxed }
}

fn finite_pos(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

fn grow(b: &mut PlanBox, o: &PlanBox) {
    *b = [b[0].min(o[0].min(o[2])), b[1].min(o[1].min(o[3])), b[2].max(o[0].max(o[2])), b[3].max(o[1].max(o[3]))];
}

const EMPTY: PlanBox = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

/// The storeys whose walls total more than they can hold: their outline's perimeter (once round
/// the outside) plus their floor area cut into rooms [`Rules::min_room_side_ft`] square (each
/// such room adds two of its sides, the others its neighbours'), over by more than
/// [`Rules::max_over_ratio`]. `walls`: each built wall's level, length (drawing units) and plan
/// box; `floors`: each built floor (its area its plan area, not its box's; a storey without floors
/// is measured on its walls' extents). `upf` drawing units a foot.
pub fn overbuilt_levels(walls: &[(String, f64, PlanBox)], floors: &[Floor], upf: f64) -> Vec<Overbuilt> {
    let upf = if finite_pos(upf) { upf } else { 12.0 };
    let r = rules();
    let side = if finite_pos(r.min_room_side_ft) { r.min_room_side_ft } else { 8.0 };
    let mut by: BTreeMap<String, (f64, PlanBox)> = BTreeMap::new();
    for (level, len, b) in walls {
        if level.is_empty() || !finite_pos(*len) || !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let e = by.entry(level.clone()).or_insert((0.0, EMPTY));
        e.0 += len / upf;
        grow(&mut e.1, b);
    }
    // Each storey's floors: their area (each floor's plan area) and their extents.
    let mut fl: BTreeMap<String, (f64, PlanBox)> = BTreeMap::new();
    for (level, b, area) in floors {
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let e = fl.entry(level.clone()).or_insert((0.0, EMPTY));
        e.0 += floor_sq_ft(b, *area, upf);
        grow(&mut e.1, b);
    }
    let mut out = Vec::new();
    for (level, (walls_ft, wb)) in by {
        if walls_ft < r.min_level_walls_ft {
            continue;
        }
        let (area, b) = match fl.get(&level) {
            Some((a, b)) if *a > 0.0 && b[2] > b[0] && b[3] > b[1] => {
                // Floors laid over each other count once: no more than their extents.
                let whole = (b[2] - b[0]) * (b[3] - b[1]) / (upf * upf);
                (a.min(whole), *b)
            }
            _ => ((wb[2] - wb[0]).abs() * (wb[3] - wb[1]).abs() / (upf * upf), wb),
        };
        let perimeter = 2.0 * ((b[2] - b[0]).abs() + (b[3] - b[1]).abs()) / upf;
        if !(finite_pos(area) && finite_pos(perimeter)) {
            continue;
        }
        let can_hold = perimeter + 2.0 * area / side;
        if walls_ft > can_hold * (1.0 + r.max_over_ratio.max(0.0)) {
            out.push(Overbuilt { level, walls_ft, can_hold_ft: can_hold, perimeter_ft: perimeter, area_sq_ft: area });
        }
    }
    out
}

/// A storey whose rooms cover far less than its floor.
#[derive(Clone, Debug, PartialEq)]
pub struct UnderRoomed {
    pub level: String,
    /// Its rooms' floor area and its floor's, square feet.
    pub rooms_sq_ft: f64,
    pub floor_sq_ft: f64,
}

/// The storeys with rooms whose rooms cover less than [`Rules::min_room_share`] of their floor:
/// `rooms` each built room's level and floor area (square feet), `floors` each built floor (its
/// plan area; laid over each other they count once: no more than their extents). A storey with
/// no floor, or none of its rooms built, isn't weighed here. `upf` drawing units a foot.
pub fn under_roomed_levels(rooms: &[(String, f64)], floors: &[Floor], upf: f64) -> Vec<UnderRoomed> {
    let upf = if finite_pos(upf) { upf } else { 12.0 };
    let share = rules().min_room_share;
    if !finite_pos(share) {
        return Vec::new();
    }
    let mut by: BTreeMap<String, f64> = BTreeMap::new();
    for (level, a) in rooms {
        if !level.is_empty() && finite_pos(*a) {
            *by.entry(level.clone()).or_default() += a;
        }
    }
    let mut fl: BTreeMap<String, (f64, PlanBox)> = BTreeMap::new();
    for (level, b, area) in floors {
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let e = fl.entry(level.clone()).or_insert((0.0, EMPTY));
        e.0 += floor_sq_ft(b, *area, upf);
        grow(&mut e.1, b);
    }
    let mut out = Vec::new();
    for (level, rooms_sq_ft) in by {
        let Some((a, b)) = fl.get(&level) else { continue };
        let whole = (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0) / (upf * upf);
        let floor_sq_ft = a.min(whole);
        if finite_pos(floor_sq_ft) && rooms_sq_ft < share * floor_sq_ft {
            out.push(UnderRoomed { level, rooms_sq_ft, floor_sq_ft });
        }
    }
    out
}

/// A room whose traced area is off the area its plan prints in it.
#[derive(Clone, Debug, PartialEq)]
pub struct OffPrinted {
    pub level: String,
    /// Its name and number as the model lists it.
    pub room: String,
    /// Square feet: as traced (the model's) and as printed.
    pub traced_sq_ft: f64,
    pub printed_sq_ft: f64,
}

/// The rooms traced more than [`Rules::printed_area_gap`] off the area printed in them (`rooms`:
/// level, room, traced and printed square feet; rooms with no printed area aren't weighed), the
/// farthest off first (Q6708).
pub fn off_printed_area(rooms: &[(String, String, f64, Option<f64>)]) -> Vec<OffPrinted> {
    let gap = rules().printed_area_gap;
    if !finite_pos(gap) {
        return Vec::new();
    }
    let mut out: Vec<OffPrinted> = rooms
        .iter()
        .filter_map(|(level, room, traced, printed)| {
            let printed = printed.filter(|p| finite_pos(*p))?;
            let traced = if traced.is_finite() && *traced >= 0.0 { *traced } else { 0.0 };
            ((traced - printed).abs() > gap * printed).then(|| OffPrinted {
                level: level.clone(),
                room: room.clone(),
                traced_sq_ft: traced,
                printed_sq_ft: printed,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        let off = |x: &OffPrinted| (x.traced_sq_ft - x.printed_sq_ft).abs() / x.printed_sq_ft;
        off(b).total_cmp(&off(a))
    });
    out
}

/// Whether a level's wall board (square feet) is over its walls' area (square feet) times their
/// faces by more than the rules allow.
pub fn board_over(board_sq_ft: f64, wall_sq_ft: f64) -> bool {
    let r = rules();
    finite_pos(board_sq_ft) && finite_pos(wall_sq_ft) && board_sq_ft > wall_sq_ft * r.wall_faces.max(1.0) * r.board_over_ratio.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_load() {
        let r = rules();
        assert!(r.casework_depth_max_in > 20.0 && r.min_room_side_ft > 0.0 && r.wall_faces >= 1.0 && r.board_over_ratio >= 1.0);
        assert!(r.printed_area_gap > 0.0 && r.printed_area_gap < 1.0);
    }

    /// Q6708: a room traced more than the rules' share (15%) off the area printed in it is
    /// reported, the farthest off first; within it, or with no printed area, it isn't.
    #[test]
    fn a_room_traced_far_off_its_printed_area_is_reported() {
        let room = |name: &str, traced: f64, printed: Option<f64>| ("Level 1".to_string(), name.to_string(), traced, printed);
        let off = off_printed_area(&[
            room("DINING 100", 600.0, Some(1000.0)),
            room("OFFICE 101", 110.0, Some(100.0)),
            room("KITCHEN 102", 330.0, Some(400.0)),
            room("STORE 103", 50.0, None),
            room("BAR 104", f64::NAN, Some(80.0)),
            room("HALL 105", 90.0, Some(0.0)),
        ]);
        let names: Vec<&str> = off.iter().map(|o| o.room.as_str()).collect();
        assert_eq!(names, ["BAR 104", "DINING 100", "KITCHEN 102"], "{off:?}");
        assert_eq!(off.get(1).map(|o| (o.traced_sq_ft, o.printed_sq_ft)), Some((600.0, 1000.0)));
    }

    /// A rectangle of walls `w` × `h` feet, with `extra` feet of walls inside (inches, 12 a foot).
    fn storey(level: &str, w: f64, h: f64, extra: f64) -> Vec<(String, f64, PlanBox)> {
        let (w, h) = (w * 12.0, h * 12.0);
        let mut v = vec![
            (level.to_string(), w, [0.0, 0.0, w, 0.0]),
            (level.to_string(), w, [0.0, h, w, h]),
            (level.to_string(), h, [0.0, 0.0, 0.0, h]),
            (level.to_string(), h, [w, 0.0, w, h]),
        ];
        // The inside walls, each across the building.
        let mut left = extra * 12.0;
        let mut x = 6.0;
        while left > 0.0 {
            let l = left.min(h);
            v.push((level.to_string(), l, [x, 0.0, x, l]));
            left -= l;
            x = (x + 6.0).min(w - 1.0);
        }
        v
    }

    #[test]
    fn a_small_building_with_several_times_its_walls_is_overbuilt() {
        // 46' × 19': 130' round the outside, 874 sq ft; at most 130 + 2 × 874 / 8 ≈ 349' of walls
        // (a floor all in 8' rooms) — 580' is not a building's.
        let walls = storey("Level 1", 46.0, 19.0, 450.0);
        let over = overbuilt_levels(&walls, &[], 12.0);
        assert_eq!(over.len(), 1, "{over:?}");
        let o = &over[0];
        assert_eq!(o.level, "Level 1");
        assert!((o.walls_ft - 580.0).abs() < 1.0 && o.can_hold_ft < o.walls_ft, "{o:?}");
        // The same storey with a few rooms' walls is a building.
        assert!(overbuilt_levels(&storey("Level 1", 46.0, 19.0, 60.0), &[], 12.0).is_empty());
    }

    /// Q6637: a storey reading its kitchen's equipment as walls (about 0.37 ft of wall to the
    /// square foot, over twice a building's) is reported; its real walls are not.
    #[test]
    fn a_storey_with_twice_a_buildings_walls_to_its_floor_is_overbuilt() {
        // 70' × 40' (2,800 sq ft, 220' round): at most 220 + 2 × 2,800 / 8 = 920'.
        let floors = vec![("Level 1".to_string(), [0.0, 0.0, 70.0 * 12.0, 40.0 * 12.0], 0.0)];
        let over = overbuilt_levels(&storey("Level 1", 70.0, 40.0, 820.0), &floors, 12.0);
        assert_eq!(over.len(), 1, "{over:?}");
        assert!((over[0].walls_ft - 1_040.0).abs() < 1.0 && (over[0].can_hold_ft - 920.0).abs() < 1.0, "{over:?}");
        // Its shell and about 300' of rooms inside: a building.
        assert!(overbuilt_levels(&storey("Level 1", 70.0, 40.0, 300.0), &floors, 12.0).is_empty());
    }

    /// Q6670: storeys reading their kitchens' equipment as walls (0.37 and 0.42 ft of wall to the
    /// square foot of slab) on slabs much smaller than their boxes are reported, measured on the
    /// slab's own area; by their boxes they passed. With their real walls they pass.
    #[test]
    fn an_irregular_slab_holds_its_own_area_of_walls_not_its_boxes() {
        let sq = 144.0;
        // An 88' x 39' box round a 2,966 sq ft slab: 1,097' of walls. By the box: 254' + 2 x
        // 3,432 / 8 = 1,112' (passed); by the slab: 254' + 741.5' = 995.5'.
        let walls = storey("Level 1", 88.0, 39.0, 1_097.0 - 254.0);
        let boxed = vec![("Level 1".to_string(), [0.0, 0.0, 88.0 * 12.0, 39.0 * 12.0], 0.0)];
        assert!(overbuilt_levels(&walls, &boxed, 12.0).is_empty());
        let slab = vec![("Level 1".to_string(), [0.0, 0.0, 88.0 * 12.0, 39.0 * 12.0], 2_966.0 * sq)];
        let over = overbuilt_levels(&walls, &slab, 12.0);
        assert_eq!(over.len(), 1, "{over:?}");
        assert!((over[0].area_sq_ft - 2_966.0).abs() < 1e-6 && (over[0].can_hold_ft - 995.5).abs() < 1e-6, "{over:?}");
        // About 500' of walls there: a building.
        assert!(overbuilt_levels(&storey("Level 1", 88.0, 39.0, 250.0), &slab, 12.0).is_empty());
        // A 112' x 72' box round a 5,555 sq ft slab: 2,354' of walls (0.42 ft a sq ft).
        let walls = storey("Level 1", 112.0, 72.0, 2_354.0 - 368.0);
        let boxed = vec![("Level 1".to_string(), [0.0, 0.0, 112.0 * 12.0, 72.0 * 12.0], 0.0)];
        assert!(overbuilt_levels(&walls, &boxed, 12.0).is_empty());
        let slab = vec![("Level 1".to_string(), [0.0, 0.0, 112.0 * 12.0, 72.0 * 12.0], 5_555.0 * sq)];
        assert_eq!(overbuilt_levels(&walls, &slab, 12.0).len(), 1);
        // A plan area bigger than its box (floors laid over each other) is the box's.
        let over = vec![("Level 1".to_string(), [0.0, 0.0, 88.0 * 12.0, 39.0 * 12.0], 9_000.0 * sq)];
        assert!(overbuilt_levels(&storey("Level 1", 88.0, 39.0, 843.0), &over, 12.0).is_empty());
        // The rooms' share of the floor is weighed on the slab too.
        let slab = vec![("Level 1".to_string(), [0.0, 0.0, 88.0 * 12.0, 39.0 * 12.0], 2_966.0 * sq)];
        let under = under_roomed_levels(&[("Level 1".into(), 1_600.0)], &slab, 12.0);
        assert!(under.is_empty(), "{under:?}");
    }

    #[test]
    fn a_dense_storey_of_small_rooms_is_not() {
        // A long building of guest rooms: 230' × 66', walls every 13' both sides of a corridor,
        // demising and bathroom walls: about 3,000'.
        let walls = storey("Level 2", 230.0, 66.0, 2_400.0);
        assert!(overbuilt_levels(&walls, &[], 12.0).is_empty());
        // Its floors give its area: the same.
        let floors = vec![("Level 2".to_string(), [0.0, 0.0, 230.0 * 12.0, 66.0 * 12.0], 0.0)];
        assert!(overbuilt_levels(&walls, &floors, 12.0).is_empty());
    }

    #[test]
    fn a_floor_smaller_than_the_walls_extents_holds_less() {
        // Walls strewn over 46' × 19' round a floor of 20' × 10': the floor is what holds them.
        let walls = storey("L1", 46.0, 19.0, 120.0);
        assert!(overbuilt_levels(&walls, &[], 12.0).is_empty());
        let floors = vec![("L1".to_string(), [0.0, 0.0, 240.0, 120.0], 0.0)];
        assert_eq!(overbuilt_levels(&walls, &floors, 12.0).len(), 1);
    }

    #[test]
    fn a_few_walls_are_not_weighed() {
        let walls = vec![("Roof".to_string(), 30.0 * 12.0, [0.0, 0.0, 12.0, 0.0])];
        assert!(overbuilt_levels(&walls, &[], 12.0).is_empty());
    }

    #[test]
    fn hostile_numbers_are_skipped() {
        let walls = vec![
            ("L1".to_string(), f64::NAN, [0.0, 0.0, 1.0, 1.0]),
            ("L1".to_string(), 1e9, [f64::INFINITY, 0.0, 1.0, 1.0]),
            (String::new(), 100.0, [0.0, 0.0, 1.0, 1.0]),
        ];
        assert!(overbuilt_levels(&walls, &[("L1".into(), [f64::NAN; 4], f64::NAN)], f64::NAN).is_empty());
    }

    #[test]
    fn rooms_far_short_of_their_floor_are_reported() {
        // A 45' x 19' floor (855 sq ft): rooms of 211 sq ft are rooms built to their counters;
        // 586 sq ft is the building's rooms.
        let floors = vec![("Level 1".to_string(), [0.0, 0.0, 45.0 * 12.0, 19.0 * 12.0], 0.0)];
        let under = under_roomed_levels(&[("Level 1".into(), 166.0), ("Level 1".into(), 45.0)], &floors, 12.0);
        assert_eq!(under.len(), 1, "{under:?}");
        assert!((under[0].rooms_sq_ft - 211.0).abs() < 1e-9 && (under[0].floor_sq_ft - 855.0).abs() < 1e-6, "{under:?}");
        assert!(under_roomed_levels(&[("Level 1".into(), 524.0), ("Level 1".into(), 62.0)], &floors, 12.0).is_empty());
        // No floor, or no room: not weighed. Hostile numbers are skipped.
        assert!(under_roomed_levels(&[("Level 2".into(), 10.0)], &floors, 12.0).is_empty());
        assert!(under_roomed_levels(&[], &floors, 12.0).is_empty());
        assert!(under_roomed_levels(&[("Level 1".into(), f64::NAN)], &[("Level 1".into(), [f64::NAN; 4], f64::NAN)], f64::NAN).is_empty());
    }

    #[test]
    fn board_over_its_walls_faces_is_suspect() {
        assert!(!board_over(11_000.0, 5_700.0));
        assert!(board_over(15_552.0, 5_700.0));
        assert!(!board_over(f64::NAN, 5_700.0) && !board_over(100.0, 0.0));
    }
}
