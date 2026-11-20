//! Point clouds: POINTCLOUDATTACH places a scan file (LAS, PTS, XYZ) in the drawing as a
//! reference under everything else; POINTCLOUDCLIP sets or removes its clipping box;
//! POINTCLOUDCOLORMAP colours it by the scan's colours, intensity, elevation or the object's
//! colour; POINTCLOUD.INFO reports its points and the octree's level-of-detail counts. The
//! points are read through the renderer's cloud cache (the host installs the reader).

use cadaddy_doc::pointcloud::{ColorMode, PointCloud};
use cadaddy_doc::{Entity, EntityKind};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::{CommandSpec, bad, has_doc, point_param, str_param, targets};
use crate::{Result, Session};

/// Reads a point cloud file's bytes (`io`'s reader, installed by the host).
pub type CloudReader = fn(&[u8], &str) -> std::result::Result<cadaddy_doc::pointcloud::Cloud, String>;

static READER: std::sync::OnceLock<CloudReader> = std::sync::OnceLock::new();

/// Install the point cloud file reader (once).
pub fn set_reader(f: CloudReader) {
    let _ = READER.set(f);
}

/// Largest scan file read.
const MAX_FILE_BYTES: u64 = 2 << 30;

/// The renderer's loader: the file read and sorted into the octree, or why it can't be (the
/// cause and what to do: a missing file, one over 2 GB, compressed LAZ, a format this build
/// doesn't read, no points).
fn load(path: &str) -> std::result::Result<std::sync::Arc<cadaddy_doc::pointcloud::Cloud>, String> {
    let reader = READER.get().ok_or_else(|| format!("{path}: point cloud files can't be read in this build"))?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let size = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(format!("{path}: no such file; check the path (a relative path is read from the current folder)"));
            }
            Err(e) => return Err(format!("{path}: can't be read ({e})")),
        };
        if size > MAX_FILE_BYTES {
            return Err(format!(
                "{path}: the file is {:.1} GB, over the 2 GB a scan may be; split the scan into parts or thin it, and attach each part under 2 GB",
                size as f64 / f64::from(1u32 << 30)
            ));
        }
        let bytes = crate::readfile::read(path).map_err(|e| format!("{path}: can't be read ({e})"))?;
        let cloud = reader(&bytes, path).map_err(|e| format!("{path}: {e}"))?;
        if cloud.points.is_empty() {
            return Err(format!("{path}: the file holds no points; check it is the scan's export (LAS, PTS or XYZ)"));
        }
        Ok(std::sync::Arc::new(cloud.build()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (reader, MAX_FILE_BYTES);
        Err(format!("{path}: point cloud files can't be read in the browser; open the drawing in the desktop app"))
    }
}

/// What the result of an attach or info says about a file read in part: the points it holds,
/// whether it was cut and why.
fn read_note(cloud: &cadaddy_doc::pointcloud::Cloud) -> Value {
    let (read, in_file) = (cloud.points.len() as u64, cloud.points_in_file());
    let mut out = json!({ "pointsInFile": in_file, "truncated": cloud.truncated() });
    if cloud.truncated() {
        let max = cadaddy_doc::pointcloud::MAX_POINTS;
        out["note"] = json!(if read >= max {
            format!("only the first {read} of {in_file} points were read ({max} is the most one file gives); split the scan to see all of it")
        } else {
            format!("the file holds {read} of the {in_file} points its header lists (cut short); export the scan again")
        });
    }
    out
}

pub fn specs() -> Vec<CommandSpec> {
    cadaddy_render::clouds::set_cloud_loader(load);
    // Walk shows clouds through the same cache.
    cadaddy_walk3d::set_cloud_source(|path| cadaddy_render::clouds::cloud(path).ok());
    vec![
        CommandSpec::new("pointcloudattach", "Attach Point Cloud", attach)
            .menu(&["Insert", "Point Cloud..."])
            .alias(&["pcattach"])
            .params("{path: .las | .pts | .xyz, at?: [x,y,z] (default 0,0,0), scale?: 1, rotation?: degrees, name?} → {handle, points (read), pointsInFile, truncated (fewer read than the file holds; then a note), bounds}")
            .enabled(has_doc),
        CommandSpec::new("pointcloudclip", "Clip Point Cloud", clip)
            .params("{handle?, box?: [[x,y,z],[x,y,z]] in drawing coordinates | off?: true}")
            .enabled(has_doc),
        CommandSpec::new("pointcloudcolormap", "Point Cloud Color Map", colormap)
            .params("{handle?, mode: rgb|intensity|elevation|single}")
            .enabled(has_doc),
        CommandSpec::new("pointcloud.info", "Point Cloud Information", info)
            .params("{handle?, budget?: points (default 200000)} → {points (read), pointsInFile, truncated, shown (after the clip), levels: [nodes per octree level], lod: points drawn for the budget}")
            .noundo()
            .enabled(has_doc),
    ]
}

fn vec3(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    let f = |i: usize| a.get(i).and_then(Value::as_f64).filter(|x| x.is_finite());
    Some(Vec3::new(f(0)?, f(1)?, f(2).unwrap_or(0.0)))
}

