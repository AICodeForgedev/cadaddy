//! Glazed openings in outside walls (Q6904): an opening the plan spans with glazing linework is a
//! window or a storefront however wide, never an open hole. The rules (rule data
//! `storefront.json`, trade practice and drafting convention):
//! - a pane line may be broken at its mullions into any number of pieces, each break no wider
//!   than a mullion and either ticked across the frame or short beside the panes it parts (a
//!   dash's break is as long as a dash), so a wide storefront with many mullions is glazed;
//! - a glazed opening may be wider than the building's widest door or window opening, up to
//!   [`Rules::max_glazed_opening_ft`], when its glazing shows a mullion (no pane spans that far);
//! - an opening with no tag of its own is the scheduled type whose width is nearest its own,
//!   within [`Rules::type_width_tol_in`];
//! - a glazed opening wider than [`Rules::storefront_min_ft`] is a storefront assembly: its
//!   takeoff is its glazing area and its frame's length ([`frame_lf`]).

use serde::Deserialize;
use std::sync::OnceLock;

const RULES: &str = include_str!("storefront.json");

/// The rule data (`storefront.json`); the same values built in when it can't be read.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub storefront_min_ft: f64,
    pub storefront_basis: String,
    pub max_glazed_opening_ft: f64,
    pub mullion_break_max_in: f64,
    pub mullion_break_share: f64,
    pub type_width_tol_in: f64,
    pub frame_basis: String,
    /// A scheduled type no plan tags is set in the outside wall run whose length is its width
    /// within this (Q6955, [`super::bywidth`]).
    pub untagged_type_run_tol_in: f64,
    pub untagged_type_basis: String,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            storefront_min_ft: 8.0,
            storefront_basis: "trade practice: a glazed opening in an outside wall wider than 8'-0\" is a storefront assembly".into(),
            max_glazed_opening_ft: 60.0,
            mullion_break_max_in: 8.0,
            mullion_break_share: 0.2,
            type_width_tol_in: 6.0,
            frame_basis: "frame lf = the assembly's perimeter and one vertical mullion its height tall per mullion the plan draws".into(),
            untagged_type_run_tol_in: 12.0,
            untagged_type_basis: "inferred from the schedule by width, not tagged on plan: a scheduled storefront type no plan tags anywhere is set in the outside wall run whose length matches its width; review its place against the elevations".into(),
        }
    }
}

/// The rules, each value kept to a sane range (a bad edit of the data can't make every gap a
/// storefront or none).
pub(crate) fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let d = Rules::default();
        let mut r: Rules = serde_json::from_str(RULES).unwrap_or_default();
        let keep = |v: f64, lo: f64, hi: f64, or: f64| if v.is_finite() && v >= lo && v <= hi { v } else { or };
        r.storefront_min_ft = keep(r.storefront_min_ft, 3.0, 40.0, d.storefront_min_ft);
        r.max_glazed_opening_ft = keep(r.max_glazed_opening_ft, 8.0, 200.0, d.max_glazed_opening_ft);
        r.mullion_break_max_in = keep(r.mullion_break_max_in, 0.5, 24.0, d.mullion_break_max_in);
        r.mullion_break_share = keep(r.mullion_break_share, 0.01, 0.5, d.mullion_break_share);
        r.type_width_tol_in = keep(r.type_width_tol_in, 0.0, 24.0, d.type_width_tol_in);
        r.untagged_type_run_tol_in = keep(r.untagged_type_run_tol_in, 0.0, 36.0, d.untagged_type_run_tol_in);
        if r.untagged_type_basis.trim().is_empty() {
            r.untagged_type_basis = d.untagged_type_basis;
        }
        r
    })
}

/// Whether a glazed opening `width_in` wide is a storefront assembly by its width alone.
pub(crate) fn wide_enough(width_in: f64) -> bool {
    width_in.is_finite() && width_in > rules().storefront_min_ft * 12.0
}

/// A storefront's frame length, feet: its perimeter (head, sill, two jambs) and one vertical
/// mullion its height tall for each mullion the plan draws. 0 for a bad size.
pub(crate) fn frame_lf(width_ft: f64, height_ft: f64, mullions: usize) -> f64 {
    if !(width_ft.is_finite() && height_ft.is_finite() && width_ft > 0.0 && height_ft > 0.0) {
        return 0.0;
    }
    let mullions = mullions.min(MAX_MULLIONS) as f64;
    2.0 * (width_ft + height_ft) + mullions * height_ft
}

/// Most mullions counted in one opening (hostile drawings).
pub(crate) const MAX_MULLIONS: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_read_and_frame_length() {
        let r = rules();
        assert!((r.storefront_min_ft - 8.0).abs() < 1e-9);
        assert!((r.type_width_tol_in - 6.0).abs() < 1e-9);
        assert!(r.max_glazed_opening_ft >= 30.0);
        assert!(!r.storefront_basis.is_empty() && !r.frame_basis.is_empty());
        assert!(wide_enough(97.0) && !wide_enough(96.0) && !wide_enough(f64::NAN));
        // 15' x 12' with 4 mullions: 2 x 27 + 4 x 12.
        assert!((frame_lf(15.0, 12.0, 4) - 102.0).abs() < 1e-9);
        assert_eq!(frame_lf(f64::NAN, 12.0, 4), 0.0);
        assert_eq!(frame_lf(10.0, 10.0, usize::MAX), 40.0 + MAX_MULLIONS as f64 * 10.0);
    }

    /// A storefront by its width alone (no mark, no row) is framed as the storefront kind
    /// (`winframe.json`), a window as the default kind.
    #[test]
    fn a_storefront_by_width_has_the_storefront_frame() {
        let f = super::super::winframe::Frames::of(None);
        assert_eq!(f.frame_as(None, true).depth_in, 4.5);
        assert_eq!(f.frame_as(None, true).plane, super::super::winframe::Plane::Centre);
        assert_eq!(f.frame_as(None, false).depth_in, 3.25);
    }
}
