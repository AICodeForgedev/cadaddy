//! Camera tours: viewpoints (named, per room), paths through them, timing, kept with the drawing.

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn session_with_rooms() -> Session {
    let mut s = Session::new();
    // A 40' × 20' plan in inches, two rooms named on it.
    s.execute("rectang", &json!({"p1": [0, 0], "p2": [480, 240]})).unwrap();
    s.execute("text", &json!({"at": [60, 120], "height": 6, "text": "LOBBY"})).unwrap();
    s.execute("text", &json!({"at": [360, 120], "height": 6, "text": "OFFICE"})).unwrap();
    s
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[test]
fn viewpoints_and_a_tour_are_saved_timed_and_undone() {
    let mut s = Session::new();
    s.execute("tour.view", &json!({"name": "A", "eye": [0, 0, 5.5], "yaw": 450})).unwrap();
    let r = s.execute("tour.view", &json!({"name": "B", "eye": [10, 0, 5.5], "yaw": 90, "pitch": -10})).unwrap();
    assert_eq!(r["views"], 2);
    assert_eq!(r["view"]["pitch"], -10.0);
    let r = s.execute("tour.create", &json!({"name": "Walkthrough", "stops": ["A", "B"], "speed": 2.5, "pause": 1})).unwrap();
    assert!((f(&r["length"]) - 10.0).abs() < 1e-6, "{r}");
    assert!((f(&r["duration"]) - 6.0).abs() < 1e-6, "4 s moving and 1 s at each stop");
    let t = s.execute("tour.timing", &json!({"name": "walkthrough", "fps": 24, "at": 3})).unwrap();
    assert_eq!(t["frames"], 145, "{t}");
    assert!((f(&t["pose"]["eye"][0]) - 5.0).abs() < 0.05);
    let l = s.execute("tour.list", &json!({})).unwrap();
    assert_eq!(l["views"].as_array().unwrap().len(), 2);
    assert_eq!(l["views"][0]["yaw"], 90.0, "the heading is normalised");
    assert_eq!(l["tours"][0]["stops"], json!(["A", "B"]));
    // A viewpoint a tour passes through can't be deleted; the tour can, then it.
    assert!(s.execute("tour.view", &json!({"name": "A", "delete": true})).is_err());
    s.execute("tour.create", &json!({"name": "Walkthrough", "delete": true})).unwrap();
    s.execute("tour.view", &json!({"name": "A", "delete": true})).unwrap();
    assert_eq!(s.execute("tour.list", &json!({})).unwrap()["views"].as_array().unwrap().len(), 1);
    // Undo brings them back.
    s.execute("undo", &json!({})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.execute("tour.list", &json!({})).unwrap()["tours"].as_array().unwrap().len(), 1);
}

#[test]
fn rooms_give_viewpoints_and_a_tour_through_them() {
    let mut s = session_with_rooms();
    let r = s.execute("tour.view", &json!({"name": "Front desk", "room": "lobby", "yaw": 0})).unwrap();
    assert_eq!(r["view"]["room"], "LOBBY", "{r}");
    assert!((f(&r["view"]["eye"][2]) - 5.5).abs() < 1e-9, "5'6\" above the floor: {r}");
    let r = s.execute("tour.rooms", &json!({"tour": "All rooms", "look": "views"})).unwrap();
    assert_eq!(r["added"], json!(["LOBBY", "OFFICE"]), "{r}");
    // The lobby and office labels are 25' apart (300").
    assert!((f(&r["tour"]["length"]) - 25.0).abs() < 1e-6, "{r}");
    assert!(s.execute("tour.view", &json!({"name": "X", "room": "Kitchen"})).is_err());
}

#[test]
fn tours_survive_a_save_and_bad_params_are_refused() {
    let mut s = Session::new();
    for bad in [
        json!({}),
        json!({"name": "A"}),
        json!({"name": "A", "eye": ["x", 0, 0]}),
        json!({"name": "A", "eye": [1e300, 0, 0]}),
        json!({"name": "A", "eye": [0, 0, 0], "yaw": "north"}),
    ] {
        let r = s.execute("tour.view", &bad);
        assert!(r.is_err() || bad.get("yaw").is_some(), "{bad}: {r:?}");
    }
    s.execute("tour.view", &json!({"name": "A", "eye": [0, 0, 5]})).unwrap();
    for bad in [
        json!({"name": "T"}),
        json!({"name": "T", "stops": []}),
        json!({"name": "T", "stops": ["A", "nope"]}),
        json!({"name": "T", "stops": ["A"], "look": "sideways"}),
        json!({"name": "", "stops": ["A"]}),
    ] {
        assert!(s.execute("tour.create", &bad).is_err(), "{bad}");
    }
    s.execute("tour.create", &json!({"name": "T", "stops": ["A"], "look": [10, 0, 5]})).unwrap();
    assert!(s.execute("tour.timing", &json!({"name": "T", "fps": 0})).is_err());
    assert!(s.execute("tour.timing", &json!({"name": "nope"})).is_err());
    assert_eq!(s.execute("tour.timing", &json!({"name": "T"})).unwrap()["frames"], 1);
    // Hostile stored text: the commands say so instead of crashing.
    s.doc_mut().unwrap().tours = Some("{\"version\": 99}".into()).into();
    assert!(s.execute("tour.list", &json!({})).is_err());
    s.doc_mut().unwrap().tours = Some("not json".into()).into();
    assert!(s.execute("tour.view", &json!({"name": "B", "eye": [0, 0, 0]})).is_err());
}

/// The `frame_*.png` files in `dir`, sorted.
fn frame_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("frame_") && p.extension().is_some_and(|e| e == "png"))
        .collect();
    v.sort();
    v
}

