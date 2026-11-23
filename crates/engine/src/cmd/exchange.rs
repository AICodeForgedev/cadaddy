//! Moving drawings in and out: EXPORT (DXF, DWG, SVG, PNG or PDF), IMPORT (the objects of another
//! DXF/DWG file), PREVIEW (a picture of the plot) and PUBLISH (plot several sheets at once).
//! ATTACH, SHARE and 3DORBIT are registered so the tool bar and command line say they are not
//! available yet.
//!
//! Files go through the host's io hooks ([`super::file::io`]) like OPEN and SAVEAS, so the engine
//! stays I/O-agnostic; the JSON forms never open dialogs (the UI asks for files when these
//! commands come from a menu, the tool bar or the command line).

use std::collections::BTreeMap;
use std::sync::Arc;

use cadaddy_color::Rgb;
use cadaddy_doc::{Drawing, Entity, EntityKind, PageSetup, Space};
use cadaddy_geom::{Bounds2, Mat3, Vec2};
use cadaddy_render::paper::{self, Sheet};
use cadaddy_render::raster::{RasterOptions, View};
use serde_json::{Value, json};

use super::file::{base64_decode, base64_encode, io};
use super::*;
use crate::{EngineError, Result, Session};

/// Formats EXPORT writes (the io layer picks the writer from the extension).
pub const EXPORT_FORMATS: &[&str] =
    &["cdy", "dxf", "dwg", "svg", "png", "pdf", "eps", "wmf", "glb", "gltf", "obj", "stl", "ifc", "3mf", "dwfx", "dwf"];
/// Default and largest plot preview width, in pixels.
const PREVIEW_PX: u64 = 1200;
const MAX_PREVIEW_PX: u64 = 4096;
/// Most sheets one PUBLISH plots.
mod publish;

const MAX_SHEETS: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("pdfimport", "PDF Import", run_pdfimport)
            .menu(&["Insert", "PDF Import..."])
            .params("{path | data (base64) + name, page? (1-based, default 1), scale?: number (drawing units per sheet inch: 96 = 1/8 in = 1 ft in an inch drawing) | a scale note (1/8\" = 1'-0\") | auto (default: the sheet's own scale note, else 1), layers?: pdf|pen|object (pdf: the PDF's layers, else one per colour and line weight; object: PDF_Geometry, PDF_Solid Fills, PDF_Text), whiteFills?: bool (default false), text?: bool, join?: bool (join touching pieces, round loops to circles; default true), layout?: bool (a layout showing the sheet at the scale; default true), markups?: bool (annotations on PDF-MARKUP; default true), images?: bool (raster images as IMAGE objects; default true), fills?: each|merge (merge: fills under 0.06 in on the sheet (pattern dots and dashes, lettering painted as fills) as one hatch per layer and colour; default each), imageFolder?: folder for the image PNG files (default \"<drawing name> images\" next to the current drawing once it is saved, else a folder of the session's in the system temp folder that SAVE moves next to the drawing; never the PDF's folder), imagePrefix?: file name start (default \"<PDF name>-p<page>\"), newDrawing?: bool (open as a new drawing), at?: [x,y]} -> {entities, scale, scaleSource, sheet, pages, stats, notes, layers, imageFiles, imageFolder}")
            .interactive(|_| Ok(Box::new(PdfImportM::default()))),
        CommandSpec::new("import", "Import...", run_import)
            .menu(&["File", "Import..."])
            .alias(&["imp"])
            .params("{path | data: base64, name?: \"x.dwg\"} (DXF, DWG, OBJ, STL, glTF/GLB), at?: [x,y] (default 0,0), scale?: (default 1) → {imported, handles, layers, styles, blocks, materials}"),
        CommandSpec::new("stlout", "STL Out", run_stlout)
            .menu(&["File", "Export STL..."])
            .params("{handles?, path? (else returns base64 `data`)} → binary STL of the selected objects' surfaces (Z up, drawing units)")
            .noundo()
            .interactive(|_| Ok(Box::new(super::machines::SelectRun::new("stlout.pick", "STLOUT")))),
        CommandSpec::new("stlout.pick", "STL Out", run_stlout_picked).noundo(),
        CommandSpec::new("export", "Export...", |s, p| super::file::with_force(p, || run_export(s, p)))
            .menu(&["File", "Export..."])
            .alias(&["exp"])
            .params("{force?: bool (replace an existing file; otherwise refused for an agent; also write a DXF/DWG too big for CADaddy to reopen), path? (else returns base64 `data`), format?: cdy|dxf|dwg|svg|png|pdf|eps|wmf|glb|gltf|obj|stl|ifc|3mf (default: the path's extension)} → {format, bytes, path? | data} (OBJ writes its .mtl and textures beside it; IFC4: the WALLGEN building with storeys and room spaces; 3MF: solids and meshes)")
            .noundo(),
        CommandSpec::new("preview", "Plot Preview", run_preview)
            .menu(&["File", "Plot Preview"])
            .alias(&["pre"])
            .params("{layout?: current|\"Model\", paper?, landscape?, fit?, scale?, lineweights?: bool, plotTransparency?, width?: pixels (default 1200)} → {data: base64 PNG, width, height, layout, paper, resolution?}: the plot itself as an image (PLOT output png at `resolution` dpi), plot styles applied")
            .noundo(),
        CommandSpec::new("publish", "Batch Publish...", run_publish)
            .menu(&["File", "Batch Publish..."])
            .params("{force?: bool (replace existing files; otherwise they are refused), path?: \"NAME.pdf\" (writes NAME-<sheet>.pdf per sheet, or with `single` that one PDF; else returns base64 `data`), format?: \"pdf\" | \"dwfx\" | \"dwf\" (default from the path's extension, else pdf; DWFx/DWF: one file, one page per sheet named after its layout → {format, pages, sheets, path | data}), layouts?: [name | \"Model\"] (default: Model if it has objects, then every layout in tab order), sheets?: [{drawing?: path (default this drawing), layout, title?, page?: {paper?, landscape?, plotStyleTable?, fit?, scale?, lineweights?, plotTransparency?}}] | list?: a publish list file (PUBLISHLIST), single?: bool (one PDF, a bookmark per sheet)} → {sheets: [{layout, bytes, path? | data}]} | {path | data, pages}; or batch plot {folder: DIR (every .dwg/.dxf/.cdy in it), out?: DIR (default the folder), layouts?: [names], stamp?: bool} → {drawings: [{drawing, path, pages}], failed: [{drawing, error}]}: one PDF per drawing")
            .noundo(),
        publish::spec(),
        CommandSpec::new("pdfbook", "Sheet Books to PDF...", run_pdfbook)
            .menu(&["File", "Sheet Books to PDF..."])
            .alias(&["printpdf", "pdfb"])
            .params("{path?: \"DIR/NAME^NAME2.pdf\" (default: the drawing's file; a `^` splits the name into one book name per row of frames; else returns base64 `data` per book), names?: [book names], frameHeight?: mm (default 297), unit?: mm per drawing unit (default 1)} → {books: [{name, pages, bytes, path? | data}], skipped}: closed polylines of the frame height in model space are sheet frames; each row (same lower edge, bottom to top) is one PDF, its frames left to right one page each on the paper (ISO A-series, either orientation) they match")
            .noundo(),
        CommandSpec::new("attach", "Attach", run_attach)
            .params(
                "{path: an image (PNG, JPEG: as IMAGEATTACH) or a drawing (DWG, DXF: as XATTACH), …that command's other parameters (at, scale…)} → its reply. A PDF attaches as an underlay (PDFATTACH); a DWF/DWFx attaches as an underlay (DWFATTACH). DGN files need a reader CADaddy doesn't have",
            )
            .interactive(|_| Ok(Box::new(AttachM::default()))),
        CommandSpec::new("share", "Share", |_, _| {
            Err(EngineError::Other("SHARE needs an online sharing service, which CADaddy doesn't use; EXPORT or PUBLISH the drawing and send the file".into()))
        })
        .params("{} (refused: no online sharing service; EXPORT or PUBLISH and send the file)")
        .noundo(),
        CommandSpec::new("3dorbit", "Orbit", |_, _| Err(EngineError::Other("3DORBIT: hold Shift and drag with the middle mouse button to orbit, or click the ViewCube (View ▸ 3D Views for the preset views).".into())))
            .alias(&["3do", "orbit"])
            .params("{} (interactive only: Shift + middle-button drag, or the ViewCube)")
            .noundo(),
    ]
}

/// ATTACH: the reference its file's type calls for.
fn run_attach(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path").ok_or_else(|| bad("attach", "`path` is required"))?;
    let spec = attach_spec(path)?;
    (spec.run)(s, p)
}

/// The command that attaches `path`: IMAGEATTACH for an image, XATTACH for a drawing.
fn attach_spec(path: &str) -> Result<&'static CommandSpec> {
    let id = match extension(path).as_str() {
        "png" | "jpg" | "jpeg" => "imageattach",
        "cdy" | "dwg" | "dxf" => "xattach",
        "pdf" => "pdfattach",
        "dwf" | "dwfx" => "dwfattach",
        "dgn" => {
            return Err(bad("attach", "DGN underlays need a DGN reader, which CADaddy doesn't have; attach a PDF, DWF, image or drawing instead"));
        }
        other => {
            return Err(bad("attach", format!("files of type .{other} can't be attached; choose an image (PNG, JPEG) or a drawing (CDY, DWG, DXF)")));
        }
    };
    command_specs().iter().find(|c| c.id == id).ok_or_else(|| bad("attach", format!("{id} is missing")))
}

/// ATTACH typed: the file name, then the prompts of the command its type calls for (insertion
/// point, scale, rotation), as that command asks them.
#[derive(Default)]
struct AttachM {
    inner: Option<Box<dyn crate::Interactive>>,
}

impl crate::Interactive for AttachM {
    fn name(&self) -> &'static str {
        self.inner.as_ref().map(|m| m.name()).unwrap_or("ATTACH")
    }
    fn prompt(&self, s: &Session) -> crate::Prompt {
        match &self.inner {
            Some(m) => m.prompt(s),
            None => crate::Prompt::new("Enter name of file to attach", crate::Accept::TEXT),
        }
    }
    fn preview(&self, s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        self.inner.as_ref().map(|m| m.preview(s, cursor)).unwrap_or_default()
    }
    fn input(&mut self, s: &mut Session, i: crate::Input) -> Result<crate::Step> {
        use crate::{Input, Step};
        if let Some(m) = &mut self.inner {
            return m.input(s, i);
        }
        match i {
            Input::Cancel | Input::Enter => Ok(Step::Cancel),
            Input::Text(t) | Input::Keyword(t) => {
                let path = t.trim().trim_matches('"').to_string();
                if path.is_empty() {
                    return Ok(Step::Cancel);
                }
                let factory = match attach_spec(&path) {
                    Ok(spec) => spec.interactive,
                    Err(e) => {
                        s.echo(match e {
                            EngineError::BadParams { msg, .. } => msg,
                            other => other.to_string(),
                        });
                        return Ok(Step::Continue);
                    }
                };
                let Some(factory) = factory else { return Ok(Step::Cancel) };
                let mut m = factory(s)?;
                if m.begin(s)? != Step::Continue {
                    return Ok(Step::Cancel);
                }
                // Its first prompt is the file name: answer it with this one.
                let step = m.input(s, Input::Text(path))?;
                self.inner = Some(m);
                Ok(step)
            }
            _ => Ok(Step::Continue),
        }
    }
}

/// Typed PDFIMPORT (FILEDIA 0, or no file picker): the file, the page and the insertion point on
/// the command line (tester 0.7.7g: it returned to "Command:" and the path ran as a command).
#[derive(Default)]
struct PdfImportM {
    path: Option<String>,
    page: Option<u64>,
}