fn attach(s: &mut Session, p: &Value) -> Result<Value> {
    let path =
        str_param(p, "path").map(str::trim).filter(|x| !x.is_empty()).ok_or_else(|| bad("pointcloudattach", "`path` is required"))?.to_string();
    cadaddy_render::clouds::forget_cloud(&path);
    let cloud = cadaddy_render::clouds::cloud(&path).map_err(|e| bad("pointcloudattach", e))?;
    let at = p.get("at").and_then(vec3).or_else(|| point_param(p, "at").map(|q| q.to3(0.0))).unwrap_or(Vec3::ZERO);
    let scale = p.get("scale").and_then(Value::as_f64).filter(|v| v.is_finite() && *v != 0.0).unwrap_or(1.0);
    let rotation = p.get("rotation").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0).to_radians();
    let name = str_param(p, "name")
        .map(str::to_string)
        .unwrap_or_else(|| std::path::Path::new(&path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let pc = PointCloud {
        path,
        name,
        insert: at,
        scale,
        rotation,
        clip: None,
        color_mode: ColorMode::Rgb,
        bounds: cloud.bounds(),
        count: cloud.points.len() as u64,
    };
    let common = s.current_common();
    let space = s.space();
    let d = s.doc_mut()?;
    let h = d.new_handle();
    let mut e = Entity::new(h, EntityKind::PointCloud(Box::new(pc.clone())));
    e.common = common;
    // A reference under the model: drawn first.
    d.space_mut(&space).ok_or_else(|| bad("pointcloudattach", "no current space"))?.push_front(e);
    let mut out = json!({ "handle": h.hex(), "points": pc.count, "bounds": [[pc.bounds[0].x, pc.bounds[0].y, pc.bounds[0].z], [pc.bounds[1].x, pc.bounds[1].y, pc.bounds[1].z]] });
    if let (Some(o), Value::Object(note)) = (out.as_object_mut(), read_note(&cloud)) {
        o.extend(note);
    }
    Ok(out)
}

/// The point clouds among `targets`.
fn clouds(s: &Session, p: &Value, cmd: &str) -> Result<Vec<cadaddy_doc::Handle>> {
    let d = s.doc()?;
    let hs: Vec<_> = targets(s, p)?.into_iter().filter(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::PointCloud(_)))).collect();
    if hs.is_empty() {
        return Err(bad(cmd, "select a point cloud (`handle`)"));
    }
    Ok(hs)
}

fn clip(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = clouds(s, p, "pointcloudclip")?;
    let off = p.get("off").and_then(Value::as_bool).unwrap_or(false);
    let corners = match (off, p.get("box").and_then(Value::as_array)) {
        (true, _) => None,
        (false, Some(b)) => match (b.first().and_then(vec3), b.get(1).and_then(vec3)) {
            (Some(a), Some(c)) => Some((a, c)),
            _ => return Err(bad("pointcloudclip", "`box` is two corners [[x,y,z],[x,y,z]]")),
        },
        (false, None) => return Err(bad("pointcloudclip", "`box` or `off: true` is required")),
    };
    let d = s.doc_mut()?;
    for h in &hs {
        d.modify_entity(*h, |e| {
            if let EntityKind::PointCloud(pc) = &mut e.kind {
                pc.clip = corners.map(|(a, c)| {
                    // The box in the cloud's own coordinates: all 8 corners of the drawing box
                    // (its rotation turns the box), and the box round them.
                    let own: Vec<Vec3> = [a.x, c.x]
                        .iter()
                        .flat_map(|x| [a.y, c.y].map(|y| (*x, y)))
                        .flat_map(|(x, y)| [a.z, c.z].map(|z| pc.unplace(Vec3::new(x, y, z))))
                        .collect();
                    let lo = own.iter().fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |m, p| Vec3::new(m.x.min(p.x), m.y.min(p.y), m.z.min(p.z)));
                    let hi = own.iter().fold(Vec3::new(f64::MIN, f64::MIN, f64::MIN), |m, p| Vec3::new(m.x.max(p.x), m.y.max(p.y), m.z.max(p.z)));
                    [lo, hi]
                });
            }
        })?;
    }
    Ok(json!({ "clipped": hs.len(), "off": off }))
}

fn colormap(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = clouds(s, p, "pointcloudcolormap")?;
    let mode = match str_param(p, "mode").unwrap_or_default().to_ascii_lowercase().as_str() {
        "rgb" | "true" | "scan" => ColorMode::Rgb,
        "intensity" => ColorMode::Intensity,
        "elevation" => ColorMode::Elevation,
        "single" | "object" => ColorMode::Single,
        other => return Err(bad("pointcloudcolormap", format!("unknown mode `{other}` (rgb, intensity, elevation or single)"))),
    };
    let d = s.doc_mut()?;
    for h in &hs {
        d.modify_entity(*h, |e| {
            if let EntityKind::PointCloud(pc) = &mut e.kind {
                pc.color_mode = mode;
            }
        })?;
    }
    Ok(json!({ "changed": hs.len() }))
}

fn info(s: &mut Session, p: &Value) -> Result<Value> {
    let h = *clouds(s, p, "pointcloud.info")?.first().ok_or_else(|| bad("pointcloud.info", "no point cloud"))?;
    let Some(EntityKind::PointCloud(pc)) = s.doc()?.entity(h).map(|e| e.kind.clone()) else { return Err(bad("pointcloud.info", "no point cloud")) };
    let cloud = cadaddy_render::clouds::cloud(&pc.path).map_err(|e| bad("pointcloud.info", e))?;
    let budget = p.get("budget").and_then(Value::as_u64).map_or(cadaddy_render::clouds::DRAW_BUDGET, |b| b.clamp(1, 50_000_000) as usize);
    let shown = (0..cloud.points.len()).filter_map(|i| cloud.point(i)).filter(|q| pc.shows(*q)).count();
    let mut out = json!({
        "path": pc.path,
        "points": cloud.points.len(),
        "shown": shown,
        "colors": !cloud.colors.is_empty(),
        "intensity": !cloud.intensity.is_empty(),
        "levels": cloud.level_sizes(),
        "lod": cloud.lod(budget, None).len(),
    });
    if let (Some(o), Value::Object(note)) = (out.as_object_mut(), read_note(&cloud)) {
        o.extend(note);
    }
    Ok(out)
}