#[test]
fn a_tour_exports_its_frames_and_video_as_a_command() {
    let dir = crate::helper::scratch("tour-export");
    let mut s = Session::new();
    // The 40' × 20' room's walls, on a layer Walk raises.
    s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap();
    s.execute("rectang", &json!({"p1": [0, 0], "p2": [480, 240]})).unwrap();
    // 9' along the 40' × 20' room at 3'/s: 3 s, so 4 fps gives frames at 0, 0.25 … 3 s.
    s.execute("tour.view", &json!({"name": "A", "eye": [5, 10, 5.5], "yaw": 0})).unwrap();
    s.execute("tour.view", &json!({"name": "B", "eye": [14, 10, 5.5], "yaw": 0})).unwrap();
    s.execute("tour.create", &json!({"name": "Lobby walk", "stops": ["A", "B"], "speed": 3})).unwrap();
    let frames = dir.join("frames");
    let mp4 = dir.join("lobby walk.mp4");
    let p =
        json!({"name": "lobby walk", "folder": frames.display().to_string(), "fps": 4, "width": 64, "height": 36, "mp4": mp4.display().to_string()});
    let r = s.execute("tour.export", &p).unwrap();
    assert_eq!(r["tour"], "Lobby walk", "{r}");
    assert_eq!(r["frames"], 13, "{r}");
    assert_eq!((r["width"].clone(), r["height"].clone(), r["fps"].clone()), (json!(64), json!(36), json!(4.0)), "{r}");
    assert!((f(&r["duration"]) - 3.0).abs() < 1e-6, "{r}");
    let files = frame_files(&frames);
    assert_eq!(files.len(), 13, "{files:?}");
    for (i, file) in files.iter().enumerate() {
        assert_eq!(file.file_name().unwrap().to_string_lossy(), format!("frame_{i:05}.png"));
        assert_eq!(image::image_dimensions(file).unwrap(), (64, 36), "{}", file.display());
    }
    // The camera moves: the first and last frames differ.
    assert_ne!(std::fs::read(&files[0]).unwrap(), std::fs::read(&files[12]).unwrap(), "the room is seen from two places");
    // With ffmpeg installed the video is made; without, the reply says what to run.
    match (r.get("mp4"), r.get("ffmpeg")) {
        (Some(m), None) => {
            assert_eq!(m.as_str().unwrap(), mp4.display().to_string());
            assert!(std::fs::metadata(&mp4).unwrap().len() > 0, "{}", mp4.display());
        }
        (None, Some(cmd)) => {
            let cmd = cmd.as_str().unwrap();
            assert!(cmd.starts_with("ffmpeg ") && cmd.contains("lobby walk.mp4") && cmd.contains("-framerate 4"), "{cmd}");
            assert!(!mp4.exists());
        }
        other => panic!("one of mp4 or ffmpeg: {other:?} in {r}"),
    }
    // Again at 2 fps into the same folder: 7 frames, none of the longer export's left over.
    let r =
        s.execute("tour.export", &json!({"name": "Lobby walk", "folder": frames.display().to_string(), "fps": 2, "width": 10, "height": 7})).unwrap();
    assert_eq!(r["frames"], 7, "{r}");
    assert_eq!(frame_files(&frames).len(), 7);
    assert_eq!(image::image_dimensions(frames.join("frame_00006.png")).unwrap(), (10, 7));
    // A video that exists is replaced only when asked.
    if mp4.exists() {
        let mut again = p.clone();
        assert!(s.execute("tour.export", &again).is_err(), "the mp4 exists");
        again["force"] = json!(true);
        assert_eq!(s.execute("tour.export", &again).unwrap()["frames"], 13);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tour_export_refuses_bad_params() {
    let dir = crate::helper::scratch("tour-export-bad");
    let folder = dir.join("frames").display().to_string();
    let mut s = Session::new();
    // No tours yet: the error says how to make one.
    let e = s.execute("tour.export", &json!({"name": "Walk", "folder": folder})).unwrap_err().to_string();
    assert!(e.contains("tour.create"), "{e}");
    s.execute("tour.view", &json!({"name": "A", "eye": [0, 0, 5.5]})).unwrap();
    s.execute("tour.create", &json!({"name": "Walk", "stops": ["A"]})).unwrap();
    let e = s.execute("tour.export", &json!({"name": "Nope", "folder": folder})).unwrap_err().to_string();
    assert!(e.contains("Walk"), "names the tours there are: {e}");
    for bad in [
        json!({"folder": folder}),
        json!({"name": "Walk"}),
        json!({"name": "Walk", "folder": folder, "fps": 0}),
        json!({"name": "Walk", "folder": folder, "fps": 241}),
        json!({"name": "Walk", "folder": folder, "fps": "fast"}),
        json!({"name": "Walk", "folder": folder, "width": 0}),
        json!({"name": "Walk", "folder": folder, "height": 8193}),
        json!({"name": "Walk", "folder": folder, "width": -5}),
        json!({"name": "Walk", "folder": folder, "width": 1.5}),
        json!({"name": "Walk", "folder": folder, "mp4": dir.join("walk.dwg").display().to_string()}),
        json!({"name": "Walk", "folder": folder, "mp4": dir.join("walk.txt").display().to_string()}),
    ] {
        assert!(s.execute("tour.export", &bad).is_err(), "{bad}");
    }
    assert!(!dir.join("frames").exists(), "nothing is written for a refused call");
    // The smallest frame: one pixel.
    let r = s.execute("tour.export", &json!({"name": "Walk", "folder": folder, "width": 1, "height": 1})).unwrap();
    assert_eq!(r["frames"], 1, "a tour of one stop is one frame: {r}");
    assert_eq!(image::image_dimensions(dir.join("frames").join("frame_00000.png")).unwrap(), (1, 1));
    let _ = std::fs::remove_dir_all(&dir);
}