impl crate::Interactive for PdfImportM {
    fn name(&self) -> &'static str {
        "PDFIMPORT"
    }
    fn prompt(&self, _s: &Session) -> crate::Prompt {
        use crate::{Accept, Prompt};
        match (&self.path, self.page) {
            (None, _) => Prompt::new("Enter name of PDF file to import", Accept::TEXT),
            (Some(_), None) => Prompt::new("Enter page number", Accept::NUMBER).default("1"),
            (Some(_), Some(_)) => Prompt::new("Specify insertion point", Accept::POINT).default("0,0"),
        }
    }
    fn input(&mut self, s: &mut Session, i: crate::Input) -> Result<crate::Step> {
        use crate::{Input, Step};
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        let Some(path) = self.path.clone() else {
            let (Input::Text(t) | Input::Keyword(t)) = i else { return Ok(Step::Cancel) };
            let path = t.trim().trim_matches('"').to_string();
            if path.is_empty() {
                return Ok(Step::Cancel);
            }
            let Some(found) = cadaddy_geom::filename::find_file(&path) else {
                s.echo(format!("Can't find the file {path}"));
                return Ok(Step::Continue);
            };
            self.path = Some(found.to_string_lossy().into_owned());
            return Ok(Step::Continue);
        };
        let Some(page) = self.page else {
            let page = match i {
                Input::Enter => 1,
                Input::Text(t) | Input::Keyword(t) => match t.trim().parse::<u64>() {
                    Ok(n) if n >= 1 => n,
                    _ => {
                        s.echo("Requires a page number of 1 or more.".to_string());
                        return Ok(Step::Continue);
                    }
                },
                _ => return Ok(Step::Continue),
            };
            self.page = Some(page);
            return Ok(Step::Continue);
        };
        let at = match i {
            Input::Point(p) => p,
            Input::Enter => Vec2::ZERO,
            Input::Text(t) => match crate::prompt::parse_point(&t, Vec2::ZERO) {
                Some(p) => p,
                None => {
                    s.echo("Requires a point.".to_string());
                    return Ok(Step::Continue);
                }
            },
            _ => return Ok(Step::Continue),
        };
        run_pdfimport(s, &json!({"path": path, "page": page, "at": [at.x, at.y]}))?;
        Ok(Step::Done)
    }
}

fn extension(path: &str) -> String {
    std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Vets the `path` an output command (PLOT, EXPORT, PUBLISH…) is about to write: its extension must
/// be one of `exts` (the first is added when it has none) and it must not be the file of any open
/// drawing, whose bytes the output would replace. Returns the path to write.
pub(crate) fn output_path(s: &Session, cmd: &str, path: &str, exts: &[&str]) -> Result<String> {
    let want = exts.first().copied().unwrap_or("pdf");
    let got = extension(path);
    if got.is_empty() {
        return Ok(format!("{}.{want}", path.trim_end_matches('.')));
    }
    if !exts.contains(&got.as_str()) {
        return Err(bad(cmd, format!("`path` ends in .{got} but this writes a .{want} file: use a .{want} name (or change the output type)")));
    }
    if let Some(d) = s.docs.iter().find(|d| d.path.as_deref().is_some_and(|p| super::file::same_file(p, path))) {
        return Err(bad(cmd, format!("{path} is the open drawing {}: choose another file name so it isn't replaced", d.title)));
    }
    Ok(path.to_string())
}

/// A default output path that doesn't replace anything: `path` when nothing is there, else
/// `<name>-<tag>.<ext>`, then `<name>-<tag>-2.<ext>`, `-3`… Returns the path and whether it moved.
pub(crate) fn unused_path(path: &str, tag: &str) -> (String, bool) {
    if !std::path::Path::new(path).exists() {
        return (path.to_string(), false);
    }
    let pb = std::path::Path::new(path);
    let stem = pb.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = pb.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = pb.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let mut found = path.to_string();
    for n in 1..=1000 {
        let name = if n == 1 { format!("{stem}-{tag}.{ext}") } else { format!("{stem}-{tag}-{n}.{ext}") };
        found = dir.join(name).to_string_lossy().into_owned();
        if !std::path::Path::new(&found).exists() {
            break;
        }
    }
    (found, true)
}

/// An explicit output `path` that already exists is replaced only when the call says `force: true`.
pub(crate) fn refuse_existing(cmd: &str, p: &Value, path: &str) -> Result<()> {
    if std::path::Path::new(path).exists() && p.get("force").and_then(Value::as_bool) != Some(true) {
        return Err(bad(cmd, format!("{path} already exists: choose another name, or pass force:true to replace it")));
    }
    Ok(())
}

/// The extensions of drawing files: a command that writes data (a table, a report, a picture)
/// never writes one.
const DRAWING_EXTS: [&str; 5] = ["dxf", "dwg", "cdy", "dwt", "dws"];

/// Vets the `path` of a command that writes data from a parameter (TAKEOFF, DATAEXTRACTION,
/// ESTIMATE.EXPORT, BIM.BOM, MODEL.OVERLAY, PROJECT.RULES.EXPORT, FIELDVIEW.EXPORT, RFI.EXPORT…):
/// not a drawing file name, not the file of any open drawing, and an existing file is replaced
/// only when the call says `force: true`. Call it before anything is changed or written.
pub(crate) fn guard_output(s: &Session, cmd: &str, p: &Value, path: &str) -> Result<()> {
    let got = extension(path);
    if DRAWING_EXTS.contains(&got.as_str()) {
        return Err(bad(
            cmd,
            format!(
                "{path} has a drawing file name (.{got}) but this writes data, not a drawing: use another extension, such as .csv, .json or .pdf"
            ),
        ));
    }
    if let Some(d) = s.docs.iter().find(|d| d.path.as_deref().is_some_and(|x| super::file::same_file(x, path))) {
        return Err(bad(cmd, format!("{path} is the open drawing {}: choose another file name so it isn't replaced", d.title)));
    }
    refuse_existing(cmd, p, path)
}

/// [`guard_output`] for each of the non-empty string parameters `keys` of `p` that name an output file.
pub(crate) fn guard_params(s: &Session, cmd: &str, p: &Value, keys: &[&str]) -> Result<()> {
    for k in keys {
        if let Some(path) = str_param(p, k).map(str::trim).filter(|x| !x.is_empty()) {
            guard_output(s, cmd, p, path)?;
        }
    }
    Ok(())
}

/// [`guard_output`] for a picture an output tool writes (RENDER, and the MCP and control `render`,
/// which have no command of their own): the extension must be one of `exts`, not a drawing file name,
/// not an open drawing, and not an existing file unless the call says `force: true`.
pub fn guard_image_output(s: &Session, cmd: &str, p: &Value, path: &str, exts: &[&str]) -> Result<()> {
    guard_typed_output(s, cmd, p, path, exts, "a picture")
}

/// [`guard_output`] for a command that writes one kind of file (`what`: "a workbook", "a BCF
/// archive"…): the name's extension must also be one of `exts`, so the bytes written are what the
/// name says (no workbook under a .pdf name).
pub(crate) fn guard_typed_output(s: &Session, cmd: &str, p: &Value, path: &str, exts: &[&str], what: &str) -> Result<()> {
    let path = path.trim();
    let got = extension(path);
    if !exts.contains(&got.as_str()) && !DRAWING_EXTS.contains(&got.as_str()) {
        let want = exts.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(" or ");
        return Err(bad(
            cmd,
            if got.is_empty() {
                format!("{path} has no extension but this writes {what}: use a {want} name")
            } else {
                format!("`path` ends in .{got} but this writes {what}: use a {want} name")
            },
        ));
    }
    guard_output(s, cmd, p, path)
}

/// Write `bytes` to `path` through a temporary file, so a failed write keeps the old file.
pub(crate) fn write_file(cmd: &str, path: &str, bytes: &[u8]) -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::writefile::write_atomic(path, bytes).map_err(|e| bad(cmd, format!("{path}: {e}")))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (path, bytes);
        Err(bad(cmd, "paths are not available on the web; omit `path` to get the file as base64 `data`"))
    }
}

// ---------- EXPORT ----------

fn run_export(s: &mut Session, p: &Value) -> Result<Value> {
    s.guard_run("export", p)?;
    let hooks = io().ok_or_else(|| bad("export", "file formats are not available in this build"))?;
    let path = str_param(p, "path");
    let format = match str_param(p, "format") {
        Some(f) => f.trim().trim_start_matches('.').to_ascii_lowercase(),
        None => path.map(extension).unwrap_or_default(),
    };
    let checked = match path {
        Some(x) if EXPORT_FORMATS.contains(&format.as_str()) => Some(output_path(s, "export", x, &[format.as_str()])?),
        _ => None,
    };
    let path = checked.as_deref().or(path);
    if !EXPORT_FORMATS.contains(&format.as_str()) {
        return Err(bad(
            "export",
            "`format` must be cdy, dxf, dwg, svg, png, pdf, eps, wmf, glb, gltf, obj, stl, ifc, 3mf, dwfx or dwf (or give a `path` with one of those extensions)",
        ));
    }
    // A PNG of model space shown in 3D or in a visual style: the shaded view, fitted.
    // OBJ: the OBJ, its MTL and textures, written side by side.
    if format == "obj"
        && let Some(path) = path
    {
        let stem = std::path::Path::new(path).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
        let bundle = (hooks.write)(s.doc()?, &format!("{stem}.obj.bundle")).map_err(|e| bad("export", e))?;
        let dir = std::path::Path::new(path).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let mut files = Vec::new();
        for (i, (name, data)) in unbundle(&bundle).into_iter().enumerate() {
            let target = if i == 0 { path.to_string() } else { dir.join(&name).to_string_lossy().into_owned() };
            write_file("export", &target, &data)?;
            files.push(target);
        }
        return Ok(json!({ "path": path, "format": format, "files": files, "message": format!("Exported to {path}") }));
    }
    // A DXF is written into the file as it is made, never held whole (refused before anything
    // is written when it would be too big to reopen).
    #[cfg(not(target_arch = "wasm32"))]
    if format == "dxf"
        && let (Some(path), Some(hook)) = (path, super::file::write_streamed())
        && let Some(n) = super::file::stream_to("export", s.doc()?, path, &super::file::SaveAs::default(), false, hook)?
    {
        return Ok(json!({ "path": path, "format": format, "bytes": n, "message": format!("Exported to {path}") }));
    }
    // A DWG (or template) export says what the file leaves out, as a save does.
    let lost = super::file::loss_on_save(s, &format!("export.{format}"));
    let shaded = if format == "png" { super::view::view3d::shaded_png(s, 2400, 1600) } else { None };
    let bytes = match shaded {
        Some(b) => b,
        None => {
            // IFC names its project after the file.
            let name = match path.and_then(|p| std::path::Path::new(p).file_name()) {
                Some(n) if format == "ifc" => n.to_string_lossy().into_owned(),
                _ => format!("export.{format}"),
            };
            (hooks.write)(s.doc()?, &name).map_err(|e| bad("export", e))?
        }
    };
    let mut r = match path {
        Some(path) => {
            write_file("export", path, &bytes)?;
            json!({ "path": path, "format": format, "bytes": bytes.len(), "message": format!("Exported to {path}") })
        }
        None => json!({ "data": base64_encode(&bytes), "format": format, "bytes": bytes.len() }),
    };
    super::file::report_not_saved(s, &mut r, &lost);
    Ok(r)
}

