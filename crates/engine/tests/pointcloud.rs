//! Point clouds in the drawing: attached under the model from a LAS file, its octree's
//! level-of-detail counts, clipping, colour maps, snapping to its points, drawn by the renderer,
//! and kept through DXF.

use cadaddy_engine::Session;
use cadaddy_engine::doc::pointcloud::{Cloud, ColorMode};
use cadaddy_engine::doc::{EntityKind, Space};
use cadaddy_engine::geom::Vec2;
use serde_json::json;

fn hooks() {
    cadaddy_engine::cmd::pointcloud::set_reader(cadaddy_io::pointcloud_io::read);
}

/// A 100 × 100 grid of points 1 apart at z = (x + y) / 10, coloured by x.
fn scan(dir: &std::path::Path) -> String {
    let mut c = Cloud::default();
    for i in 0..100 {
        for j in 0..100 {
            c.points.push([i as f32, j as f32, (i + j) as f32 / 10.0]);
            c.colors.push([(i * 2) as u8, 0, 0]);
            c.intensity.push((j * 600) as u16);
        }
    }
    let p = dir.join("site.las");
    std::fs::write(&p, cadaddy_io::pointcloud_io::write_las(&c)).unwrap();
    p.to_string_lossy().into_owned()
}

fn folder(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("cadaddy-pc-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn attached_counted_clipped_coloured_and_snapped() {
    hooks();
    let dir = folder("attach");
    let path = scan(&dir);
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let r = s.execute("pointcloudattach", &json!({ "path": path, "at": [1000, 0, 0], "scale": 2 })).unwrap();
    assert_eq!(r["points"], 10_000);
    let h = r["handle"].as_str().unwrap().to_string();
    let d = s.doc().unwrap();
    assert!(matches!(d.model.iter().next().map(|e| &e.kind), Some(EntityKind::PointCloud(_))), "under the model: drawn first");
    let ext = d.extents(&Space::Model);
    assert!(ext.max.x >= 1000.0 + 99.0 * 2.0 - 0.01, "{ext:?}");

    // The octree's level-of-detail counts.
    let info = s.execute("pointcloud.info", &json!({ "handle": h, "budget": 1000 })).unwrap();
    let levels: Vec<u64> = info["levels"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert_eq!(levels.first(), Some(&1));
    assert_eq!(levels.last(), Some(&10_000));
    let lod = info["lod"].as_u64().unwrap();
    assert!((500..=2000).contains(&lod), "{lod}");
    assert!(info["colors"] == true && info["intensity"] == true);

    // Clipping to a box in drawing coordinates: x 1000..1040 (cloud 0..20), all y and z.
    s.execute("pointcloudclip", &json!({ "handle": h, "box": [[1000, -1, -10], [1040, 1000, 100]] })).unwrap();
    let shown = s.execute("pointcloud.info", &json!({ "handle": h })).unwrap()["shown"].as_u64().unwrap();
    assert_eq!(shown, 21 * 100);
    s.execute("pointcloudclip", &json!({ "handle": h, "off": true })).unwrap();
    assert_eq!(s.execute("pointcloud.info", &json!({ "handle": h })).unwrap()["shown"], 10_000);

    s.execute("pointcloudcolormap", &json!({ "handle": h, "mode": "elevation" })).unwrap();
    let EntityKind::PointCloud(pc) = &s.doc().unwrap().model.iter().next().unwrap().kind else { panic!() };
    assert_eq!(pc.color_mode, ColorMode::Elevation);
    assert!(s.execute("pointcloudcolormap", &json!({ "handle": h, "mode": "plaid" })).is_err());

    // Node snap onto a point of the cloud: cloud (10, 20) is drawing (1020, 40).
    let hit =
        cadaddy_engine::snap::osnap(s.doc().unwrap(), &Space::Model, Vec2::new(1020.3, 40.2), 1.0, cadaddy_engine::snap::mode::NOD, None, false)
            .unwrap();
    assert!((hit.point - Vec2::new(1020.0, 40.0)).len() < 1e-6, "{:?}", hit.point);

    // The renderer draws its points (about the budget).
    let list = cadaddy_render::build(s.doc().unwrap(), &Space::Model, &cadaddy_render::Options::default());
    let points = list.prims.iter().filter(|p| matches!(p.kind, cadaddy_render::Kind::Point)).count();
    assert!(points >= 10_000, "{points} points drawn");

    // Bad attaches.
    assert!(s.execute("pointcloudattach", &json!({ "path": dir.join("missing.las").to_string_lossy() })).is_err());
    assert!(s.execute("pointcloud.info", &json!({ "handle": "1" })).is_err());
    // One undo per command.
    s.execute("undo", &json!({})).unwrap();
    let EntityKind::PointCloud(pc) = &s.doc().unwrap().model.iter().next().unwrap().kind else { panic!() };
    assert_eq!(pc.color_mode, ColorMode::Rgb);
}

#[test]
fn a_point_cloud_is_kept_through_dxf() {
    hooks();
    let dir = folder("dxf");
    let path = scan(&dir);
    let mut s = Session::new();
    let r = s.execute("pointcloudattach", &json!({ "path": path, "at": [5, 6, 7], "rotation": 30 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    s.execute("pointcloudclip", &json!({ "handle": h, "box": [[0, 0, 0], [50, 50, 50]] })).unwrap();
    let before = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::PointCloud(pc) = &e.kind { Some(pc.clone()) } else { None }).unwrap();
    let bytes = cadaddy_io::write(s.doc().unwrap(), "x.dxf").unwrap();
    let back = cadaddy_io::read(&bytes, "x.dxf").unwrap();
    let after =
        back.model.iter().find_map(|e| if let EntityKind::PointCloud(pc) = &e.kind { Some(pc.clone()) } else { None }).expect("the point cloud");
    assert_eq!(after.path, before.path);
    assert!(after.clip.is_some());
    assert!((after.rotation - before.rotation).abs() < 1e-12 && after.insert == before.insert && after.count == 10_000);
}

/// A LAS 1.2 file of point format 0 (20-byte records) at `offset` with `scale`, its header
/// claiming `claimed` points.
fn las_at(offset: [f64; 3], scale: f64, ints: &[[i32; 3]], claimed: u32) -> Vec<u8> {
    let mut h = vec![0u8; 227];
    h[..4].copy_from_slice(b"LASF");
    h[24] = 1;
    h[25] = 2;
    h[94..96].copy_from_slice(&227u16.to_le_bytes());
    h[96..100].copy_from_slice(&227u32.to_le_bytes());
    h[105..107].copy_from_slice(&20u16.to_le_bytes());
    h[107..111].copy_from_slice(&claimed.to_le_bytes());
    for at in [131usize, 139, 147] {
        h[at..at + 8].copy_from_slice(&scale.to_le_bytes());
    }
    for (k, at) in [155usize, 163, 171].iter().enumerate() {
        h[*at..*at + 8].copy_from_slice(&offset[k].to_le_bytes());
    }
    for p in ints {
        for v in p {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&[0u8; 8]);
    }
    h
}

/// Survey precision: a scan at state-plane-sized coordinates (offset 2 000 000, 600 000, 300;
/// millimetre scale) snaps to its points within a millimetre.
#[test]
fn a_georeferenced_scan_keeps_survey_precision() {
    hooks();
    let dir = folder("geo");
    let (offset, scale) = ([2_000_000.0, 600_000.0, 300.0], 0.001);
    // 20 × 20 points 2.5 m apart, each a few millimetres off the grid.
    let ints: Vec<[i32; 3]> = (0..20).flat_map(|i| (0..20).map(move |j| [i * 2507, j * 2503, (i + j) * 101 + 1])).collect();
    let truth: Vec<[f64; 3]> = ints.iter().map(|p| [0, 1, 2].map(|k| offset[k] + f64::from(p[k]) * scale)).collect();
    let path = dir.join("geo.las");
    std::fs::write(&path, las_at(offset, scale, &ints, 400)).unwrap();
    let mut s = Session::new();
    let r = s.execute("pointcloudattach", &json!({ "path": path.to_string_lossy() })).unwrap();
    assert_eq!(r["points"], 400);
    let lo: Vec<f64> = r["bounds"][0].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!((lo[0] - 2_000_000.0).abs() < 1e-3 && (lo[1] - 600_000.0).abs() < 1e-3 && (lo[2] - 300.001).abs() < 1e-3, "{lo:?}");
    // Every point read back within a millimetre.
    let cloud = cadaddy_render::clouds::cloud(&path.to_string_lossy()).unwrap();
    let mut back: Vec<[f64; 3]> = (0..cloud.points.len()).map(|i| cloud.point(i).unwrap()).map(|p| [p.x, p.y, p.z]).collect();
    back.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut want = truth.clone();
    want.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for (a, b) in back.iter().zip(&want) {
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-3), "{a:?} vs {b:?}");
    }
    // A Node snap lands on the true point.
    for t in [truth[0], truth[57], truth[399]] {
        let hit = cadaddy_engine::snap::osnap(
            s.doc().unwrap(),
            &Space::Model,
            Vec2::new(t[0] + 0.3, t[1] - 0.2),
            1.0,
            cadaddy_engine::snap::mode::NOD,
            None,
            false,
        )
        .unwrap();
        assert!((hit.point - Vec2::new(t[0], t[1])).len() < 1e-3, "{:?} vs {t:?}", hit.point);
    }
}

/// The shaded 3D view's scene and Walk's hold the cloud's points at their placed 3D
/// coordinates, inside the clip, in the colour mode, and no more than the level of detail's.
#[test]
fn the_cloud_shows_in_the_shaded_3d_and_walk_scenes() {
    hooks();
    let dir = folder("scene3d");
    let path = scan(&dir);
    let mut s = Session::new();
    let r = s.execute("pointcloudattach", &json!({ "path": path, "at": [1000, 0, 5], "scale": 2 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    // Clipped to cloud x 0..20 (drawing 1000..1040): 21 × 100 points.
    s.execute("pointcloudclip", &json!({ "handle": h, "box": [[1000, -1, -10], [1040, 1000, 100]] })).unwrap();
    s.execute("pointcloudcolormap", &json!({ "handle": h, "mode": "elevation" })).unwrap();
    let key = |x: f64, y: f64, z: f64| [(x * 1000.0).round() as i64, (y * 1000.0).round() as i64, (z * 1000.0).round() as i64];
    // Cloud (i, j, (i + j) / 10) placed: (1000 + 2i, 2j, 5 + 2 (i + j) / 10).
    let mut want: Vec<[i64; 3]> = (0..=20)
        .flat_map(|i| (0..100).map(move |j| (f64::from(i), f64::from(j))))
        .map(|(i, j)| key(1000.0 + 2.0 * i, 2.0 * j, 5.0 + 0.2 * (i + j)))
        .collect();
    want.sort_unstable();

    let scene = cadaddy_render::shade::scene(s.doc().unwrap(), &Space::Model, 1.0, cadaddy_engine::doc::color::Rgb(0, 0, 0));
    let dots: Vec<_> = scene.lines.iter().filter(|l| l.a == l.b).collect();
    let mut got: Vec<[i64; 3]> = dots.iter().map(|l| key(l.a.x, l.a.y, l.a.z)).collect();
    got.sort_unstable();
    assert_eq!(got, want, "the clipped cloud's 2100 points at their 3D places");
    // By elevation: the lowest point blue, the highest kept point (20, 99) not.
    let colour_at = |x: f64, y: f64| dots.iter().find(|l| (l.a.x - x).abs() < 1e-6 && (l.a.y - y).abs() < 1e-6).map(|l| l.color).unwrap();
    assert_eq!(colour_at(1000.0, 0.0).2, 255);
    assert_eq!(colour_at(1040.0, 198.0).2, 0);

    // Walk: the level's plan at sheet (1000, 0), 2 units a foot, its floor at 10': cloud point
    // (i, j, z) at (i, j, 10 + (5 + 2 z) / 2) feet.
    let rules = cadaddy_walk3d::Rules::from_json(
        r#"{"units_per_foot":2,"levels":[{"name":"L1","elevation_ft":10,"height_ft":40,"base":[1000,0]}],"layers":[]}"#,
    )
    .unwrap();
    let walk = cadaddy_walk3d::derive(s.doc().unwrap(), &rules);
    let mut got: Vec<[i64; 3]> = walk.points.iter().map(|v| key(f64::from(v.p[0]), f64::from(v.p[1]), f64::from(v.p[2]))).collect();
    got.sort_unstable();
    let mut want: Vec<[i64; 3]> = (0..=20)
        .flat_map(|i| (0..100).map(move |j| (f64::from(i), f64::from(j))))
        .map(|(i, j)| key(i, j, 10.0 + (5.0 + 0.2 * (i + j)) / 2.0))
        .collect();
    want.sort_unstable();
    assert_eq!(got.len(), 2100);
    for (a, b) in got.iter().zip(&want) {
        assert!((0..3).all(|k| (a[k] - b[k]).abs() <= 1), "{a:?} vs {b:?}");
    }

    // A cloud over the draw budget: the 3D scene holds the level of detail's points, not all.
    let mut big = Cloud::default();
    for i in 0..700 {
        for j in 0..700 {
            big.points.push([i as f32, j as f32, 0.0]);
        }
    }
    let big_path = dir.join("big.las");
    std::fs::write(&big_path, cadaddy_io::pointcloud_io::write_las(&big)).unwrap();
    let mut s = Session::new();
    s.execute("pointcloudattach", &json!({ "path": big_path.to_string_lossy() })).unwrap();
    let scene = cadaddy_render::shade::scene(s.doc().unwrap(), &Space::Model, 1.0, cadaddy_engine::doc::color::Rgb(0, 0, 0));
    let dots = scene.lines.iter().filter(|l| l.a == l.b).count();
    let lod = cadaddy_render::clouds::cloud(&big_path.to_string_lossy()).unwrap().lod(cadaddy_render::clouds::DRAW_BUDGET, None).len();
    assert_eq!(dots, lod);
    assert!(dots <= 2 * cadaddy_render::clouds::DRAW_BUDGET, "{dots} of 490000");
}

/// POINTCLOUDCLIP on a cloud turned 30°: the clip is the box round all 8 corners of the
/// drawing box in the cloud's own coordinates, so exactly the grid points inside it show.
#[test]
fn a_rotated_clip_holds_the_drawing_box() {
    hooks();
    let dir = folder("rotclip");
    let path = scan(&dir);
    let mut s = Session::new();
    let r = s.execute("pointcloudattach", &json!({ "path": path, "at": [5, 6, 0], "rotation": 30 })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();
    let (lo, hi) = ([20.3, 10.3, -10.0], [60.7, 50.7, 100.0]);
    s.execute("pointcloudclip", &json!({ "handle": h, "box": [lo, hi] })).unwrap();
    let shown = s.execute("pointcloud.info", &json!({ "handle": h })).unwrap()["shown"].as_u64().unwrap();
    // The drawing box's corners in the cloud's coordinates: turned back 30° about (5, 6).
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let own = |x: f64, y: f64| {
        let (dx, dy) = (x - 5.0, y - 6.0);
        (dx * cos + dy * sin, -dx * sin + dy * cos)
    };
    let count = |corners: &[(f64, f64)]| {
        let (x0, x1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
        let (y0, y1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), c| (a.min(c.1), b.max(c.1)));
        (0..100)
            .flat_map(|i| (0..100).map(move |j| (f64::from(i), f64::from(j))))
            .filter(|(x, y)| *x >= x0 && *x <= x1 && *y >= y0 && *y <= y1)
            .count() as u64
    };
    let expected = count(&[own(lo[0], lo[1]), own(hi[0], lo[1]), own(hi[0], hi[1]), own(lo[0], hi[1])]);
    assert_eq!(shown, expected);
    // Two opposite corners alone (the old clip) give a smaller box.
    assert!(count(&[own(lo[0], lo[1]), own(hi[0], hi[1])]) < expected);
}

/// Attach and info failures name the cause and the next step.
#[test]
fn attach_failures_say_why_and_what_to_do() {
    hooks();
    let dir = folder("fail");
    let mut s = Session::new();
    let mut err = |path: &std::path::Path| s.execute("pointcloudattach", &json!({ "path": path.to_string_lossy() })).unwrap_err().to_string();
    let missing = err(&dir.join("missing.las"));
    assert!(missing.contains("no such file") && missing.contains("check the path"), "{missing}");

    // Over 2 GB (a sparse file: no disk used).
    let big = dir.join("huge.las");
    std::fs::File::create(&big).unwrap().set_len((2u64 << 30) + 1).unwrap();
    let huge = err(&big);
    assert!(huge.contains("over the 2 GB") && huge.contains("split the scan"), "{huge}");
    std::fs::remove_file(&big).unwrap();

    // LAZ, by name and by its header's compression bit.
    let one = las_at([0.0; 3], 0.01, &[[1, 2, 3]], 1);
    std::fs::write(dir.join("scan.laz"), &one).unwrap();
    let laz = err(&dir.join("scan.laz"));
    assert!(laz.contains("LAZ") && laz.contains("decompress the file to LAS"), "{laz}");
    let mut flagged = one.clone();
    flagged[104] |= 0x80;
    std::fs::write(dir.join("packed.las"), &flagged).unwrap();
    let laz = err(&dir.join("packed.las"));
    assert!(laz.contains("LAZ") && laz.contains("decompress the file to LAS"), "{laz}");

    // A format this build doesn't read.
    std::fs::write(dir.join("scan.e57"), b"ASTM-E57").unwrap();
    let e57 = err(&dir.join("scan.e57"));
    assert!(e57.contains("`e57` point clouds can't be read") && e57.contains("export the scan as LAS"), "{e57}");

    // No points: a LAS with none, a text file with none.
    std::fs::write(dir.join("empty.las"), las_at([0.0; 3], 0.01, &[], 0)).unwrap();
    let empty = err(&dir.join("empty.las"));
    assert!(empty.contains("holds no points") && empty.contains("check it is the scan's export"), "{empty}");
    std::fs::write(dir.join("empty.xyz"), "# no points\n").unwrap();
    let empty = err(&dir.join("empty.xyz"));
    assert!(empty.contains("no points in the file") && empty.contains("x y z"), "{empty}");
    assert_eq!(s.doc().unwrap().model.iter().count(), 0, "nothing attached");

    // Info on a cloud whose file has gone.
    let path = dir.join("gone.las");
    std::fs::write(&path, &one).unwrap();
    let h = s.execute("pointcloudattach", &json!({ "path": path.to_string_lossy() })).unwrap()["handle"].as_str().unwrap().to_string();
    std::fs::remove_file(&path).unwrap();
    cadaddy_render::clouds::forget_cloud(&path.to_string_lossy());
    let gone = s.execute("pointcloud.info", &json!({ "handle": h })).unwrap_err().to_string();
    assert!(gone.contains("no such file") && gone.contains("check the path"), "{gone}");
}

/// A file cut short of what its header claims (here past the 50 M point limit) is reported:
/// `pointsInFile`, `truncated` and a note, from attach and info alike.
#[test]
fn a_cut_scan_is_reported() {
    hooks();
    let dir = folder("cut");
    let claimed = u32::try_from(cadaddy_io::pointcloud_io::MAX_POINTS + 5).unwrap();
    let ints: Vec<[i32; 3]> = (0..10).map(|i| [i * 100, 0, 0]).collect();
    let path = dir.join("cut.las");
    std::fs::write(&path, las_at([0.0; 3], 0.01, &ints, claimed)).unwrap();
    let mut s = Session::new();
    let r = s.execute("pointcloudattach", &json!({ "path": path.to_string_lossy() })).unwrap();
    assert_eq!(r["points"], 10);
    assert_eq!(r["pointsInFile"], 50_000_005);
    assert_eq!(r["truncated"], true);
    assert!(r["note"].as_str().unwrap().contains("holds 10 of the 50000005 points"), "{r}");
    let info = s.execute("pointcloud.info", &json!({ "handle": r["handle"] })).unwrap();
    assert_eq!((info["points"].as_u64(), info["pointsInFile"].as_u64(), info["truncated"].as_bool()), (Some(10), Some(50_000_005), Some(true)));

    // A whole file: not cut, no note.
    let whole = dir.join("whole.las");
    std::fs::write(&whole, las_at([0.0; 3], 0.01, &ints, 10)).unwrap();
    let r = s.execute("pointcloudattach", &json!({ "path": whole.to_string_lossy() })).unwrap();
    assert_eq!((r["points"].as_u64(), r["pointsInFile"].as_u64(), r["truncated"].as_bool()), (Some(10), Some(10), Some(false)));
    assert!(r.get("note").is_none());
}
