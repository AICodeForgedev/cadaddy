use super::*;

/// A keynote conduit through a rated wall: a penetration with the wall type's rating, the
/// note's own, and the firestop; an unrated wall (not in the list) and a wall it ends inside
/// are none.
#[test]
fn a_keynote_conduit_through_a_rated_wall_is_a_penetration() {
    use super::super::conduitroute::Rated;
    use cadaddy_geom::Vec2;
    let sp = cadaddy_walk3d::BuildingSpec {
        units_per_foot: 12.0,
        levels: serde_json::from_value(json!([{"name": "1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}]))
            .unwrap_or_else(|e| panic!("{e}")),
        ..Default::default()
    };
    let wall = |x: f64| Rated {
        handle: cadaddy_doc::Handle(0x2A),
        level: "1".into(),
        hull: vec![Vec2::new(x, 0.0), Vec2::new(x + 6.0, 0.0), Vec2::new(x + 6.0, 300.0), Vec2::new(x, 300.0)],
        top: 120.0,
        wall_type: "W2".into(),
        rating: "2 HR".into(),
    };
    let mut run = super::super::printcond::run("E-BDA", "1", "E-101", vec![[0.0, 100.0], [400.0, 100.0]], 1.0, 9.5);
    run.bottoms_ft = vec![9.5];
    let k = KeynoteRun {
        run,
        sheet: "E-101".into(),
        number: "3".into(),
        text: "NOTE".into(),
        route: String::new(),
        pull_tape: true,
        rating: Some(super::super::keynotes::Rating { hours: 2.0, floors: false, walls: true }),
    };
    let mut out = Vec::new();
    keynote_penetrations(&sp, &[wall(200.0), wall(397.0)], &k, 12.0, &mut out);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!((out[0]["kind"].as_str(), out[0]["rating"].as_str(), out[0]["note_rating"].as_str()), (Some("wall"), Some("2 HR"), Some("2-hour")));
    assert!(out[0]["firestop"].as_str().is_some_and(|f| f.contains("1\" raceway in a 2 HR wall")), "{}", out[0]);
    // A wall under the conduit (its top below it) isn't passed through.
    let mut low = wall(200.0);
    low.top = 100.0;
    let mut none = Vec::new();
    keynote_penetrations(&sp, &[low], &k, 12.0, &mut none);
    assert!(none.is_empty(), "{none:?}");
    // A stub up from under the lowest level's slab passes no floor/ceiling assembly.
    let mut up = KeynoteRun { run: super::super::printcond::run("E-BDA", "1", "E-101", vec![[0.0, 0.0]], 1.0, -1.5), ..k };
    up.run.top_ft = Some(1.5);
    let mut slab = Vec::new();
    keynote_penetrations(&sp, &[], &up, 12.0, &mut slab);
    assert!(slab.is_empty(), "{slab:?}");
}

/// Q6249: a room-wide keynote's words name rooms by their names, and guest rooms by the
/// rooms typical units were fitted into; no words is every room.
#[test]
fn a_room_wide_keynote_names_its_rooms() {
    let words: Vec<String> = ["GUESTROOM", "LIBRARY"].iter().map(|w| (*w).to_string()).collect();
    let units: BTreeSet<String> = ["201".to_string()].into_iter().collect();
    let guest = vec!["GUEST".to_string()];
    assert!(room_in_scope(&words, "105", "LIBRARY / READING", &units, &guest));
    assert!(room_in_scope(&words, "201", "STUDIO K", &units, &guest), "a typical unit's room is a guest room");
    assert!(!room_in_scope(&words, "202", "STUDIO K", &units, &guest), "no unit fitted there, its name no word's");
    assert!(!room_in_scope(&words, "110", "STORAGE", &units, &guest));
    assert!(!room_in_scope(&words, "", "", &units, &guest), "a device in no room is not in one named");
    assert!(room_in_scope(&[], "110", "STORAGE", &units, &guest), "no words: every room");
}