/// The files of an OBJ bundle (see `io::mesh3d_io::obj_bundle`): names without folders.
fn unbundle(b: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    let u32_at = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
    while let Some(nl) = u32_at(at) {
        let Some(name) = b.get(at + 4..at + 4 + nl).map(|n| String::from_utf8_lossy(n).into_owned()) else { break };
        let Some(dl) = u32_at(at + 4 + nl) else { break };
        let Some(data) = b.get(at + 8 + nl..at + 8 + nl + dl) else { break };
        let name = std::path::Path::new(&name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.is_empty() {
            out.push((name, data.to_vec()));
        }
        at += 8 + nl + dl;
    }
    out
}

// ---------- STLOUT ----------

fn run_stlout(s: &mut Session, p: &Value) -> Result<Value> {
    let hooks = io().ok_or_else(|| bad("stlout", "file formats are not available in this build"))?;
    let hs = super::targets(s, p)?;
    let d = s.doc()?;
    let mut only = d.clone();
    let mut store = cadaddy_doc::EntityStore::new();
    for h in &hs {
        if let Some(e) = d.entity(*h) {
            store.push((**e).clone());
        }
    }
    if store.iter().next().is_none() {
        return Err(bad("stlout", "select the objects to write"));
    }
    only.model = store;
    let bytes = (hooks.write)(&only, "stlout.stl").map_err(|e| bad("stlout", e))?;
    // 84 header bytes and nothing after: no surfaces among them.
    if bytes.len() <= 84 {
        return Err(bad("stlout", "the selected objects have no surfaces (3D solids, meshes, 3D faces)"));
    }
    match str_param(p, "path") {
        Some(path) => {
            write_file("stlout", path, &bytes)?;
            Ok(json!({ "path": path, "bytes": bytes.len(), "triangles": (bytes.len() - 84) / 50, "message": format!("Exported to {path}") }))
        }
        None => Ok(json!({ "data": base64_encode(&bytes), "bytes": bytes.len(), "triangles": (bytes.len() - 84) / 50 })),
    }
}

/// STLOUT at the prompts: the picked objects into a file named after the drawing.
fn run_stlout_picked(s: &mut Session, p: &Value) -> Result<Value> {
    let base = s.state()?.path.clone().unwrap_or_else(|| s.state().map(|st| st.title.clone()).unwrap_or_default());
    let path = std::path::Path::new(&base).with_extension("stl").to_string_lossy().into_owned();
    let mut q = p.clone();
    if let Some(o) = q.as_object_mut() {
        o.insert("path".into(), json!(path));
    }
    run_stlout(s, &q)
}

// ---------- IMPORT ----------

fn run_import(s: &mut Session, p: &Value) -> Result<Value> {
    let hooks = io().ok_or_else(|| bad("import", "file formats are not available in this build"))?;
    let at = match p.get("at") {
        Some(v) => point_value(v).ok_or_else(|| bad("import", "`at` must be a point [x, y]"))?,
        None => Vec2::ZERO,
    };
    let scale = match p.get("scale") {
        Some(v) => v
            .as_f64()
            .filter(|k| k.is_finite() && (1e-9..=1e9).contains(&k.abs()))
            .ok_or_else(|| bad("import", "`scale` must be a non-zero number"))?,
        None => 1.0,
    };
    let (bytes, name) = if let Some(path) = str_param(p, "path") {
        (read_file(path)?, path.to_string())
    } else {
        let data = str_param(p, "data").ok_or_else(|| bad("import", "`path` or `data` (base64) is required"))?;
        (base64_decode(data).ok_or_else(|| bad("import", "invalid base64"))?, str_param(p, "name").unwrap_or("import.dxf").to_string())
    };
    let src = (hooks.read)(&bytes, &name).map_err(|e| bad("import", e))?;
    let file = std::path::Path::new(&name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // What reading left out says so here as it does in OPEN (a damaged DGN, a cut-off DXF).
    let mut notes = src.read_notes.clone();
    if let Some(loss) = super::file::read_loss(&src).filter(|_| notes.is_empty()) {
        notes.push(loss);
    }
    let mut r = import_drawing(s, &src, at, scale, &file)?;
    if !notes.is_empty() {
        for n in &notes {
            s.echo(n.clone());
        }
        r["warnings"] = json!(notes);
    }
    Ok(r)
}

/// PDFIMPORT: a PDF page as CAD objects — into this drawing, or (`newDrawing`) as a new drawing
/// with the sheet's layout.
fn run_pdfimport(s: &mut Session, p: &Value) -> Result<Value> {
    let hooks = io().ok_or_else(|| bad("pdfimport", "file formats are not available in this build"))?;
    let read_pdf = hooks.read_pdf.ok_or_else(|| bad("pdfimport", "PDF import is not available in this build"))?;
    let (bytes, name) = if let Some(path) = str_param(p, "path") {
        (read_file(path)?, path.to_string())
    } else {
        let data = str_param(p, "data").ok_or_else(|| bad("pdfimport", "`path` or `data` (base64) is required"))?;
        (base64_decode(data).ok_or_else(|| bad("pdfimport", "invalid base64"))?, str_param(p, "name").unwrap_or("import.pdf").to_string())
    };
    let stem = std::path::Path::new(&name).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "PDF".into());
    // images: PNG files named after the PDF and page, by default in "<PDF name> images" next to it
    let mut p = p.clone();
    let page = p.get("page").and_then(Value::as_u64).unwrap_or(1);
    if p.get("imagePrefix").is_none() {
        p["imagePrefix"] = json!(format!("{stem}-p{page}"));
    }
    // Images go with the work: next to the current drawing once it has been saved, else in this
    // session's temp folder (SAVE moves them next to the drawing). Never next to the PDF: that
    // is often the job's print set, which an import must leave as it was.
    if p.get("imageFolder").is_none() {
        let drawing = s
            .state()
            .ok()
            .and_then(|st| st.path.clone())
            .filter(|d| !p.get("newDrawing").and_then(Value::as_bool).unwrap_or(false) && !d.trim().is_empty());
        let folder = match drawing.as_deref().map(std::path::Path::new) {
            Some(d) => d
                .parent()
                .map(|dir| dir.join(format!("{} images", d.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| stem.clone())))),
            None => super::file::session_image_folder(&stem),
        };
        if let Some(f) = folder {
            p["imageFolder"] = json!(f.to_string_lossy());
        }
    }
    let (src, mut report) = read_pdf(&bytes, &p).map_err(|e| bad("pdfimport", e))?;
    let (src, mut report) = match reread_at_plan_scale(read_pdf, &bytes, &p, &src, &mut report) {
        Some(again) => again.map_err(|e| bad("pdfimport", e))?,
        None => (src, report),
    };
    let count = src.model.len();
    if p.get("newDrawing").and_then(Value::as_bool).unwrap_or(false) {
        let index = s.open_drawing(src, &stem, None);
        s.zoom_extents()?;
        report["index"] = json!(index);
    } else {
        let at = match p.get("at") {
            Some(v) => point_value(v).ok_or_else(|| bad("pdfimport", "`at` must be a point [x, y]"))?,
            None => Vec2::ZERO,
        };
        let file = std::path::Path::new(&name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        import_drawing(s, &src, at, 1.0, &file)?;
    }
    report["entities"] = json!(count);
    let scale = report["scale"].as_f64().unwrap_or(1.0);
    let src_note = report["scaleSource"].as_str().unwrap_or("").to_string();
    s.echo(format!("PDF Import: {count} objects from {stem}, scale 1:{scale} ({src_note})"));
    if let Some(notes) = report["notes"].as_array() {
        for n in notes.iter().filter_map(Value::as_str) {
            s.echo(format!("  {n}"));
        }
    }
    // Auto-run import accuracy check after every PDF import.
    if let Ok(d) = s.doc() {
        let check = super::import_check::check_drawing(d);
        report["importCheck"] = json!(check);
        if let Ok(d) = s.doc_mut() {
            super::import_check::store_result(d, &check);
        }
        if !check.pass {
            let fails: Vec<&str> = check.checks.iter().filter(|c| !c.pass).map(|c| c.id.as_str()).collect();
            s.echo(format!("Import check FAIL (score {}/100): {}", check.score, fails.join(", ")));
        }
    }
    Ok(report)
}

/// One page for [`import_pdf_pages`]: the file, its PDFIMPORT options (`page`, `scale`, …) and
/// where its lower left goes (`None`: to the right of the batch's previous page).
pub(crate) struct PdfPage {
    pub path: String,
    pub params: Value,
    pub at: Option<Vec2>,
    /// The sheet is a plan (a floor, ceiling or enlarged plan): a scale note only its details,
    /// sections or elevations print is never its scale ([`reread_without_other_views_notes`]).
    pub plan: bool,
}

/// What [`import_pdf_pages`] did with one page.
pub(crate) enum PageImport {
    /// Imported: the PDFIMPORT report, with `rect` ([x0, y0, x1, y1], where the sheet landed).
    Done(Value),
    /// The same lettering and object count as an earlier page of the batch (the same sheet
    /// printed in two files): not imported again.
    Same(usize),
    Failed(String),
}

/// How far (relative) a page's scale may be from its plans' before it is read again at theirs.
pub(crate) const PLAN_SCALE_TOLERANCE: f64 = 0.02;

/// A page read at the scale of one of its views that is no plan (an elevation, a section, a
/// detail), read again at its plans' scale (Q6396: a roof plan at 1/8" = 1'-0" came in at a
/// detail's 1/2" note from the corner of its sheet, a quarter of its size, and no trade's roof
/// plan fitted onto it). The plans' scale is [`cadaddy_mepfix::sheet_facts::plan_print_scale`];
/// the report's `scaleSource` says which view gave it and what the first reading took, and
/// `planPrintScale` (sheet inches per foot) is recorded in `report` whenever it was read, so a
/// sheet left at another scale (given, DO NOT SCALE) is fitted onto its plan at their ratio.
/// `None` (the first reading stands) when the scale was given, the sheet stayed at paper size,
/// it prints one scale only, or its plans print the scale it has. A reading a plan view prints,
/// or a scale note's that no view but a plan prints, stands too (Q6498): a power plan whose scale
/// note is in its title block (or whose note doesn't read) with two enlarged plans at twice its
/// scale beside it was read again at theirs, the floor's plan came in at half its size, and its
/// devices were placed nowhere; its `planPrintScale` is then the reading's when a plan view
/// prints it, else none.
fn reread_at_plan_scale(
    read_pdf: super::file::PdfHook,
    bytes: &[u8],
    params: &Value,
    d: &Drawing,
    report: &mut Value,
) -> Option<std::result::Result<(Drawing, Value), String>> {
    let scales = cadaddy_mepfix::sheet_facts::sheet_scales(d)?;
    let (v, view) = (scales.plans, &scales.view);
    report["planPrintScale"] = json!(v);
    if params.get("scale").is_some_and(|x| x.as_str().is_none_or(|t| !t.trim().eq_ignore_ascii_case("auto"))) {
        return None;
    }
    let k = report.get("scale").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 1.5)?;
    let upi = super::perceive::units_per_inch(d);
    let want = 12.0 * upi / v;
    if !(want.is_finite() && want > 1.5 && want <= 1.0e5) || (want / k - 1.0).abs() <= PLAN_SCALE_TOLERANCE {
        return None;
    }
    // The scale the reading took (sheet inches per foot).
    let read_at = 12.0 * upi / k;
    if reading_stands(&scales, read_at, report.get("scaleSource").and_then(Value::as_str).unwrap_or("")) {
        if scales.prints(read_at, true, PLAN_SCALE_TOLERANCE) {
            report["planPrintScale"] = json!(read_at);
        } else if let Some(o) = report.as_object_mut() {
            o.remove("planPrintScale");
        }
        return None;
    }
    let mut p = params.clone();
    p["scale"] = json!(want);
    let first = report.get("scaleSource").and_then(Value::as_str).unwrap_or("").chars().take(160).collect::<String>();
    Some(read_pdf(bytes, &p).map(|(d2, mut r2)| {
        r2["scaleSource"] = json!(format!(
            "scale note {} (the scale the sheet's plans print, view {}; first read at {k}x from {first})",
            view.scale_text.as_deref().unwrap_or(""),
            view.title.chars().take(80).collect::<String>()
        ));
        r2["planPrintScale"] = json!(v);
        r2["planScaleReread"] = json!({"from": k, "to": want, "view": view.title, "first_source": first});
        (d2, r2)
    }))
}

