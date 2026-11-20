//! Headless walk-mode renderer: derive a drawing's 3D (as CADaddy's View ▸ Walk does) and render
//! one frame to a PNG, for checks and documentation. Walk mode itself lives in CADaddy.
//!
//! `cadaddy-walk FILE --shot OUT.png [--cam x,y,z,yaw°,pitch°] [--size WxH] [--level N] [--cut]`
//! `cadaddy-walk FILE --tour NAME --frames DIR [--fps N] [--mp4 OUT.mp4] [--size WxH] [--cut]`
//! FILE is a drawing (its `.walk.json` beside it, or a building file listing it) or a building
//! file (`.walk.json`) itself. `--tour` renders a camera tour saved in the drawing (`tour.*`) as
//! numbered PNG frames, and with `--mp4` encodes them with ffmpeg when it is installed. With
//! `--4d FROM:TO` the drawing's 4D schedule plays along the tour (dates evenly from FROM to TO,
//! work not started hidden, or pale with `--ghost`).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

use cadaddy_ui_egui::walk::{Building, export, frame_for, gpu};
use cadaddy_walk3d::{V3, Walker};
use egui_wgpu::wgpu;
use std::path::PathBuf;

struct Args {
    file: PathBuf,
    shot: PathBuf,
    tour: Option<String>,
    fourd: Option<(i32, i32, bool)>,
    fps: f64,
    mp4: Option<PathBuf>,
    cam: Option<[f64; 5]>,
    size: (u32, u32),
    level: usize,
    cut: bool,
}

fn args() -> Result<Args, String> {
    let (mut file, mut shot, mut cam, mut size, mut level, mut cut) = (None, None, None, (1600, 900), 0, false);
    let (mut tour, mut fps, mut mp4) = (None, 30.0, None);
    let (mut fourd, mut ghost) = (None, false);
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--shot" | "--frames" => shot = Some(PathBuf::from(val()?)),
            "--tour" => tour = Some(val()?),
            "--fps" => fps = val()?.parse().map_err(|_| "--fps N")?,
            "--mp4" => mp4 = Some(PathBuf::from(val()?)),
            "--level" => level = val()?.parse().map_err(|_| "--level N")?,
            "--cut" => cut = true,
            "--ghost" => ghost = true,
            "--4d" => {
                let v = val()?;
                let (a, b) = v.split_once(':').ok_or("--4d FROM:TO (dates)")?;
                let day = |s: &str| cadaddy_walk3d::fourd::day(s).ok_or(format!("--4d: `{s}` is not a date"));
                fourd = Some((day(a)?, day(b)?));
            }
            "--size" => {
                let v = val()?;
                let (w, h) = v.split_once('x').ok_or("--size WxH")?;
                size = (w.parse().map_err(|_| "--size WxH")?, h.parse().map_err(|_| "--size WxH")?);
            }
            "--cam" => {
                let v: Vec<f64> = val()?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                let [x, y, z, yaw, pitch] = v.as_slice() else { return Err("--cam x,y,z,yaw,pitch (feet, degrees)".into()) };
                cam = Some([*x, *y, *z, *yaw, *pitch]);
            }
            _ if !arg.starts_with("--") => file = Some(PathBuf::from(arg)),
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    let usage = "usage: cadaddy-walk FILE --shot OUT.png [--cam x,y,z,yaw,pitch] [--size WxH] [--level N] [--cut]\n       cadaddy-walk FILE --tour NAME --frames DIR [--fps N] [--mp4 OUT.mp4] [--size WxH] [--cut] [--4d FROM:TO [--ghost]]";
    if size.0 == 0 || size.1 == 0 || size.0 > export::MAX_SIDE || size.1 > export::MAX_SIDE {
        return Err(format!("--size: each side 1 to {}", export::MAX_SIDE));
    }
    let fourd = fourd.map(|(a, b)| (a, b, ghost));
    Ok(Args { file: file.ok_or(usage)?, shot: shot.ok_or(usage)?, tour, fourd, fps, mp4, cam, size, level, cut })
}

