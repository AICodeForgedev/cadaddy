//! The 3D views under forced GPU limits (`ui.gpu`): no MSAA and a tiny texture and memory budget
//! still draw the shaded view (smaller, scaled up) as the GPU draws it unforced; a tight budget
//! holds every render target and drops the shadow pass; forcing the CPU draws both the shaded
//! view and Walk without the GPU, Walk as its panel shows it (one storey) and only when
//! something changed; a GPU error moves the 3D views to the CPU and says so.

use cadaddy_doc::{Common, Drawing, EntityKind, Line, Mesh, MeshFace, MeshKind, Space};
use cadaddy_engine::Session;
use cadaddy_geom::Vec3;
use cadaddy_ui_egui::{CadApp, Services};
use egui::vec2;
use egui_kittest::Harness;
use serde_json::json;

/// Three faces of a 4 m box (millimetres) in the afternoon sun.
fn drawing() -> Drawing {
    let mut d = Drawing::new_metric();
    d.sun.on = true;
    d.sun.minutes = 14 * 60;
    let v = |x: f64, y: f64, z: f64| Vec3::new(x * 1000.0, y * 1000.0, z * 1000.0);
    let quad = |q: [Vec3; 4]| Mesh { vertices: q.to_vec(), faces: vec![MeshFace { v: vec![0, 1, 2, 3], hidden: 0 }], kind: MeshKind::Polyface };
    for q in [
        [v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 4.0, 0.0), v(0.0, 4.0, 0.0)],
        [v(0.0, 4.0, 0.0), v(4.0, 4.0, 0.0), v(4.0, 4.0, 3.0), v(0.0, 4.0, 3.0)],
        [v(0.0, 0.0, 0.0), v(0.0, 4.0, 0.0), v(0.0, 4.0, 3.0), v(0.0, 0.0, 3.0)],
    ] {
        d.add(&Space::Model, Common::default(), EntityKind::Mesh(quad(q))).unwrap();
    }
    d
}

fn app(gpu: bool) -> (CadApp, Option<egui_wgpu::RenderState>) {
    app_on(gpu, false)
}

/// With `features`: the device asks for what the app's does (`gpu::wanted_features`:
/// timestamp queries, the adapter's own format features), as the app makes it.
fn app_on(gpu: bool, features: bool) -> (CadApp, Option<egui_wgpu::RenderState>) {
    let mut s = Session::empty();
    s.open_drawing(drawing(), "Room", None);
    let mut app = CadApp::new(s, Services::default());
    let mut setup = egui_kittest::wgpu::default_wgpu_setup();
    if let (true, egui_wgpu::WgpuSetup::CreateNew(c)) = (features, &mut setup) {
        let base = std::sync::Arc::clone(&c.device_descriptor);
        c.device_descriptor = std::sync::Arc::new(move |a| {
            let mut d = base(a);
            d.required_features |= cadaddy_ui_egui::gpu::wanted_features(a);
            d
        });
    }
    let rs = gpu.then(|| egui_kittest::wgpu::create_render_state(setup, egui_wgpu::RendererOptions::default()));
    if let Some(rs) = &rs {
        app.set_wgpu(rs, None);
    }
    app.session.execute("vscurrent", &json!({"style": "realistic"})).unwrap();
    app.session.execute("view.dir", &json!({"dir": [-1, -1.5, 1], "fit": true})).unwrap();
    (app, rs)
}

fn harness(app: CadApp, rs: Option<egui_wgpu::RenderState>) -> Harness<'static, CadApp> {
    let b = Harness::builder().with_size(vec2(1000.0, 700.0));
    let b = match rs {
        Some(rs) => b.renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(rs)),
        None => b,
    };
    b.build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    )
}