/// The view (a detail, a section, an elevation: no plan) whose scale note alone gives a sheet
/// read at `k` drawing units a sheet inch ([`cadaddy_mepfix::sheet_facts::only_other_views_print`]).
fn other_views_note(d: &Drawing, k: f64) -> Option<String> {
    let read_at = 12.0 * super::perceive::units_per_inch(d) / k;
    (k.is_finite() && k > 0.0 && read_at.is_finite())
        .then(|| cadaddy_mepfix::sheet_facts::only_other_views_print(d, read_at, PLAN_SCALE_TOLERANCE))
        .flatten()
}

/// A plan sheet read at a scale note only its details, sections or elevations print (no plan
/// view prints it, and none of the notes giving it stands alone or in the title block), read
/// again without its scale notes (Q6518: a ceiling plan whose own note didn't read came in at its
/// three details' 3" = 1'-0", a sixteenth of its size). A detail's note never scales the plan
/// beside it: the plan is scaled from its dimension strings, else comes in at paper size, where
/// the job takes its scale from a plan of its floor or asks for it. Its `scaleSource` says which
/// view's note it refused. `None` (the reading stands) when the scale was given or wasn't a
/// note's.
fn reread_without_other_views_notes(
    read_pdf: super::file::PdfHook,
    bytes: &[u8],
    params: &Value,
    d: &Drawing,
    report: &Value,
) -> Option<std::result::Result<(Drawing, Value), String>> {
    if params.get("scale").is_some_and(|x| x.as_str().is_none_or(|t| !t.trim().eq_ignore_ascii_case("auto"))) {
        return None;
    }
    let src = report.get("scaleSource").and_then(Value::as_str).filter(|s| s.starts_with("scale note"))?;
    let k = report.get("scale").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 1.5)?;
    let view = other_views_note(d, k)?;
    // The note as printed (`3" = 1'-0"`), without what the reader said of it.
    let note: String = src.trim_start_matches("scale note").split(" (").next().unwrap_or("").trim().chars().take(40).collect();
    let view: String = view.chars().take(80).collect();
    let mut p = params.clone();
    p["scaleNotes"] = json!(false);
    Some(read_pdf(bytes, &p).map(|(d2, mut r2)| {
        let how = r2.get("scaleSource").and_then(Value::as_str).unwrap_or("").to_string();
        r2["scaleSource"] = json!(format!("{how}; not the note {note} ({k}x): only view {view} prints it, never a plan"));
        r2["planScaleReread"] = json!({"from": k, "to": r2.get("scale").cloned().unwrap_or(Value::Null), "view": view, "first_source": src.chars().take(160).collect::<String>(), "scale_notes": false});
        if let Some(o) = r2.as_object_mut() {
            o.remove("planPrintScale");
        }
        (d2, r2)
    }))
}

/// Whether a sheet's reading at `read_at` sheet inches per foot (from `source`, the import's
/// `scaleSource`) stands against its plans' scale ([`reread_at_plan_scale`]): a plan view prints
/// it, or a scale note gave it (the title block's, or a plan's own that the views don't read) and
/// no view but a plan prints it (an elevation's or a detail's is no plan's, Q6396). One measured
/// off the dimension strings that no plan view prints is the plans' guess only (Q6498). Where
/// every plan view's block was found (the plans' scale weighed, not guessed by count), a plan
/// view's scale other than the plans' is an inset's or an enlarged plan's (Q6854).
fn reading_stands(scales: &cadaddy_mepfix::sheet_facts::SheetScales, read_at: f64, source: &str) -> bool {
    let noted = source.starts_with("scale note") || source.starts_with("option");
    let plan_view = scales.prints(read_at, true, PLAN_SCALE_TOLERANCE);
    // Where every plan view was weighed, another plan view's scale is that view's (an inset's, an
    // enlarged plan's), never the sheet's plans' (Q6854).
    if plan_view && scales.weighed {
        return false;
    }
    plan_view || (noted && !scales.prints(read_at, false, PLAN_SCALE_TOLERANCE))
}

/// The scale a DO NOT SCALE sheet's report says it detected ("… scale 96x — sheet kept …").
pub(crate) fn detected_scale(report: &Value) -> Option<f64> {
    let src = report.get("scaleSource").and_then(Value::as_str)?;
    let rest = src.get(src.find("scale ")? + 6..)?;
    rest.get(..rest.find('x').unwrap_or(rest.len()))?.trim().parse::<f64>().ok().filter(|k| k.is_finite() && *k > 1.5)
}

/// What a converted page shows, for telling the same sheet in two files apart from another.
fn page_fingerprint(d: &Drawing) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    d.model.len().hash(&mut h);
    for e in d.model.iter() {
        if let EntityKind::Text(t) = &e.kind {
            t.value.hash(&mut h);
        }
    }
    h.finish()
}

/// Sheets read or converted at once (each a page's whole drawing in memory): a 10-core machine
/// held ten of a hotel set's sheets at the import's peak (Q6099: the job's peak memory).
pub(crate) const MAX_PAGES_AT_ONCE: usize = 4;

/// Several PDF pages into the current space, for print-set jobs: each file is read once, its
/// pages converted on every core (a page per core at a time, at most [`MAX_PAGES_AT_ONCE`]), then added one after another; the
/// import check runs once at the end, not after every page. `full_scale`: a DO NOT SCALE sheet with a scale
/// note (kept at sheet size by PDFIMPORT) is read again at that scale. `skip_same`: a page showing
/// what an earlier one did is not imported twice. `on_page(session, i, result)` hears about each
/// page as it is done.
pub(crate) fn import_pdf_pages(
    s: &mut Session,
    pages: &[PdfPage],
    full_scale: bool,
    skip_same: bool,
    on_page: &mut dyn FnMut(&mut Session, usize, &PageImport),
) -> Result<Vec<PageImport>> {
    let hooks = io().ok_or_else(|| bad("pdfimport", "file formats are not available in this build"))?;
    // A set's DWG and DXF sheets are drawings, read by the drawing reader (Q6382: every sheet went
    // to the PDF reader, "couldn't parse input", and the job built nothing); PDF pages need the
    // PDF reader, asked for only when there is one.
    let read_pdf = hooks.read_pdf;
    if read_pdf.is_none() && pages.iter().any(|pg| !is_drawing_sheet(&pg.path)) {
        return Err(bad("pdfimport", "PDF import is not available in this build"));
    }
    let read_drawing = hooks.read;
    let job_units = s.doc().map_or(1.0, super::perceive::units_per_inch);
    let mut files: BTreeMap<String, std::result::Result<Arc<Vec<u8>>, String>> = BTreeMap::new();
    for pg in pages {
        if !files.contains_key(&pg.path) {
            files.insert(pg.path.clone(), read_file(&pg.path).map(Arc::new).map_err(|e| e.to_string()));
        }
    }
    let convert = |pg: &PdfPage| -> std::result::Result<(Drawing, Value), String> {
        let bytes = match files.get(&pg.path) {
            Some(Ok(b)) => Arc::clone(b),
            Some(Err(e)) => return Err(e.clone()),
            None => return Err(format!("{}: not read", pg.path)),
        };
        if is_drawing_sheet(&pg.path) {
            return drawing_sheet(read_drawing, &bytes, &pg.path, &pg.params, job_units);
        }
        let read_pdf = read_pdf.ok_or_else(|| "PDF import is not available in this build".to_string())?;
        let (mut d, mut report) = read_pdf(&bytes, &pg.params)?;
        if full_scale
            && pg.params.get("scale").is_none()
            && report.get("needs_registration").and_then(Value::as_bool).unwrap_or(false)
            // an E sheet already drawn at its scale note (the reader does that) needs no re-read
            && report.get("scale").and_then(Value::as_f64).is_none_or(|k| k <= 1.5)
            && let Some(k) = detected_scale(&report)
            // a plan's DO NOT SCALE sheet whose only note is a detail's stays at sheet size
            && !(pg.plan && other_views_note(&d, k).is_some())
        {
            let mut p = pg.params.clone();
            p["scale"] = json!(k);
            (d, report) = read_pdf(&bytes, &p)?;
        }
        let (d, report) = match reread_at_plan_scale(read_pdf, &bytes, &pg.params, &d, &mut report) {
            Some(again) => again?,
            None => (d, report),
        };
        if pg.plan
            && let Some(again) = reread_without_other_views_notes(read_pdf, &bytes, &pg.params, &d, &report)
        {
            return again;
        }
        Ok((d, report))
    };
    // A page per core at a time, at most [`MAX_PAGES_AT_ONCE`]: the converted pages wait in
    // memory until they are added.
    #[cfg(not(target_arch = "wasm32"))]
    let batch = rayon::current_num_threads().clamp(1, MAX_PAGES_AT_ONCE);
    #[cfg(target_arch = "wasm32")]
    let batch = 1usize;
    let mut out: Vec<PageImport> = Vec::with_capacity(pages.len());
    let mut seen: BTreeMap<u64, usize> = BTreeMap::new();
    let mut x = 0.0f64;
    for (c, chunk) in pages.chunks(batch).enumerate() {
        // A job's cancel stops the import at a page boundary.
        if super::guided::cancel_requested() {
            return Err(bad("pdfimport", "cancelled"));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let converted: Vec<std::result::Result<(Drawing, Value), String>> = {
            use rayon::prelude::*;
            chunk.par_iter().map(convert).collect()
        };
        #[cfg(target_arch = "wasm32")]
        let converted: Vec<std::result::Result<(Drawing, Value), String>> = chunk.iter().map(convert).collect();
        for (j, (pg, r)) in chunk.iter().zip(converted).enumerate() {
            // ...and at each page of a batch (a set's few sheets are one batch).
            if super::guided::cancel_requested() {
                return Err(bad("pdfimport", "cancelled"));
            }
            let i = c * batch + j;
            let result = match r {
                Err(e) => PageImport::Failed(e),
                Ok((src, mut report)) => {
                    let print = page_fingerprint(&src);
                    match seen.get(&print) {
                        Some(&first) if skip_same => PageImport::Same(first),
                        _ => {
                            seen.insert(print, i);
                            let at = pg.at.unwrap_or(Vec2::new(x, 0.0));
                            let file = std::path::Path::new(&pg.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            // A drawing sheet comes in its own units and where it was drawn: into
                            // the job's units, its lower left at `at` as a page's is.
                            let (to, units) = match drawing_placement(&report) {
                                Some((origin, units)) => (at - origin, units),
                                None => (at, 1.0),
                            };
                            match import_drawing(s, &src, to, units, &file) {
                                Ok(_) => {
                                    let w = report.get("sheet").and_then(|v| v.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
                                    let h = report.get("sheet").and_then(|v| v.get(1)).and_then(Value::as_f64).unwrap_or(0.0);
                                    let k = report.get("scale").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 0.0).unwrap_or(1.0);
                                    let (w, h) = (w * k, h * k);
                                    if w.is_finite() && h.is_finite() {
                                        report["rect"] = json!([at.x, at.y, at.x + w, at.y + h]);
                                        x = x.max(at.x + w + 0.05 * w);
                                    }
                                    report["entities"] = json!(src.model.len());
                                    PageImport::Done(report)
                                }
                                Err(e) => PageImport::Failed(e.to_string()),
                            }
                        }
                    }
                }
            };
            on_page(s, i, &result);
            out.push(result);
        }
    }
    if out.iter().any(|r| matches!(r, PageImport::Done(_)))
        && let Ok(d) = s.doc()
    {
        let check = super::import_check::check_drawing(d);
        if let Ok(d) = s.doc_mut() {
            super::import_check::store_result(d, &check);
        }
    }
    Ok(out)
}

/// Whether a print set's sheet file is a drawing (DWG, DXF, a CADaddy drawing) rather than a PDF.
pub(crate) fn is_drawing_sheet(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "dwg" | "dxf" | "dwt" | "cdy")
}

/// Farthest from its origin a drawing sheet's objects count toward where the sheet is (a stray
/// object far away doesn't make the sheet miles wide).
const DRAWING_SHEET_REACH: f64 = 1.0e9;

/// One DWG/DXF sheet of a print set read for [`import_pdf_pages`]: the drawing as its file holds
/// it (model space, full size, its own units) and a report like a PDF page's, in the job's units
/// (`job_units`: its drawing units per inch): `units` (the factor into them), `origin` (the
/// sheet's lower left, in them), `scale` (job units per sheet inch: the plot scale, from the
/// `scale` option, else [`cadaddy_mepfix::printset::drawing_plot_scale`]), `scaleSource`, `sheet` (the paper it
/// prints on at that scale, inches) and `planPrintScale` (the note's sheet inches per foot).
/// A drawing with nothing in its model space is no sheet: an error, as an unreadable file is.
fn drawing_sheet(
    read: fn(&[u8], &str) -> std::result::Result<Drawing, String>,
    bytes: &[u8],
    path: &str,
    params: &Value,
    job_units: f64,
) -> std::result::Result<(Drawing, Value), String> {
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    let d = read(bytes, path).map_err(|e| format!("{name}: {e}"))?;
    let own = super::perceive::units_per_inch(&d);
    let units = job_units / own;
    if !(units.is_finite() && units > 0.0) {
        return Err(format!("{name}: its units can't be read"));
    }
    let (b, _) = d.extents_within(&Space::Model, DRAWING_SHEET_REACH);
    let (w, h) = (b.width() * units, b.height() * units);
    if b.is_empty() || !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
        return Err(format!("{name}: nothing is drawn in its model space"));
    }
    // The plot scale in the job's units (a sheet's own is in its units).
    let given = params.get("scale").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 0.0);
    let (k, source) = match given {
        Some(k) => (k, "option".to_string()),
        None => {
            let (k, source) = cadaddy_mepfix::printset::drawing_plot_scale(&d);
            (k * units, source)
        }
    };
    if !(k.is_finite() && k > 0.0) {
        return Err(format!("{name}: its plot scale can't be read"));
    }
    let note = cadaddy_mepfix::sheet_reader::scale_note(&d);
    let mut report = json!({
        "drawing": true,
        "units": units,
        "origin": [b.min.x * units, b.min.y * units],
        "scale": k,
        "scaleSource": source,
        "sheet": [w / k, h / k],
    });
    if let Some((_, v)) = note {
        report["planPrintScale"] = json!(v);
    }
    if !d.read_notes.is_empty() {
        report["notes"] = json!(d.read_notes.iter().take(20).collect::<Vec<_>>());
    }
    Ok((d, report))
}