/// The drawing readers (what CADaddy installs at startup), so floor sheets can be read.
fn install_io() {
    cadaddy_engine::cmd::file::set_io(cadaddy_engine::cmd::file::IoHooks {
        read: |b, name| cadaddy_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadaddy_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
        read_pdf: None,
        read_dwf: None,
        write_dwfx: None,
    });
}

fn run(a: &Args) -> Result<(), String> {
    install_io();
    let b = Building::load_file(&a.file)?;
    for p in &b.problems {
        eprintln!("cadaddy-walk: empty floor: {p}");
    }
    let mut w = Walker::spawn(&b.scene, a.level);
    if let Some([x, y, z, yaw, pitch]) = a.cam {
        w.eye = V3 { x, y, z };
        w.yaw = yaw.to_radians();
        w.pitch = pitch.to_radians();
    }
    let instance = wgpu::Instance::default();
    // CADaddy's adapter rule (a discrete GPU before an integrated one, `CADADDY_GPU` to choose),
    // not the first adapter listed: on a laptop that is the integrated GPU.
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = cadaddy_ui_egui::adapterpick::pick(&adapters, None, &cadaddy_ui_egui::adapterpick::Preference::from_env())
        .map_err(|e| format!("no GPU adapter: {e}"))?;
    for line in cadaddy_ui_egui::adapterpick::last().map(|c| c.log_lines()).unwrap_or_default() {
        eprintln!("{line}");
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).map_err(|e| format!("GPU device: {e}"))?;
    let mut g = gpu::Gpu::new(&device, cadaddy_ui_egui::gpucaps::MSAA_WANTED);
    let light = b.light.as_ref().map(|l| l.light(&b.scene));
    g.upload(&device, &queue, &b.scene, light.as_ref());
    if let Some(tour) = &a.tour {
        let e = match a.fourd {
            Some(span) => export::export_frames_4d(&b, tour, a.fps, &a.shot, span, |w, scene, fresh| {
                if fresh {
                    let light = b.light.as_ref().map(|l| l.light(scene));
                    g.upload(&device, &queue, scene, light.as_ref());
                }
                g.render(&device, &queue, a.size, &frame_for(scene, w, a.size, a.cut));
                g.read_rgba(&device, &queue)
            })?,
            None => export::export_frames(&b, tour, a.fps, &a.shot, |w| {
                g.render(&device, &queue, a.size, &frame_for(&b.scene, w, a.size, a.cut));
                g.read_rgba(&device, &queue)
            })?,
        };
        println!(
            "{}: tour {tour}: {} frames of {}x{} at {} fps ({:.1} s) -> {}",
            a.file.display(),
            e.frames,
            e.width,
            e.height,
            e.fps,
            e.duration,
            e.dir.display()
        );
        if let Some(out) = &a.mp4 {
            if export::encode_mp4(&e, out)? {
                println!("-> {}", out.display());
            } else {
                println!("ffmpeg isn't installed; to make the video run:\n  {}", export::ffmpeg_command(&e, out));
            }
        }
        return Ok(());
    }
    g.render(&device, &queue, a.size, &frame_for(&b.scene, &w, a.size, a.cut));
    let (width, height, rgba) = g.read_rgba(&device, &queue)?;
    let img = image::RgbaImage::from_raw(width, height, rgba).ok_or("bad image size")?;
    img.save(&a.shot).map_err(|e| format!("{}: {e}", a.shot.display()))?;
    let s = &b.scene;
    println!(
        "{}: rules {}; {} levels, {} wall faces ({} closed into solid walls), {} doors, {} windows, {} cased openings, {} devices, {} unplaced -> {}",
        a.file.display(),
        b.rules_from,
        s.levels.len(),
        s.walls.len(),
        s.solid_walls,
        s.doors,
        s.windows,
        s.cased,
        s.devices.len(),
        s.unplaced,
        a.shot.display()
    );
    Ok(())
}

fn main() {
    if let Err(e) = args().and_then(|a| run(&a)) {
        eprintln!("cadaddy-walk: {e}");
        std::process::exit(1);
    }
}