/// Frames until the model is built and drawn.
fn settle(h: &mut Harness<'static, CadApp>) {
    for _ in 0..400 {
        h.run_steps(1);
        let st = h.state().canvas.shade.stats;
        if st.building.is_none() && st.tris_total > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(3);
}

/// The canvas's part of a frame averaged down to 32 × 32 cells, each its mean red, green and
/// blue (0–1).
fn cells(h: &Harness<'static, CadApp>, img: &image::RgbaImage) -> Vec<[f64; 3]> {
    const N: u32 = 32;
    let ppp = h.ctx.pixels_per_point();
    let r = h.state().canvas.rect.expect("the canvas was drawn");
    let (x0, y0) = ((r.left() * ppp).round().max(0.0) as u32, (r.top() * ppp).round().max(0.0) as u32);
    let (x1, y1) = (((r.right() * ppp).round() as u32).min(img.width()), ((r.bottom() * ppp).round() as u32).min(img.height()));
    assert!(x1 > x0 + N && y1 > y0 + N, "a canvas of some size: {r:?}");
    let mut out = vec![[0.0; 3]; (N * N) as usize];
    for (i, c) in out.iter_mut().enumerate() {
        let (cx, cy) = (i as u32 % N, i as u32 / N);
        let (ax, bx) = (x0 + (x1 - x0) * cx / N, x0 + (x1 - x0) * (cx + 1) / N);
        let (ay, by) = (y0 + (y1 - y0) * cy / N, y0 + (y1 - y0) * (cy + 1) / N);
        let mut n = 0.0;
        for y in ay..by {
            for x in ax..bx {
                let p = img.get_pixel(x, y).0;
                for (k, v) in c.iter_mut().enumerate() {
                    *v += f64::from(p[k]) / 255.0;
                }
                n += 1.0;
            }
        }
        c.iter_mut().for_each(|v| *v /= f64::max(n, 1.0));
    }
    out
}

/// The mean channel difference of two frames' cells (0: the same picture, 1: black against
/// white).
fn difference(a: &[[f64; 3]], b: &[[f64; 3]]) -> f64 {
    a.iter().zip(b).map(|(p, q)| (0..3).map(|k| (p[k] - q[k]).abs()).sum::<f64>()).sum::<f64>() / (3.0 * a.len().max(1) as f64)
}

/// The shaded view's frame as cells, with the limits `ui.gpu` forces (none: what the GPU has).
fn shaded_cells(limits: Option<serde_json::Value>) -> Vec<[f64; 3]> {
    let (mut app, rs) = app(true);
    if let Some(l) = limits {
        app.run("ui.gpu", l).unwrap();
    }
    let mut h = harness(app, rs);
    settle(&mut h);
    let img = h.render().expect("a frame");
    if let Ok(dir) = std::env::var("CDY_RENDER_DUMP") {
        static K: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        img.save(format!("{dir}/limits-{}.png", K.fetch_add(1, std::sync::atomic::Ordering::Relaxed))).unwrap();
    }
    cells(&h, &img)
}

/// The limits forced (no multisampling, 256 px textures) and the CPU draw the picture the GPU
/// draws unforced: the canvas's 32 × 32 cells within a 10% mean channel difference. The model
/// seen from below is further off than that.
#[test]
fn forced_limits_and_the_cpu_draw_what_the_gpu_draws() {
    let truth = shaded_cells(None);
    let limited = shaded_cells(Some(json!({"msaa": 1, "maxTexture": 256})));
    let cpu = shaded_cells(Some(json!({"cpu": true})));
    let (dl, dc) = (difference(&truth, &limited), difference(&truth, &cpu));
    // What a wrong picture scores: the model from below.
    let (mut app, rs) = app(true);
    app.session.execute("view.dir", &json!({"dir": [1, 1.5, -1], "fit": true})).unwrap();
    let mut h = harness(app, rs);
    settle(&mut h);
    let img = h.render().expect("a frame");
    let other = difference(&truth, &cells(&h, &img));
    eprintln!("difference from the unforced GPU frame: limits {dl:.4}, CPU {dc:.4}; another view {other:.4}");
    assert!(dl < 0.10, "the forced limits draw the same picture: {dl:.3}");
    assert!(dc < 0.10, "the CPU draws the same picture: {dc:.3}");
    assert!(other > 0.05 && other > 20.0 * dl.max(dc), "a wrong picture is much further off: {other:.3}");
}

#[test]
fn forced_limits_still_draw_the_shaded_view() {
    let (mut app, rs) = app(true);
    let caps = app.run("ui.gpu", json!({"msaa": 1, "maxTexture": 256, "budgetMb": 1})).unwrap();
    assert_eq!((caps["msaa"].clone(), caps["maxTexture"].clone(), caps["budgetMb"].clone()), (json!(1), json!(256), json!(1)), "{caps}");
    assert!(caps["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("256")));
    let mut h = harness(app, rs);
    settle(&mut h);
    let (w, gh) = h.state().canvas.shade.gpu_size().expect("drawn on the GPU");
    assert!(w <= 256 && gh <= 256, "within the forced texture size: {w}x{gh}");
    let st = h.state().canvas.shade.stats;
    assert!(st.target_bytes <= 1024 * 1024, "every render target within the 1 MB budget: {} bytes at {w}x{gh}", st.target_bytes);
    assert_eq!(st.shadow_px, 0, "no room for shadow maps");
    // Back to what the GPU has: the full size again.
    h.state_mut().run("ui.gpu", json!({"reset": true})).unwrap();
    h.run_steps(4);
    let (w2, _) = h.state().canvas.shade.gpu_size().unwrap();
    assert!(w2 > w, "{w2} > {w}");
}

#[test]
fn forcing_the_cpu_draws_both_3d_views_without_the_gpu() {
    let (mut app, rs) = app(true);
    app.run("ui.gpu", json!({"cpu": true})).unwrap();
    let mut h = harness(app, rs);
    settle(&mut h);
    assert!(h.state().canvas.shade.gpu_size().is_none(), "not on the GPU");
    // Walk: the 2D plan walked, drawn by the CPU.
    let mut d = Drawing::new_imperial();
    for (a, b) in [((0.0, 0.0), (240.0, 0.0)), ((240.0, 0.0), (240.0, 240.0)), ((240.0, 240.0), (0.0, 240.0)), ((0.0, 240.0), (0.0, 0.0))] {
        let c = Common { layer: "A-WALL".into(), ..Common::default() };
        d.add(&Space::Model, c, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).unwrap();
    }
    h.state_mut().session.open_drawing(d, "Plan", None);
    h.state_mut().run("ui.walk", serde_json::Value::Null).unwrap();
    h.run_steps(4);
    assert!(h.state().walk.as_ref().is_some_and(|w| w.on_cpu()), "Walk drawn by the CPU");
}

/// What the walker sees at a point (feet) in the CPU's last Walk frame.
fn seen_at(h: &Harness<'static, CadApp>, p: [f64; 3]) -> [u8; 4] {
    let w = h.state().walk.as_ref().expect("Walk is open");
    let img = w.cpu_image().expect("a CPU frame");
    let [iw, ih] = img.size;
    if let Ok(dir) = std::env::var("CDY_RENDER_DUMP") {
        let rgba: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
        image::RgbaImage::from_raw(iw as u32, ih as u32, rgba).unwrap().save(format!("{dir}/walk-{}.png", w.cpu_frames())).unwrap();
    }
    let m = w.walker.view_proj(iw as f64 / ih as f64);
    let r = |i: usize| m.0[i][0] * p[0] + m.0[i][1] * p[1] + m.0[i][2] * p[2] + m.0[i][3];
    let (x, y, cw) = (r(0), r(1), r(3));
    assert!(cw > 0.0 && (x / cw).abs() < 0.95 && (y / cw).abs() < 0.95, "{p:?} is in view");
    let (px, py) = (((x / cw + 1.0) * 0.5 * iw as f64) as usize, ((1.0 - y / cw) * 0.5 * ih as f64) as usize);
    img.pixels[py * iw + px].to_array()
}

/// Walk on the CPU draws the scene as its panel shows it: two storeys stacked on one plan (a
/// rules file beside the drawing), the upper storey's wall seen above the lower's, gone with
/// "one storey at a time" (sky there, the lower wall still drawn). A walker standing still
/// draws no new frames: the last picture stands until the walker, the scene or the cut moves.
#[test]
fn the_cpu_walk_draws_the_view_as_shown_and_only_when_it_changes() {
    let dir = std::env::temp_dir().join(format!("cdy-gpufallback-walk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Level 2 is drawn to the right of level 1 and moved over it by the base points.
    std::fs::write(
        dir.join("plan.walk.json"),
        r#"{"levels":[{"name":"L1","elevation_ft":0,"height_ft":10,"region":[-2000,-100,1990,1000],"base":[0,0]},
                      {"name":"L2","elevation_ft":10,"height_ft":10,"region":[2000,-100,6000,1000],"base":[4000,0]}],
            "layers":[{"layer":"A-WALL","kind":"wall"}]}"#,
    )
    .unwrap();
    let (mut app, rs) = app(true);
    app.run("ui.gpu", json!({"cpu": true})).unwrap();
    let mut d = Drawing::new_imperial();
    for (a, b) in [((-1200.0, 240.0), (1200.0, 240.0)), ((2800.0, 240.0), (5200.0, 240.0))] {
        let c = Common { layer: "A-WALL".into(), ..Common::default() };
        d.add(&Space::Model, c, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).unwrap();
    }
    app.session.open_drawing(d, "Plan", Some(dir.join("plan.dwg").to_string_lossy().into_owned()));
    app.run("ui.walk", serde_json::Value::Null).unwrap();
    let mut h = harness(app, rs);
    h.run_steps(2);
    {
        let w = h.state_mut().walk.as_mut().expect("Walk is open");
        assert_eq!(w.building.scene.levels.len(), 2, "two storeys: {}", w.building.rules_from);
        // Standing 20 ft from the walls, looking at them.
        w.walker.fly = true;
        w.walker.level = 0;
        w.walker.eye = cadaddy_walk3d::V3 { x: 0.0, y: 0.0, z: 5.5 };
        w.walker.yaw = std::f64::consts::FRAC_PI_2;
        w.walker.pitch = 0.0;
    }
    h.run_steps(2);
    assert!(h.state().walk.as_ref().is_some_and(|w| w.on_cpu()), "Walk drawn by the CPU");
    let sky = cadaddy_ui_egui::walk::cpu::sky();
    let (lower, upper) = ([0.0, 20.0, 3.0], [0.0, 20.0, 15.0]);
    assert_ne!(seen_at(&h, lower), sky, "the lower wall");
    assert_ne!(seen_at(&h, upper), sky, "the upper storey's wall above it");
    // Standing still: no new CPU frames.
    let frames = h.state().walk.as_ref().map(|w| w.cpu_frames()).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().walk.as_ref().map(|w| w.cpu_frames()), Some(frames), "two frames, nothing changed: the last picture stands");
    // One storey at a time: the upper wall is gone from the CPU's frame.
    h.state_mut().walk.as_mut().unwrap().only_level = true;
    h.run_steps(1);
    assert_eq!(h.state().walk.as_ref().map(|w| w.cpu_frames()), Some(frames + 1), "the scene changed: one frame");
    assert_eq!(seen_at(&h, upper), sky, "one storey: sky where the upper wall was");
    assert_ne!(seen_at(&h, lower), sky, "the walker's storey stays");
    h.run_steps(2);
    assert_eq!(h.state().walk.as_ref().map(|w| w.cpu_frames()), Some(frames + 1));
    // Looking around draws again; every storey back.
    h.state_mut().walk.as_mut().unwrap().walker.look(0.01, 0.0);
    h.run_steps(1);
    assert_eq!(h.state().walk.as_ref().map(|w| w.cpu_frames()), Some(frames + 2), "the walker turned: one frame");
    h.state_mut().walk.as_mut().unwrap().only_level = false;
    h.run_steps(1);
    assert_ne!(seen_at(&h, upper), sky, "every storey again");
    let ms = h.state().walk.as_ref().map(|w| (w.cpu_ms, w.cpu_scale)).unwrap();
    eprintln!("CPU walk frame: {:.1} ms at scale {}", ms.0, ms.1);
    std::fs::remove_dir_all(&dir).ok();
}

/// A tight memory budget holds every render target the shaded view makes (colour and depth,
/// the resolved image, the pre-pass depth and the shadow maps) and drops the shadow pass; a
/// software adapter draws smaller shadow maps, and none on a tight budget either.
#[test]
fn a_tight_budget_holds_every_render_target_and_drops_the_shadows() {
    let (app, rs) = app(true);
    let mut h = harness(app, rs);
    settle(&mut h);
    let full = h.state().canvas.shade.stats;
    let caps = h.state().gpu_caps.clone();
    assert!(full.shadow_px > 0 && full.target_bytes as u64 <= caps.budget_bytes(), "{} {}", full.shadow_px, full.target_bytes);
    let passes = full.scene_passes;
    let step = |h: &mut Harness<'static, CadApp>, f: &dyn Fn(&mut cadaddy_ui_egui::gpucaps::GpuCaps)| {
        f(&mut h.state_mut().gpu_caps);
        h.run_steps(3);
        h.state().canvas.shade.stats
    };
    h.state_mut().run("ui.gpu", json!({"budgetMb": 4})).unwrap();
    let st = step(&mut h, &|_| {});
    assert!(st.target_bytes <= 4 * 1024 * 1024, "within 4 MB: {} bytes", st.target_bytes);
    assert!(st.gpu_bytes >= st.target_bytes, "the targets are part of the GPU bytes");
    assert_eq!(st.shadow_px, 0, "no shadow maps");
    assert_eq!(st.scene_passes, passes - 1, "no shadow pass: {} then {}", passes, st.scene_passes);
    // A software adapter: the shadow maps shrink within its 64 MB, and go on a tight budget.
    let st = step(&mut h, &|c| {
        c.software = true;
        c.budget_mb = 64;
    });
    assert_eq!(st.shadow_px, 1024);
    assert!(st.target_bytes <= 64 * 1024 * 1024 && st.scene_passes == passes, "{} bytes, {} passes", st.target_bytes, st.scene_passes);
    let st = step(&mut h, &|c| c.budget_mb = 4);
    assert!(st.shadow_px == 0 && st.target_bytes <= 4 * 1024 * 1024 && st.scene_passes == passes - 1);
}

#[test]
fn a_gpu_error_moves_the_3d_views_to_the_cpu() {
    let (mut app, _rs) = app(false);
    // Without a GPU the CPU draws from the start.
    assert!(app.gpu_caps.cpu);
    app.gpu_caps.cpu = false;
    app.gpu_faults.error("out of memory".into());
    let ctx = egui::Context::default();
    app.gpu_fault_tick(&ctx);
    assert!(app.gpu_caps.cpu);
    assert!(app.gpu_caps.notes.iter().any(|n| n.contains("GPU error")), "{:?}", app.gpu_caps.notes);
    let r = app.run("ui.gpu", json!({})).unwrap();
    assert_eq!(r["cpu"], json!(true));
}

/// While the 3D camera moves (an orbit here, a look around in Walk) the GPU draws a smaller
/// picture, shown scaled up; once the view has been still for the settle time it is drawn once
/// at full resolution. The scale is forced (`ui.gpu {dynamicScale}`) so the test doesn't hang on
/// the machine's speed; the measured one follows the same path. With DYNRESMODE off, or a
/// screenshot waiting, a moving view stays at full resolution.
#[test]
fn a_moving_3d_view_is_drawn_smaller_and_sharp_once_still() {
    let (mut app, rs) = app_on(true, true);
    // The samples the adapter's kind starts at (2× on integrated graphics) draw.
    let msaa = app.gpu_caps.msaa;
    app.run("ui.gpu", json!({"dynamicScale": 0.5})).unwrap();
    let mut h = harness(app, rs);
    settle(&mut h);
    let still = |h: &mut Harness<'static, CadApp>| {
        std::thread::sleep(std::time::Duration::from_millis(250));
        h.run_steps(2);
    };
    still(&mut h);
    let (fw, fh) = h.state().canvas.shade.gpu_size().expect("drawn on the GPU");
    let tris_still = h.state().canvas.shade.stats.tris_drawn;
    assert_eq!(h.state().canvas.shade.stats.scale, Some(1.0), "at rest: full resolution");
    assert_eq!(h.state().canvas.shade.stats.msaa, msaa, "drawn with the adapter's samples");
    assert!(h.state().gpu_notice.is_none(), "no GPU error");
    let mut az = 0.0;
    let mut orbit = |h: &mut Harness<'static, CadApp>| {
        az += 7.0;
        h.state_mut().session.execute("vpoint", &json!({"azimuth": az, "elevation": 30.0})).unwrap();
        h.run_steps(1);
    };
    orbit(&mut h);
    orbit(&mut h);
    let (mw, mh) = h.state().canvas.shade.gpu_size().unwrap();
    assert_eq!((mw, mh), (fw.div_ceil(2), fh.div_ceil(2)), "orbiting: half each way (full {fw}x{fh})");
    assert_eq!(h.state().canvas.shade.stats.scale, Some(0.5));
    // Fewer pixels, the same things: levels of detail are chosen at full resolution.
    let tris_moving = h.state().canvas.shade.stats.tris_drawn;
    let img = h.render().expect("a frame");
    let moving = cells(&h, &img);
    still(&mut h);
    assert_eq!(h.state().canvas.shade.gpu_size(), Some((fw, fh)), "still again: sharp");
    // The smaller picture, scaled up, is the sharp one's picture.
    let img = h.render().expect("a frame");
    let d = difference(&moving, &cells(&h, &img));
    assert!(d < 0.10, "the smaller picture shows the same view: {d:.3}");
    assert!(tris_still > 0 && tris_moving == h.state().canvas.shade.stats.tris_drawn, "{tris_still} {tris_moving}");
    // Off: a moving view is drawn at full resolution.
    h.state_mut().session.execute("setvar", &json!({"name": "DYNRESMODE", "value": 0})).unwrap();
    h.run_steps(1);
    orbit(&mut h);
    orbit(&mut h);
    assert_eq!(h.state().canvas.shade.gpu_size(), Some((fw, fh)), "DYNRESMODE off");
    h.state_mut().session.execute("setvar", &json!({"name": "DYNRESMODE", "value": 1})).unwrap();
    still(&mut h);
    // Walk: walking or looking around draws smaller, a still walker sharp.
    let mut d = Drawing::new_imperial();
    for (a, b) in [((0.0, 0.0), (240.0, 0.0)), ((240.0, 0.0), (240.0, 240.0)), ((240.0, 240.0), (0.0, 240.0)), ((0.0, 240.0), (0.0, 0.0))] {
        let c = Common { layer: "A-WALL".into(), ..Common::default() };
        d.add(&Space::Model, c, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })).unwrap();
    }
    h.state_mut().session.open_drawing(d, "Plan", None);
    h.state_mut().run("ui.walk", serde_json::Value::Null).unwrap();
    h.run_steps(3);
    still(&mut h);
    assert!(h.state().walk.as_ref().is_some_and(|w| !w.on_cpu()), "Walk on the GPU");
    let scale = |h: &Harness<'static, CadApp>| h.state().walk.as_ref().map(|w| w.scale);
    assert_eq!(scale(&h), Some(1.0), "a still walker: full resolution");
    for _ in 0..2 {
        if let Some(w) = h.state_mut().walk.as_mut() {
            w.walker.look(0.05, 0.0);
        }
        h.run_steps(1);
    }
    assert_eq!(scale(&h), Some(0.5), "looking around: half");
    still(&mut h);
    assert_eq!(scale(&h), Some(1.0), "still again: sharp");
    assert!(h.state().gpu_notice.is_none() && !h.state().gpu_caps.cpu, "no GPU error");
    let r = cadaddy_ui_egui::control::inspect(h.state(), &h.ctx);
    let d3 = &r["perf"]["dynamicResolution3d"];
    assert_eq!((d3["on"].clone(), d3["forced"].clone(), d3["shown"].clone()), (json!(true), json!(0.5), json!(1.0)), "{d3}");
}