/// Where a drawing sheet's report ([`drawing_sheet`]) says its lower left is, and the factor into
/// the job's units; `None` for a PDF page's.
fn drawing_placement(report: &Value) -> Option<(Vec2, f64)> {
    if report.get("drawing").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let o = report.get("origin")?.as_array()?;
    let (x, y) = (o.first()?.as_f64()?, o.get(1)?.as_f64()?);
    let units = report.get("units")?.as_f64().filter(|u| u.is_finite() && *u > 0.0)?;
    (x.is_finite() && y.is_finite()).then_some((Vec2::new(x, y), units))
}

/// Copy `src`'s model space into the current space (scaled about the origin, then moved to
/// `at`), with the layers, linetypes, styles and blocks it needs.
fn import_drawing(s: &mut Session, src: &Drawing, at: Vec2, scale: f64, file: &str) -> Result<Value> {
    let m = Mat3::scale(scale, scale).then(Mat3::translate(at));
    let moved = at != Vec2::ZERO || scale != 1.0;
    let space = s.space();
    let d = s.doc_mut()?;
    let (layers, styles) = merge_tables(d, src);
    // Materials the objects use that the drawing doesn't have yet.
    let mut materials = 0usize;
    for m in &src.materials {
        if !d.materials.iter().any(|x| x.name.eq_ignore_ascii_case(&m.name)) {
            d.materials.push(m.clone());
            materials += 1;
        }
    }
    let renames = block_names(d, src);
    for (from, to) in &renames {
        let Some(b) = src.blocks.get(from) else { continue };
        let mut nb = (**b).clone();
        nb.name = to.clone();
        nb.entities = Default::default();
        for e in b.entities.iter() {
            let e = adopt(d, e, &renames);
            nb.entities.push(e);
        }
        d.blocks.insert(to.clone(), Arc::new(nb));
    }
    let mut handles = Vec::new();
    for e in src.model.iter() {
        let mut e = adopt(d, e, &renames);
        if moved {
            e.kind.transform(&m);
        }
        d.ensure_layer(&e.common.layer);
        handles.push(e.handle);
        if let Some(st) = d.space_mut(&space) {
            st.push(e);
        }
    }
    s.set_selection(handles.clone());
    Ok(json!({
        "imported": handles.len(),
        "handles": handles.iter().map(|h| h.hex()).collect::<Vec<_>>(),
        "layers": layers,
        "materials": materials,
        "styles": styles,
        "blocks": renames.len(),
        "message": format!("{} objects imported from {file}", handles.len()),
    }))
}

fn read_file(_path: &str) -> Result<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::readfile::read(_path).map_err(|e| bad("import", format!("{_path}: {e}")))
    }
    #[cfg(target_arch = "wasm32")]
    Err(bad("import", "paths are not available on the web; pass `data`"))
}

/// Add the source's layers, linetypes and styles that this drawing doesn't have (a name that
/// exists keeps this drawing's definition). Returns how many layers and how many other records were added.
pub(crate) fn merge_tables(d: &mut Drawing, src: &Drawing) -> (usize, usize) {
    use crate::cmd::merge::merge_named as merge;
    let layers = merge(&mut d.layers, &src.layers, |l| &l.name);
    let others = merge(&mut d.linetypes, &src.linetypes, |l| &l.name)
        + merge(&mut d.text_styles, &src.text_styles, |t| &t.name)
        + merge(&mut d.dim_styles, &src.dim_styles, |t| &t.name)
        + merge(&mut d.mleader_styles, &src.mleader_styles, |t| &t.name)
        + merge(&mut d.table_styles, &src.table_styles, |t| &t.name);
    (layers, others)
}

/// Which source blocks to copy, and under which name: new names keep theirs, generated
/// (anonymous `*…`, or a PDF import's `PDF-SYM-n` symbol) blocks that collide get a fresh
/// generated name, and a named block this drawing already has keeps this drawing's definition
/// (not copied). Every page of a print set numbers its symbols from 1: another page's
/// `PDF-SYM-1` is another symbol.
pub(crate) fn block_names(d: &Drawing, src: &Drawing) -> BTreeMap<String, String> {
    crate::cmd::merge::block_renames_with(d, src, None, |upper| upper.starts_with("PDF-SYM-"))
}

/// A copy of a source entity for this drawing: a fresh handle, block references renamed, and
/// links to other source objects (associative dimension points) dropped.
pub(crate) fn adopt(d: &mut Drawing, e: &Entity, renames: &BTreeMap<String, String>) -> Entity {
    let mut e = e.clone();
    e.handle = d.new_handle();
    match &mut e.kind {
        EntityKind::Insert(i) => {
            if let Some(n) = renames.get(&i.block) {
                i.block = n.clone();
            }
        }
        EntityKind::Dimension(dm) => {
            dm.assoc.clear();
            if let Some(n) = dm.block.as_ref().and_then(|b| renames.get(b)) {
                dm.block = Some(n.clone());
            }
        }
        _ => {}
    }
    e
}

// ---------- PREVIEW ----------

/// The space a plot command works on: `layout` ("Model" or a layout name) or the current one.
fn plot_space(cmd: &str, s: &Session, p: &Value) -> Result<Space> {
    Ok(match str_param(p, "layout") {
        Some(n) if n.eq_ignore_ascii_case("model") => Space::Model,
        Some(n) => Space::Paper(s.doc()?.layout(n).map(|l| l.name.clone()).ok_or_else(|| bad(cmd, format!("no layout `{n}`")))?),
        None => s.space(),
    })
}

/// Paper units per drawing unit, as the PDF plotter computes it.
fn plot_scale(b: &Bounds2, sheet: &Sheet, fit: bool, scale: Option<f64>) -> f64 {
    if let Some(s) = scale
        && !fit
    {
        return s;
    }
    if !fit || b.is_empty() {
        return 1.0;
    }
    let s = (sheet.printable.width() / b.width().max(1e-12)).min(sheet.printable.height() / b.height().max(1e-12));
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

fn run_preview(s: &mut Session, p: &Value) -> Result<Value> {
    let space = plot_space("preview", s, p)?;
    let d = s.doc()?;
    let mut page = match space.layout() {
        Some(n) => d.layout(n).map(|l| l.page.clone()).unwrap_or_default(),
        None => {
            // Model space plots on A4 (metric) or ANSI A, like the PDF plotter.
            let mut page = PageSetup::default();
            if paper::paper_unit_mm(d) == 1.0
                && let Some(a4) = paper::paper_size("A4")
            {
                page.paper = a4.name.into();
                page.width_mm = a4.width_mm;
                page.height_mm = a4.height_mm;
            }
            page
        }
    };
    if let Some(name) = str_param(p, "paper") {
        let ps = paper::paper_size(name).ok_or_else(|| bad("preview", format!("unknown paper size `{name}`")))?;
        page.paper = ps.name.into();
        page.width_mm = ps.width_mm;
        page.height_mm = ps.height_mm;
    }
    if let Some(l) = p.get("landscape").and_then(Value::as_bool) {
        page.landscape = l;
    }
    let sheet = Sheet::from_page(&page, paper::page_unit_mm(d, &page));
    let width = p.get("width").and_then(Value::as_u64).unwrap_or(PREVIEW_PX).clamp(16, MAX_PREVIEW_PX);
    // With a plotter the preview is the plot itself (an image at the resolution that makes it
    // `width` pixels wide): plot style colours, ends and joins, page setup and all.
    if io().and_then(|h| h.plot).is_some() {
        let inches = sheet.size.x * sheet.unit_mm / 25.4;
        let dpi = if inches.is_finite() && inches > 0.0 { (width as f64 / inches).clamp(50.0, 2400.0) } else { 150.0 };
        let mut q = json!({ "output": "png", "resolution": dpi, "layout": space.tab_name() });
        for k in ["paper", "landscape", "fit", "scale", "lineweights", "plotTransparency"] {
            if let Some(v) = p.get(k) {
                q[k] = v.clone();
            }
        }
        let r = s.execute("plot", &q).map_err(|e| bad("preview", e.to_string()))?;
        let data = r["data"].as_str().unwrap_or_default().to_string();
        // A plotter that can't make images: CADaddy's own rendering of the sheet below.
        if let Some((w, h)) = base64_decode(&data).filter(|b| b.starts_with(b"\x89PNG")).as_deref().and_then(png_size) {
            return Ok(
                json!({ "data": data, "width": w, "height": h, "layout": space.tab_name(), "paper": page.paper, "landscape": page.landscape, "resolution": dpi }),
            );
        }
    }
    let d = s.doc()?;
    let lineweights = p.get("lineweights").and_then(Value::as_bool).unwrap_or(if space.is_paper() { page.lineweights } else { true });
    let transparency = super::plotters::plot_transparency(s, p).unwrap_or(page.plot_transparency);
    // A scale given means that scale: Fit is the default only without one (tester 0.7.7e: 1:20
    // and 1:40 plotted the same, fitted, unless `fit: false` came too).
    let scale_given = p.get("scale").is_some_and(|v| !v.is_null());
    let fit = p.get("fit").and_then(Value::as_bool).unwrap_or(matches!(space, Space::Model) && !scale_given);
    let scale = p.get("scale").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
    let height = ((width as f64) * sheet.size.y / sheet.size.x).round();
    let height = if height.is_finite() { (height as u64).clamp(16, MAX_PREVIEW_PX) } else { width };
    let px_per_paper_unit = width as f64 / sheet.size.x;
    // Curves are flattened to about half a pixel.
    let est = plot_scale(&d.extents(&space), &sheet, fit, scale);
    let tol = 0.5 / (px_per_paper_unit * est);
    let ropts = cadaddy_render::Options {
        tolerance: if tol.is_finite() && tol > 0.0 { tol } else { 0.01 },
        min_dash: 0.0,
        text: true,
        fill: true,
        lineweights,
        transparency,
        ..Default::default()
    };
    let list = cadaddy_render::build_plot(d, &space, &ropts);
    let b = list.bounds;
    // Paper point q shows drawing point (q - to) / k + from.
    let (from, k, to) = if fit || space == Space::Model {
        (if b.is_empty() { Vec2::ZERO } else { b.center() }, plot_scale(&b, &sheet, fit, scale), sheet.printable.center())
    } else {
        // A layout at 1:1: the page shows its sheet, wherever the layout keeps it.
        let origin = space.layout().map(|n| paper::layout_origin(d, n)).unwrap_or(Vec2::ZERO);
        (origin, plot_scale(&b, &sheet, fit, scale), Vec2::ZERO)
    };
    let world = Bounds2::new((Vec2::ZERO - to) / k + from, (sheet.size - to) / k + from);
    if ![world.min.x, world.min.y, world.max.x, world.max.y].iter().all(|v| v.is_finite()) {
        return Err(bad("preview", "the drawing is too large to preview at this scale"));
    }
    let (w, h) = (u32::try_from(width).unwrap_or(1), u32::try_from(height).unwrap_or(1));
    let view = View::fit(&world, w, h, 0.0);
    let px_per_mm = (px_per_paper_unit / sheet.unit_mm) as f32;
    let ro = RasterOptions {
        background: Rgb(255, 255, 255),
        hairline: 1.0,
        px_per_mm: if lineweights && px_per_mm.is_finite() { px_per_mm } else { 0.0 },
        antialias: true,
    };
    let png = cadaddy_render::raster::render_png(&list, &view, &ro).ok_or_else(|| bad("preview", "rendering the preview failed"))?;
    let layout = space.tab_name();
    Ok(json!({ "data": base64_encode(&png), "width": w, "height": h, "layout": layout, "paper": page.paper, "landscape": page.landscape }))
}

/// The size of a PNG image (its IHDR chunk).
fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
    Some((w, h))
}

// ---------- PUBLISH ----------

/// A layout name made safe for a file name.
fn file_part(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' }).collect()
}

fn run_publish(s: &mut Session, p: &Value) -> Result<Value> {
    // A folder of drawings, one PDF each (needs no open drawing).
    if let Some(dir) = str_param(p, "folder") {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let layouts: Option<Vec<String>> = match p.get("layouts") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_array()
                        .ok_or_else(|| bad("publish", "`layouts` must be a list of layout names"))?
                        .iter()
                        .map(|n| n.as_str().map(str::to_string).ok_or_else(|| bad("publish", "`layouts` must be a list of layout names")))
                        .collect::<Result<_>>()?,
                ),
            };
            return publish::folder(
                dir,
                str_param(p, "out"),
                layouts.as_deref(),
                p.get("stamp").and_then(Value::as_bool),
                p.get("force").and_then(Value::as_bool) == Some(true),
            );
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = dir;
            return Err(bad("publish", "folders are not available on the web"));
        }
    }
    let d = s.doc()?;
    let sheets: Vec<String> = match p.get("layouts") {
        Some(v) => {
            let a = v.as_array().ok_or_else(|| bad("publish", "`layouts` must be a list of layout names"))?;
            a.iter()
                .map(|n| {
                    let n = n.as_str().ok_or_else(|| bad("publish", "`layouts` must be a list of layout names"))?;
                    if n.eq_ignore_ascii_case("model") {
                        return Ok("Model".to_string());
                    }
                    d.layout(n).map(|l| l.name.clone()).ok_or_else(|| bad("publish", format!("no layout `{n}`")))
                })
                .collect::<Result<_>>()?
        }
        None => {
            let mut layouts: Vec<_> = d.layouts.iter().collect();
            layouts.sort_by_key(|l| l.tab_order);
            let model = (!d.model.is_empty()).then(|| "Model".to_string());
            model.into_iter().chain(layouts.iter().map(|l| l.name.clone())).collect()
        }
    };
    // A sheet list (given, or from a list file) or one PDF for all: sheets from any drawing.
    let single = p.get("single").and_then(Value::as_bool).unwrap_or(false);
    let list = match (p.get("sheets"), str_param(p, "list")) {
        (Some(v), _) => Some(publish::sheets("publish", v)?),
        (None, Some(f)) => Some(publish::load("publish", f)?),
        (None, None) => None,
    };
    if list.is_some() || single {
        let list = list.unwrap_or_else(|| {
            sheets.iter().map(|l| publish::Sheet { drawing: None, layout: l.clone(), title: None, page: serde_json::Map::new() }).collect()
        });
        let path = str_param(p, "path").map(str::to_string);
        if let Some(path) = path.as_deref() {
            output_path(s, "publish", path, &["pdf"])?;
            guard_output(s, "publish", p, path)?;
        }
        return publish::publish(s, &list, path.as_deref(), single);
    }
    if sheets.is_empty() {
        return Err(bad("publish", "there are no sheets to publish"));
    }
    if sheets.len() > MAX_SHEETS {
        return Err(bad("publish", format!("at most {MAX_SHEETS} sheets can be published at once")));
    }
    // DWFx or DWF: one file holding every sheet, each page named after its layout.
    let format = match str_param(p, "format").map(str::to_ascii_lowercase) {
        Some(f) => f,
        None => str_param(p, "path")
            .and_then(|path| std::path::Path::new(path).extension())
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .filter(|e| e == "dwfx" || e == "dwf")
            .unwrap_or_else(|| "pdf".into()),
    };
    if format == "dwfx" || format == "dwf" {
        let write = super::file::io().and_then(|h| h.write_dwfx).ok_or_else(|| bad("publish", "DWF writing is not available in this build"))?;
        let spaces: Vec<Space> = sheets.iter().map(|n| if n == "Model" { Space::Model } else { Space::Paper(n.clone()) }).collect();
        let bytes = write(d, &spaces, &json!({ "format": format })).map_err(|e| bad("publish", e))?;
        let mut r = json!({ "format": format, "pages": spaces.len(), "sheets": sheets, "bytes": bytes.len() });
        match str_param(p, "path") {
            Some(path) => {
                let checked = output_path(s, "publish", path, &[format.as_str()])?;
                let path = checked.as_str();
                guard_output(s, "publish", p, path)?;
                write_file("publish", path, &bytes)?;
                r["path"] = json!(path);
                r["message"] = json!(format!("Published {} sheet(s) to {path}", spaces.len()));
            }
            None => r["data"] = json!(base64_encode(&bytes)),
        }
        return Ok(r);
    }
    if format != "pdf" {
        return Err(bad("publish", format!("`format` must be pdf, dwfx or dwf, not `{format}`")));
    }
    let base = str_param(p, "path").map(|path| {
        let pb = std::path::Path::new(path);
        let stem = pb.file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Drawing".into());
        (pb.parent().map(std::path::Path::to_path_buf).unwrap_or_default(), stem)
    });
    // Every sheet's file is vetted before the first is written: none is an open drawing or an existing file.
    if let Some((dir, stem)) = &base {
        for name in &sheets {
            guard_output(s, "publish", p, &dir.join(format!("{stem}-{}.pdf", file_part(name))).to_string_lossy())?;
        }
    }
    let mut out = Vec::new();
    for name in &sheets {
        let mut q = json!({ "layout": name });
        if let Some((dir, stem)) = &base {
            q["path"] = json!(dir.join(format!("{stem}-{}.pdf", file_part(name))).to_string_lossy());
        }
        let mut r = s.execute("plot", &q).map_err(|e| bad("publish", format!("{name}: {e}")))?;
        if let Some(o) = r.as_object_mut() {
            o.insert("layout".into(), json!(name));
        }
        out.push(r);
    }
    // Aggregate blank-sheet warnings from each plot into the publish result.
    let all_warnings: Vec<Value> = out.iter().filter_map(|r| r.get("warnings").and_then(Value::as_array)).flatten().cloned().collect();
    let message = match &base {
        Some(_) => format!("Published {} sheet(s): {}", out.len(), out.iter().filter_map(|r| r["path"].as_str()).collect::<Vec<_>>().join(", ")),
        None => format!("Published {} sheet(s)", out.len()),
    };
    Ok(json!({ "sheets": out, "warnings": all_warnings, "message": message }))
}

// ---------- PDFBOOK ----------

/// Frame sizes match a paper to this many millimetres.
const FRAME_TOL_MM: f64 = 0.5;
/// Most frames one PDFBOOK looks at.
const MAX_FRAMES: usize = 100_000;

/// A sheet frame found in model space.
struct Frame {
    window: Bounds2,
    paper: &'static str,
    landscape: bool,
}

/// The ISO/ANSI paper a frame of `w` x `h` mm fits (either orientation), and whether it is landscape.
fn paper_for(w: f64, h: f64) -> Option<(&'static str, bool)> {
    cadaddy_render::PAPER_SIZES.iter().find_map(|p| {
        let (pw, ph) = (p.width_mm, p.height_mm);
        if (pw - w).abs() <= FRAME_TOL_MM && (ph - h).abs() <= FRAME_TOL_MM {
            Some((p.name, false))
        } else if (ph - w).abs() <= FRAME_TOL_MM && (pw - h).abs() <= FRAME_TOL_MM {
            Some((p.name, true))
        } else {
            None
        }
    })
}

/// Sheet frames grouped into books: rows of equal lower edge, bottom to top, each left to right.
fn frame_books(d: &Drawing, frame_height: f64, unit: f64) -> (Vec<Vec<Frame>>, usize) {
    let mut found: Vec<(i64, f64, Frame)> = Vec::new();
    let mut skipped = 0;
    for e in d.model.iter().take(MAX_FRAMES) {
        let EntityKind::LwPolyline(pl) = &e.kind else { continue };
        if !pl.closed {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() || !b.width().is_finite() || !b.height().is_finite() {
            continue;
        }
        let (w, h) = (b.width() * unit, b.height() * unit);
        if (h - frame_height).abs() > 0.0005 {
            continue;
        }
        match paper_for(w, h) {
            Some((paper, landscape)) => {
                let row = (b.min.y * 1000.0).round();
                if row.is_finite() && row.abs() < 9e15 {
                    found.push((row as i64, b.min.x, Frame { window: b, paper, landscape }));
                }
            }
            None => skipped += 1,
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut books: Vec<Vec<Frame>> = Vec::new();
    let mut last = None;
    for (row, _, f) in found {
        if last != Some(row) {
            books.push(Vec::new());
            last = Some(row);
        }
        if let Some(b) = books.last_mut() {
            b.push(f);
        }
    }
    (books, skipped)
}

fn run_pdfbook(s: &mut Session, p: &Value) -> Result<Value> {
    if io().and_then(|h| h.plot).is_none() {
        return Err(bad("pdfbook", "plotting is not available in this build"));
    }
    let num = |k: &str, default: f64| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(default);
    let (frame_height, unit) = (num("frameHeight", 297.0), num("unit", 1.0));
    let (books, skipped) = frame_books(s.doc()?, frame_height, unit);
    if books.is_empty() {
        return Err(bad("pdfbook", format!("no closed polylines {frame_height} mm high (sheet frames) in model space")));
    }
    let target = str_param(p, "path").map(str::to_string).or_else(|| s.state().ok().and_then(|st| st.path.clone()));
    let pb = target.as_deref().map(std::path::Path::new);
    let dir = pb.and_then(std::path::Path::parent).map(std::path::Path::to_path_buf).unwrap_or_default();
    let stem = pb
        .and_then(std::path::Path::file_stem)
        .map(|x| x.to_string_lossy().to_string())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "Drawing".into());
    let names: Vec<String> = match p.get("names").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect(),
        None => stem.split('^').map(str::to_string).collect(),
    };
    let write = pb.is_some();
    let mut out = Vec::new();
    for (i, frames) in books.iter().enumerate() {
        // A row without its own name is numbered after the drawing.
        let name = names.get(i).map(|n| file_part(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("{}-{}", file_part(&stem), i + 1));
        let pages: Vec<Value> = frames
            .iter()
            .map(|f| json!({ "window": [[f.window.min.x, f.window.min.y], [f.window.max.x, f.window.max.y]], "paper": f.paper, "landscape": f.landscape }))
            .collect();
        let mut q = json!({ "layout": "Model", "pages": pages, "margins": [0, 0, 0, 0] });
        if write {
            q["path"] = json!(dir.join(format!("{name}.pdf")).to_string_lossy());
        }
        let mut r = s.execute("plot", &q).map_err(|e| bad("pdfbook", format!("{name}: {e}")))?;
        if let Some(o) = r.as_object_mut() {
            o.insert("name".into(), json!(name));
            o.insert("pages".into(), json!(frames.len()));
        }
        out.push(r);
    }
    let message = format!("Plotted {} book(s), {} sheet(s)", out.len(), books.iter().map(Vec::len).sum::<usize>());
    Ok(json!({ "books": out, "skipped": skipped, "message": message }))
}

#[cfg(test)]
mod tests {
    use cadaddy_doc::{Block, Circle, Common, Handle, Insert, Layer, Line};
    use cadaddy_geom::Vec3;

    use super::super::file::{IoHooks, set_io};
    use super::*;

    fn fake_plot(_: &Drawing, space: &Space, opts: &Value) -> std::result::Result<Vec<u8>, String> {
        // Same output as the layout tests' stand-in: whichever test installs first wins.
        Ok(format!("%PDF-1.4 fake {space:?} {opts}").into_bytes())
    }

    /// Install stand-in io hooks; true when they are the ones installed (the hooks are
    /// process-wide, and other tests install writers that always fail).
    fn our_hooks() -> bool {
        set_io(IoHooks {
            read: |_, _| Err("no reader in tests".into()),
            write: |d, name| Ok(if name == "probe.test" { b"exchange".to_vec() } else { format!("{name}:{}", d.model.len()).into_bytes() }),
            plot: Some(fake_plot),
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        io().is_some_and(|h| (h.write)(&Drawing::new_imperial(), "probe.test").is_ok_and(|b| b == b"exchange"))
    }

    fn session() -> Session {
        let mut s = Session::new();
        s.cmdline("line 0,0 100,0").unwrap();
        s.cmdline("").unwrap();
        s.cmdline("circle 50,25 20").unwrap();
        s
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("cadaddy-exchange-{}-{name}", std::process::id()))
    }

    #[test]
    fn export_writes_the_chosen_format_and_is_not_save_as() {
        let ours = our_hooks();
        let mut s = session();
        assert!(s.execute("export", &json!({})).is_err(), "a format or a path is required");
        assert!(s.execute("export", &json!({ "path": "x.txt" })).is_err());
        assert!(s.execute("export", &json!({ "format": "exe" })).is_err());
        if !ours {
            return;
        }
        let r = s.execute("export", &json!({ "format": ".SVG" })).unwrap();
        assert_eq!(r["format"], "svg");
        assert_eq!(base64_decode(r["data"].as_str().unwrap()).unwrap(), b"export.svg:2");
        let path = temp("out.png");
        let ps = path.to_string_lossy().to_string();
        let r = s.execute("export", &json!({ "path": ps })).unwrap();
        assert_eq!(r["format"], "png");
        assert_eq!(std::fs::read(&path).unwrap(), b"export.png:2");
        let _ = std::fs::remove_file(&path);
        let st = s.state().unwrap();
        assert!(st.path.is_none() && st.title == "Drawing1", "the drawing keeps its name");
    }

    fn line(a: (f64, f64), b: (f64, f64)) -> EntityKind {
        EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })
    }

    fn block(name: &str, r: f64) -> Arc<Block> {
        let mut b = Block::new(name);
        b.entities.push(Entity::new(Handle(0x100), EntityKind::Circle(Circle { center: Vec3::ZERO, radius: r })));
        Arc::new(b)
    }

    fn insert(name: &str) -> EntityKind {
        EntityKind::Insert(Insert {
            block: name.into(),
            insert: Vec3::ZERO,
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        })
    }

    #[test]
    fn a_second_pages_symbols_keep_their_own_blocks() {
        // Two imported pages each number their repeated symbols from PDF-SYM-1.
        let page = |r: f64| {
            let mut src = Drawing::new_imperial();
            src.blocks.insert("PDF-SYM-1".into(), block("PDF-SYM-1", r));
            src.add(&Space::Model, Common::default(), insert("PDF-SYM-1")).unwrap();
            src
        };
        let mut s = session();
        import_drawing(&mut s, &page(1.0), Vec2::new(0.0, 0.0), 1.0, "a.pdf").unwrap();
        import_drawing(&mut s, &page(2.0), Vec2::new(100.0, 0.0), 1.0, "m.pdf").unwrap();
        let d = s.doc().unwrap();
        let names: Vec<String> =
            d.model.iter().filter_map(|e| if let EntityKind::Insert(i) = &e.kind { Some(i.block.clone()) } else { None }).collect();
        assert_eq!(names, ["PDF-SYM-1", "PDF-SYM-2"]);
        let radius = |n: &str| match d.block(n).and_then(|b| b.entities.iter().next().map(|e| e.kind.clone())) {
            Some(EntityKind::Circle(c)) => c.radius,
            _ => 0.0,
        };
        assert_eq!((radius("PDF-SYM-1"), radius("PDF-SYM-2")), (1.0, 2.0), "the second page's symbol is its own");
    }

    #[test]
    fn import_brings_objects_with_their_layers_and_blocks() {
        let mut src = Drawing::new_imperial();
        src.layers.push(Layer::new("WALLS"));
        src.blocks.insert("PART".into(), block("PART", 1.0));
        src.blocks.insert("NEW".into(), block("NEW", 2.0));
        src.blocks.insert("*U1".into(), block("*U1", 3.0));
        let walls = Common { layer: "WALLS".into(), ..Common::default() };
        src.add(&Space::Model, walls, line((0.0, 0.0), (10.0, 0.0))).unwrap();
        for b in ["PART", "NEW", "*U1"] {
            src.add(&Space::Model, Common::default(), insert(b)).unwrap();
        }

        let mut s = session();
        s.doc_mut().unwrap().blocks.insert("PART".into(), block("PART", 5.0));
        s.doc_mut().unwrap().blocks.insert("*U1".into(), block("*U1", 6.0));
        let r = import_drawing(&mut s, &src, Vec2::new(100.0, 0.0), 2.0, "parts.dxf").unwrap();
        assert_eq!(r["imported"], 4);
        assert_eq!(r["message"], "4 objects imported from parts.dxf");
        let d = s.doc().unwrap();
        assert_eq!(d.model.len(), 6);
        assert!(d.layer("WALLS").is_some());
        let mut handles: Vec<Handle> = d.model.handles();
        handles.sort();
        handles.dedup();
        assert_eq!(handles.len(), 6, "imported objects get handles of their own");
        let imported: Vec<&Entity> = d.model.iter().skip(2).map(|e| &**e).collect();
        match &imported[0].kind {
            EntityKind::Line(l) => {
                assert_eq!((l.a.x, l.b.x), (100.0, 120.0), "scaled about the origin, then moved");
                assert_eq!(imported[0].common.layer, "WALLS");
            }
            k => panic!("expected the line, got {k:?}"),
        }
        let names: Vec<String> =
            imported.iter().filter_map(|e| if let EntityKind::Insert(i) = &e.kind { Some(i.block.clone()) } else { None }).collect();
        assert_eq!(names, ["PART", "NEW", "*U2"], "same-named blocks keep ours; generated ones get a new name");
        let radius = |n: &str| match d.block(n).and_then(|b| b.entities.iter().next().map(|e| e.kind.clone())) {
            Some(EntityKind::Circle(c)) => c.radius,
            _ => 0.0,
        };
        assert_eq!((radius("PART"), radius("NEW"), radius("*U1"), radius("*U2")), (5.0, 2.0, 6.0, 3.0));
        assert_eq!(s.selection().len(), 4);
        s.execute("undo", &json!({})).ok();

        // The JSON form checks its parameters before reading anything.
        our_hooks();
        for p in [json!({}), json!({ "data": "%%" }), json!({ "data": "", "scale": 0 }), json!({ "data": "", "at": "x" })] {
            assert!(s.execute("import", &p).is_err(), "{p}");
        }
    }

    #[test]
    fn preview_draws_the_sheet_as_it_plots() {
        let mut s = session();
        let r = s.execute("preview", &json!({ "width": 400 })).unwrap();
        assert_eq!((r["layout"].as_str(), r["width"].as_u64()), (Some("Model"), Some(400)));
        // Model space plots on ANSI A landscape in an imperial drawing.
        assert_eq!(r["height"], 309);
        let png = base64_decode(r["data"].as_str().unwrap()).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert_eq!(png.get(16..24), Some(&[0, 0, 1, 144, 0, 0, 1, 53][..]), "IHDR is 400 x 309");
        let r = s.execute("preview", &json!({ "layout": "layout1", "paper": "A4", "landscape": true, "width": 600 })).unwrap();
        assert_eq!((r["layout"].as_str(), r["width"].as_u64(), r["height"].as_u64()), (Some("Layout1"), Some(600), Some(424)));
        assert_eq!(r["paper"], "ISO A4 (210.00 x 297.00 MM)");
        assert!(s.execute("preview", &json!({ "layout": "Nope" })).is_err());
        assert!(s.execute("preview", &json!({ "paper": "Nope" })).is_err());
        for p in [json!({ "scale": -1, "fit": false }), json!({ "scale": 1e-300, "fit": false }), json!({ "width": -5 }), json!({ "width": 1e30 })] {
            let _ = s.execute("preview", &p);
        }
    }

    #[test]
    fn preview_applies_an_explicit_layout_scale() {
        let mut s = Session::new();
        s.execute("layout.set", &json!({ "name": "Layout1" })).unwrap();
        s.execute("line", &json!({ "points": [[1.0, 1.0], [5.0, 1.0]] })).unwrap();
        let png = |s: &mut Session, p: Value| s.execute("preview", &p).unwrap()["data"].as_str().unwrap_or_default().to_string();
        let default = png(&mut s, json!({ "layout": "Layout1", "width": 200 }));
        assert_eq!(png(&mut s, json!({ "layout": "Layout1", "width": 200, "fit": false, "scale": 1 })), default, "scale 1 is the 1:1 default");
        assert_ne!(png(&mut s, json!({ "layout": "Layout1", "width": 200, "fit": false, "scale": 0.5 })), default, "scale 0.5 is not 1:1");
    }

    #[test]
    fn pdfbook_collects_frames_into_one_pdf_per_row() {
        our_hooks();
        if io().and_then(|h| h.plot).is_none() {
            return;
        }
        let mut s = Session::new();
        // Row 1 (y = 0): A4, A3 landscape (drawn right to left); row 2 (y = 400): one A4; a stray rectangle.
        for c in ["pline 210,0 420,0 420,297 210,297 c", "pline 0,0 210,0 210,297 0,297 c", "pline 420,0 840,0 840,297 420,297 c"] {
            s.cmdline(c).unwrap();
            s.cmdline("").unwrap();
        }
        s.cmdline("pline 0,400 210,400 210,697 0,697 c").unwrap();
        s.cmdline("").unwrap();
        s.cmdline("pline 0,900 50,900 50,950 0,950 c").unwrap();
        s.cmdline("").unwrap();
        let r = s.execute("pdfbook", &json!({ "path": temp("a^b.pdf").to_string_lossy() }));
        let r = r.unwrap();
        let books = r["books"].as_array().unwrap();
        assert_eq!(books.len(), 2);
        assert_eq!(books[0]["pages"], 3);
        assert_eq!(books[1]["pages"], 1);
        let first = temp("a.pdf");
        let text = String::from_utf8(std::fs::read(&first).unwrap()).unwrap();
        let (a4, a3) = (text.find("ISO A4").unwrap(), text.find("ISO A3").unwrap());
        assert!(a4 < a3, "frames go left to right: {text}");
        assert!(text.contains("\"landscape\":true"));
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(temp("b.pdf"));
        // No frames: an error, not a panic.
        assert!(Session::new().execute("pdfbook", &json!({})).is_err());
    }

    #[test]
    fn publish_plots_every_sheet() {
        our_hooks();
        let mut s = session();
        if io().and_then(|h| h.plot).is_none() {
            return;
        }
        let r = s.execute("publish", &json!({})).unwrap();
        let sheets: Vec<&str> = r["sheets"].as_array().unwrap().iter().filter_map(|x| x["layout"].as_str()).collect();
        assert_eq!(sheets, ["Model", "Layout1", "Layout2"]);
        let base = temp("set.pdf");
        let r = s.execute("publish", &json!({ "path": base.to_string_lossy(), "layouts": ["layout2", "MODEL"] })).unwrap();
        for (sheet, name) in r["sheets"].as_array().unwrap().iter().zip(["Layout2", "Model"]) {
            let path = temp(&format!("set-{name}.pdf"));
            assert_eq!(sheet["path"].as_str(), Some(path.to_string_lossy().as_ref()));
            let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
            assert!(text.starts_with("%PDF") && text.contains(if name == "Model" { "Model" } else { "Paper(\"Layout2\")" }));
            let _ = std::fs::remove_file(&path);
        }
        assert!(r["message"].as_str().unwrap().starts_with("Published 2 sheet(s)"));
        for p in [json!({ "layouts": [] }), json!({ "layouts": ["Nope"] }), json!({ "layouts": "Layout1" }), json!({ "layouts": [1] })] {
            assert!(s.execute("publish", &p).is_err(), "{p}");
        }
    }

    #[test]
    fn share_says_what_it_needs() {
        let mut s = session();
        let e = s.execute(&resolve_alias("share"), &Value::Null).unwrap_err().to_string();
        assert!(e.contains("online sharing service"), "{e}");
    }

    #[test]
    fn attach_picks_the_reference_by_file_type() {
        let mut s = session();
        let dir = std::env::temp_dir().join(format!("cadaddy-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("photo.png");
        let r = cadaddy_render::images::Raster::new(4, 2, vec![200; 32]).unwrap();
        std::fs::write(&png, r.encode_png().unwrap()).unwrap();
        let out = s.execute("attach", &json!({ "path": png.to_string_lossy(), "at": [10, 5], "scale": 8 })).unwrap();
        assert_eq!(out["pixels"], json!([4, 2]));
        let h = cadaddy_doc::Handle::parse_hex(out["handle"].as_str().unwrap()).unwrap();
        let EntityKind::Image(im) = &s.doc().unwrap().entity(h).unwrap().kind else { panic!("not an image") };
        // 8 units wide, 4 high (square pixels), lower-left corner at the point.
        assert!((im.u.x * im.size.x - 8.0).abs() < 1e-9 && (im.v.y * im.size.y - 4.0).abs() < 1e-9, "{im:?}");
        assert_eq!((im.insert.x, im.insert.y, im.name.as_str()), (10.0, 5.0, "photo"));
        for (p, says) in [("plan.pdf", "pdfattach"), ("a.dgn", "DGN reader"), ("notes.txt", "can't be attached")] {
            let e = s.execute("attach", &json!({ "path": p })).unwrap_err().to_string();
            assert!(e.contains(says), "{p}: {e}");
        }
        assert!(s.execute("imageattach", &json!({ "path": dir.join("missing.png").to_string_lossy() })).is_err());
        assert!(s.execute("imageattach", &json!({ "path": png.to_string_lossy(), "scale": 0 })).is_err());
        // Beside a saved drawing the image is stored relative to its folder; pathType full keeps it whole.
        std::fs::create_dir_all(dir.join("pics")).unwrap();
        let pic = dir.join("pics").join("logo.png");
        std::fs::copy(&png, &pic).unwrap();
        s.state_mut().unwrap().path = Some(dir.join("host.dxf").to_string_lossy().into_owned());
        let rel = s.execute("imageattach", &json!({ "path": pic.to_string_lossy() })).unwrap();
        assert_eq!(rel["path"].as_str(), Some(std::path::Path::new("pics").join("logo.png").to_string_lossy().as_ref()), "{rel}");
        let full = s.execute("imageattach", &json!({ "path": pic.to_string_lossy(), "pathType": "full" })).unwrap();
        assert_eq!(full["path"].as_str(), Some(pic.to_string_lossy().as_ref()));
        assert!(s.execute("imageattach", &json!({ "path": pic.to_string_lossy(), "pathType": "none" })).is_err());
        s.state_mut().unwrap().path = None;
        // Typed: a wrong name is asked again; then point, scale and rotation.
        let before = s.doc().unwrap().entity_count();
        for line in ["imageattach", "nope.png", &png.to_string_lossy(), "1,1", "2", "90"] {
            s.cmdline(line).unwrap();
        }
        assert!(s.running.is_none(), "{}", s.prompt_text());
        assert!(s.log.iter().any(|l| l.contains("nope.png can't be read")), "{:?}", s.log);
        assert_eq!(s.doc().unwrap().entity_count(), before + 1);
        // Typed ATTACH: the file, then IMAGEATTACH's own prompts.
        s.cmdline("attach").unwrap();
        s.cmdline(&png.to_string_lossy()).unwrap();
        assert!(s.prompt_text().contains("insertion point"), "{}", s.prompt_text());
        for line in ["2,2", "3", "0"] {
            s.cmdline(line).unwrap();
        }
        assert!(s.running.is_none(), "{}", s.prompt_text());
        assert_eq!(s.doc().unwrap().entity_count(), before + 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// PDF images of a drawing with no file yet live in the session's temp folder; saving the
    /// drawing copies them into "<drawing name> images" next to it and points the IMAGE objects
    /// there, so the saved drawing never refers to a temp file (and never to the PDF's folder).
    #[test]
    fn save_moves_session_images_next_to_the_drawing() {
        let a = super::super::file::session_image_folder("Sheet A").unwrap();
        let b = super::super::file::session_image_folder("Sheet A").unwrap();
        assert_ne!(a, b, "each import gets its own folder");
        assert!(a.starts_with(std::env::temp_dir()) && a.to_string_lossy().contains("Sheet A images"), "{a:?}");
        if !our_hooks() {
            return;
        }
        std::fs::create_dir_all(&a).unwrap();
        let png = a.join("Sheet A-p1-1.png");
        std::fs::write(&png, b"first image").unwrap();
        let mut s = session();
        let image = |path: &std::path::Path| {
            EntityKind::Image(Box::new(cadaddy_doc::Image { path: path.to_string_lossy().to_string(), ..Default::default() }))
        };
        let h1 = s.doc_mut().unwrap().add(&Space::Model, Common::default(), image(&png)).unwrap();
        let h2 = s.doc_mut().unwrap().add(&Space::Model, Common::default(), image(&png)).unwrap();
        // An image the user attached from elsewhere is left alone.
        let own = temp("own.png");
        std::fs::write(&own, b"own").unwrap();
        let h3 = s.doc_mut().unwrap().add(&Space::Model, Common::default(), image(&own)).unwrap();
        // A different file of the same name already sits in the target folder.
        let job = temp("job");
        let target = job.join("Plan A images");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("Sheet A-p1-1.png"), b"someone else's").unwrap();
        let drawing = job.join("Plan A.dxf");
        s.execute("saveas", &json!({ "path": drawing.to_string_lossy() })).unwrap();
        let path_of = |s: &Session, h| match &s.doc().unwrap().entity(h).unwrap().kind {
            EntityKind::Image(i) => i.path.clone(),
            _ => String::new(),
        };
        let moved = target.join("Sheet A-p1-1-2.png");
        assert_eq!(path_of(&s, h1), moved.to_string_lossy(), "the clash gets the next free name");
        assert_eq!(path_of(&s, h2), moved.to_string_lossy(), "the same file is copied once");
        assert_eq!(std::fs::read(&moved).unwrap(), b"first image");
        assert_eq!(std::fs::read(target.join("Sheet A-p1-1.png")).unwrap(), b"someone else's", "the other file is kept");
        assert_eq!(path_of(&s, h3), own.to_string_lossy());
        assert!(!s.state().unwrap().is_dirty(), "the saved drawing is the one with the new paths");
        // Nothing left to move on the next save.
        s.execute("qsave", &json!({})).unwrap();
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&job);
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_file(&own);
    }

    /// Q6498: a reading of a sheet of several scales stands against its plans' scale when a plan
    /// view prints it, or a scale note gave it that no other view prints; an elevation's note
    /// (Q6396), or a scale measured off the dimension strings that no plan prints, is read again.
    #[test]
    fn a_reading_stands_when_it_is_the_plans_or_a_note_no_other_view_prints() {
        let view = cadaddy_mepfix::sheet_facts::ViewTitle {
            number: None,
            title: "ENLARGED PLAN".into(),
            scale_text: Some("1/2\" = 1'-0\"".into()),
            not_to_scale: false,
            at: [0.0, 0.0],
            region: None,
        };
        // Two enlarged plans at 1/2" beside a floor plan whose 1/4" note is in the title block,
        // and an elevation at 3/4".
        let sc = cadaddy_mepfix::sheet_facts::SheetScales { plans: 0.5, view, plan_views: vec![0.5], other_views: vec![0.75], weighed: false };
        assert!(reading_stands(&sc, 0.25, "scale note 1/4\" = 1'-0\""), "the title block's note, no other view's");
        assert!(reading_stands(&sc, 0.25, "option"));
        assert!(reading_stands(&sc, 0.5, "dimension strings: 9 of 10 measured agree on 24x"), "a plan's scale");
        assert!(!reading_stands(&sc, 0.75, "scale note 3/4\" = 1'-0\""), "the elevation's note");
        assert!(!reading_stands(&sc, 0.791, "dimension strings: 4 of 5 measured agree on 15.17x"), "a guess no plan prints");
        // Q6854: every plan view weighed (a 3/8" plan with a 1/2" enlarged plan and a 1/8"
        // overview beside it): a reading at the enlarged plan's note is read again at the plans'.
        let weighed = cadaddy_mepfix::sheet_facts::SheetScales { plans: 0.375, plan_views: vec![0.375, 0.5, 0.125], weighed: true, ..sc };
        assert!(!reading_stands(&weighed, 0.5, "scale note 1/2\" = 1'-0\""), "the enlarged plan's note");
        assert!(!reading_stands(&weighed, 0.125, "scale note 1/8\" = 1'-0\""), "the overview's note");
        assert!(reading_stands(&weighed, 0.25, "scale note 1/4\" = 1'-0\""), "the title block's note, no view's");
    }
}
