//! System variables: session settings plus drawing header variables, by name.

use serde_json::{Value, json};

use crate::{EngineError, Result, Session};

mod table;

const SESSION_VARS: &[&str] = &[
    "OSMODE",
    "3DOSMODE",
    "UCSDETECT",
    "OSNAPHATCH",
    "ANNOAUTOSCALE",
    "ORTHOMODE",
    "POLARMODE",
    "POLARANG",
    "POLARADDANG",
    "POLARDIST",
    "SNAPTYPE",
    "AUTOSNAP",
    "QNEWTEMPLATE",
    "GRIDMODE",
    "SNAPMODE",
    "SNAPSTYL",
    "SNAPISOPAIR",
    "SNAPUNIT",
    "GRIDUNIT",
    "UNDOCTL",
    "UNDOMARKS",
    "GRIDMAJOR",
    "DYNDIGRIP",
    "DYNDIVIS",
    "DYNMODE",
    "DYNPIFORMAT",
    "DYNPICOORDS",
    "DYNPROMPT",
    "LWDISPLAY",
    "PLOTTRANSPARENCYOVERRIDE",
    "SELECTSIMILARMODE",
    "NAVVCUBEDISPLAY",
    "NAVVCUBELOCATION",
    "NAVVCUBESIZE",
    "NAVVCUBEOPACITY",
    "NAVVCUBEORIENT",
    "NAVSWHEELSIZEBIG",
    "NAVSWHEELOPACITYBIG",
    "OBJECTISOLATIONMODE",
    "QPMODE",
    "HIGHLIGHT",
    "SELECTIONEFFECT",
    "SELECTIONPREVIEW",
    "MEASURELABELS",
    "PREVIEWEFFECT",
    "PREVIEWFILTER",
    "GRIPS",
    "GRIPOBJLIMIT",
    "SELECTIONAREA",
    "WINDOWAREACOLOR",
    "CROSSINGAREACOLOR",
    "SELECTIONAREAOPACITY",
    "PICKBOX",
    "APERTURE",
    "PICKFIRST",
    "ACADLSPASDOC",
    "SECURELOAD",
    "TRUSTEDPATHS",
    "PICKADD",
    "FILEDIA",
    "CMDECHO",
    "EXPERT",
    "ATTDIA",
    "SELECTIONCYCLING",
    "NAVBARDISPLAY",
    "WSCURRENT",
    "PICKDRAG",
    "PICKSTYLE",
    "GROUPDISPLAYMODE",
    "GRIPSIZE",
    "CURSORSIZE",
    "DYNRESMODE",
    "DYNRESFPS",
    "MAXARRAY",
    "ZOOMFACTOR",
    "MEASUREINIT",
    "LASTPOINT",
    "FONTALT",
    "FONTFALLBACK",
    "SAVETIME",
    "SAVEFILEPATH",
    "AUDITCTL",
    "DWGCOPY",
    "ACTIVITYLOG",
    "DCTMAIN",
    "DCTCUST",
    "ISAVEBAK",
];

pub fn get(s: &Session, name: &str) -> Option<Value> {
    let n = name.trim().to_ascii_uppercase();
    let st = &s.settings;
    let v = match n.as_str() {
        "OSMODE" => json!(st.osmode),
        "3DOSMODE" => json!(st.osmode3),
        "UCSDETECT" => json!(i32::from(st.ducs)),
        "OSNAPHATCH" => json!(i32::from(st.osnaphatch)),
        // AutoCAD's values: positive on, negative off (4 = every annotative object).
        "ANNOAUTOSCALE" => json!(if st.annoautoscale { 4 } else { -4 }),
        // Paper units per drawing unit of the current annotation scale (1:50 → 0.02).
        "CANNOSCALEVALUE" => json!(1.0 / s.doc().ok()?.current_anno_scale().factor()),
        "ORTHOMODE" => json!(i32::from(st.orthomode)),
        "POLARMODE" => json!(st.polar_flags),
        "POLARADDANG" => json!(format_angle_list(&st.polaraddang)),
        "POLARDIST" => json!(st.polardist),
        "SNAPTYPE" => json!(i32::from(st.polarsnap)),
        // Marker, tooltip and tracking tooltip always on (1 + 4 + 32); polar 8, tracking 16.
        "AUTOSNAP" => json!(37 + 8 * u32::from(st.polarmode) + 16 * u32::from(st.otrack)),
        "POLARANG" => json!(st.polarang.to_degrees()),
        "GRIDMODE" => json!(i32::from(st.gridmode)),
        "SNAPMODE" => json!(i32::from(st.snapmode)),
        "SNAPSTYL" => json!(i32::from(st.isodraft)),
        "SNAPISOPAIR" => json!(st.isoplane.index()),
        "SNAPUNIT" | "GRIDUNIT" => {
            let settings = s.drafting_settings();
            let unit = if n == "SNAPUNIT" { settings.snapunit } else { settings.gridunit };
            json!([unit.x, unit.y])
        }
        "GRIDMAJOR" => json!(st.gridmajor),
        "DYNDIGRIP" => json!(st.dyndigrip),
        "DYNDIVIS" => json!(st.dyndivis),
        "DYNMODE" => json!(i32::from(st.dynmode)),
        "DYNPIFORMAT" => json!(i32::from(st.dynpi_cartesian)),
        "DYNPICOORDS" => json!(i32::from(st.dynpi_absolute)),
        "DYNPROMPT" => json!(i32::from(st.dynprompt)),
        "LWDISPLAY" => json!(i32::from(st.lwdisplay)),
        "PLOTTRANSPARENCYOVERRIDE" => json!(st.plot_transparency_override),
        "SELECTSIMILARMODE" => json!(st.selectsimilarmode),
        "NAVVCUBEDISPLAY" => json!(st.navvcube_display),
        "NAVVCUBELOCATION" => json!(st.navvcube_location),
        "NAVVCUBESIZE" => json!(st.navvcube_size),
        "NAVVCUBEOPACITY" => json!(st.navvcube_opacity),
        "NAVVCUBEORIENT" => json!(st.navvcube_orient),
        "NAVSWHEELSIZEBIG" => json!(st.navswheel_size),
        "NAVSWHEELOPACITYBIG" => json!(st.navswheel_opacity),
        // Isolation is temporary: hidden objects show again when the drawing is reopened.
        "OBJECTISOLATIONMODE" => json!(st.objectisolationmode),
        "QPMODE" => json!(i32::from(st.qpmode)),
        "HIGHLIGHT" => json!(i32::from(st.highlight)),
        "SELECTIONEFFECT" => json!(st.selectioneffect),
        "SELECTIONPREVIEW" => json!(st.selectionpreview),
        "MEASURELABELS" => json!(st.measurelabels),
        "PREVIEWEFFECT" => json!(st.previeweffect),
        "PREVIEWFILTER" => json!(st.previewfilter),
        "GRIPS" => json!(st.grips),
        "GRIPOBJLIMIT" => json!(st.gripobjlimit),
        "SELECTIONAREA" => json!(i32::from(st.selectionarea)),
        "WINDOWAREACOLOR" => json!(st.windowareacolor),
        "CROSSINGAREACOLOR" => json!(st.crossingareacolor),
        "SELECTIONAREAOPACITY" => json!(st.selectionareaopacity),
        "PICKBOX" => json!(st.pickbox),
        "APERTURE" => json!(st.aperture),
        "PICKFIRST" => json!(i32::from(st.pickfirst)),
        "ACADLSPASDOC" => json!(i32::from(st.acadlspasdoc)),
        "SECURELOAD" => json!(st.secureload),
        "TRUSTEDPATHS" => json!(st.trustedpaths),
        "PICKADD" => json!(i32::from(st.pickadd)),
        "FILEDIA" => json!(st.filedia),
        "CMDECHO" => json!(st.cmdecho),
        "EXPERT" => json!(st.expert),
        "ATTDIA" => json!(st.attdia),
        "SELECTIONCYCLING" => json!(st.selectioncycling),
        "NAVBARDISPLAY" => json!(i32::from(st.navbardisplay)),
        "WSCURRENT" => json!(st.wscurrent),
        "PICKDRAG" => json!(i32::from(st.pickdrag) * 2),
        "PICKSTYLE" => json!(st.pickstyle),
        "GROUPDISPLAYMODE" => json!(st.groupdisplaymode),
        "GRIPSIZE" => json!(st.gripsize),
        "CURSORSIZE" => json!(st.cursorsize),
        "DYNRESMODE" => json!(i32::from(st.dynres)),
        "DYNRESFPS" => json!(st.dynres_fps),
        "MAXARRAY" => json!(st.maxarray),
        "MEASUREINIT" => json!(i32::from(st.measureinit)),
        "ZOOMFACTOR" => json!(st.zoomfactor),
        "LASTPOINT" => json!([s.last_point.x, s.last_point.y, 0.0]),
        // Held in radians (`$ANGBASE` in DXF is in degrees); reported in degrees, like POLARANG.
        "ANGBASE" => json!(s.doc().ok()?.header.f64("ANGBASE", 0.0).to_degrees()),
        "CONSTRAINTINFER" => json!(i32::from(s.doc().ok()?.parametric.settings.infer)),
        // Text, as AutoCAD reads it back; the header keeps the index (and CECOLOR_RGB) for DXF.
        "CECOLOR" => json!(crate::cmd::current_color_value(s.doc().ok()?)),
        "CONSTRAINTNAMEFORMAT" => json!(s.doc().ok()?.parametric.settings.name_format),
        // Process-wide font substitution (profile settings, not saved in the drawing).
        "FONTALT" => json!(cadaddy_fonts::ttf::font_alt()),
        "FONTFALLBACK" => json!(cadaddy_fonts::ttf::fallback_fonts()),
        // Autosave (profile settings too).
        "SAVETIME" => json!(crate::autosave::savetime()),
        "SAVEFILEPATH" => json!(crate::autosave::savefilepath()),
        "AUDITCTL" => json!(i32::from(crate::audit::auditctl())),
        // Saving a .cdy file also writes a DWG copy (a profile setting).
        "DWGCOPY" => json!(i32::from(crate::cmd::file::dwg_copy())),
        "ACTIVITYLOG" => json!(i32::from(crate::activity::enabled())),
        // Spelling dictionaries: the drawing's main one (American English ships; other languages
        // are downloads) and the user's file.
        "DCTMAIN" => json!(s.doc().map_or_else(|_| crate::cmd::spell::MAIN_CODE.to_string(), crate::cmd::spell::main_code)),
        "DCTCUST" => json!(crate::cmd::spell::dctcust()),
        "SUNSTATUS" => json!(i32::from(s.doc().ok()?.sun.on)),
        "RENDEREXPOSURE" => json!(s.doc().ok()?.sun.exposure),
        "ISAVEBAK" => json!(i32::from(crate::autosave::isavebak())),
        "CMDNAMES" => json!(s.running.as_ref().map(|r| r.id.to_ascii_uppercase()).unwrap_or_default()),
        // A drawing not saved yet is named as AutoCAD names it, "Drawing1.dwg".
        "DWGNAME" => json!(
            s.state()
                .map(|d| if d.path.is_none() && !d.title.contains('.') { format!("{}.dwg", d.title) } else { d.title.clone() })
                .unwrap_or_default()
        ),
        // The drawing's folder with its trailing separator; Documents before it is saved.
        "DWGPREFIX" => json!(s.state().ok().map(|d| dwg_prefix(d.path.as_deref())).unwrap_or_default()),
        "DWGTITLED" => json!(i32::from(s.state().is_ok_and(|d| d.path.is_some()))),
        "DBMOD" => json!(s.state().map(|d| i32::from(d.is_dirty())).unwrap_or(0)),
        "BLOCKEDITOR" => json!(i32::from(s.state().is_ok_and(|d| d.block_edit.is_some()))),
        // The template NEW/QNEW start from (a profile setting, like FONTALT; "" = none).
        "QNEWTEMPLATE" => json!(crate::cmd::file::qnew_template()),
        "CTAB" => json!(s.state().map(|d| d.space.tab_name().to_string()).unwrap_or_default()),
        // UNDO state of the drawing: Control/Auto/group bits and the number of marks.
        "UNDOCTL" => json!(s.state().ok()?.undo_ctl.bits()),
        "UNDOMARKS" => json!(s.state().ok()?.undo_marks()),
        "VIEWCTR" => {
            let v = s.state().ok()?.view();
            json!([v.center.x, v.center.y, 0.0])
        }
        "VIEWSIZE" => json!(s.state().ok()?.view().height),
        "EXTMIN" | "EXTMAX" => {
            let d = s.doc().ok()?;
            let e = d.extents(&s.space());
            let p = if n == "EXTMIN" { e.min } else { e.max };
            json!([p.x, p.y, 0.0])
        }
        _ => {
            if let Some(v) = table::get(s, &n) {
                return Some(v);
            }
            let d = s.doc().ok()?;
            match d.header.get(&n) {
                Some(h) => serde_json::to_value(h).ok()?,
                // A dimension variable the header doesn't carry reads from the current style.
                // Variables CADaddy reads with a default when the drawing doesn't set them.
                None if let Some(v) = header_default(&n) => v,
                None => {
                    let field = cadaddy_doc::DIMVARS.iter().find(|(v, _)| *v == n)?.1;
                    let st = d.dim_style(&d.header.str("DIMSTYLE", "Standard"))?;
                    serde_json::to_value(st).ok()?.get(field)?.clone()
                }
            }
        }
    };
    Some(v)
}

/// Drawing variables that are read with a default when the header doesn't carry them, so they
/// can be typed by name and read with GETVAR before anything sets them.
/// Header variables CADaddy reads (so SETVAR may set them) though no table above describes them:
/// every `header.*("NAME")` read in the code.
const READ_HEADER_VARS: &[&str] = &[
    "ACADVER",
    "ANGBASE",
    "ANGDIR",
    "ANNOALLVISIBLE",
    "ARRAYASSOCIATIVITY",
    "ATTMODE",
    "ATTREQ",
    "AUNITS",
    "AUPREC",
    "CANNOSCALE",
    "CECOLOR",
    "CECOLOR_RGB",
    "CELTYPE",
    "CELWEIGHT",
    "CENTEREXE",
    "CHAMFERA",
    "CHAMFERB",
    "CHAMFERC",
    "CHAMFERD",
    "CHAMMODE",
    "CIRCLERAD",
    "CLAYER",
    "CMLEADERSTYLE",
    "CMLJUST",
    "CMLSCALE",
    "CMLSTYLE",
    "CPLOTSTYLE",
    "CTABLESTYLE",
    "DGNOSNAP",
    "DIMASSOC",
    "DIMCLRD",
    "DIMDSEP",
    "DIMJOGANG",
    "DIMSCALE",
    "DIMSTYLE",
    "DIMTXT",
    "DONUTID",
    "DONUTOD",
    "DWFOSNAP",
    "DWGCODEPAGE",
    "EDGEMODE",
    "FILLETRAD",
    "FILLMODE",
    "FONTALT",
    "GRIDUNIT",
    "HANDSEED",
    "HPANG",
    "HPANNOTATIVE",
    "HPASSOC",
    "HPDLGMODE",
    "HPGAPTOL",
    "HPISLANDDETECTION",
    "HPNAME",
    "HPORIGIN",
    "HPORIGINMODE",
    "HPSCALE",
    "HPSEPARATE",
    "IMAGEFRAME",
    "INSBASE",
    "INSNAME",
    "INSUNITS",
    "LIMMAX",
    "LIMMIN",
    "LTSCALE",
    "LUNITS",
    "LUPREC",
    "LWDEFAULT",
    "MEASUREMENT",
    "OFFSETDIST",
    "OFFSETERASE",
    "OFFSETLAYER",
    "PDFOSNAP",
    "PDMODE",
    "PDSIZE",
    "POLYSIDES",
    "PROJMODE",
    "PSLTSCALE",
    "REVCLOUDARCLEN",
    "SETBYLAYERMODE",
    "SNAPANG",
    "SNAPBASE",
    "SNAPSTYL",
    "SNAPUNIT",
    "SPLINESEGS",
    "SPLKNOTS",
    "STEPSIZE",
    "STEPSPERSEC",
    "TEXTFILL",
    "TEXTSIZE",
    "TEXTSTYLE",
    "TRIMEXTENDMODE",
    "TRIMMODE",
    "WIPEOUTFRAME",
    "XCLIPFRAME",
];

/// ATTREQ is an integer (AutoCAD returns 1, not 1.0); USERI1–5, USERR1–5 and USERS1–5 are the
/// variables LISP routines keep their own values in.
fn header_default(n: &str) -> Option<Value> {
    match n {
        "HPGAPTOL" => Some(json!(0.0)),
        // What SETBYLAYER changes: 1 linetype, 2 lineweight, 4 material, 8 colour, 16 plot style,
        // 32 ByBlock to ByLayer too, 64 inside blocks, 128 transparency (default: all).
        "SETBYLAYERMODE" => Some(json!(255)),
        // 3DWALK / 3DFLY: drawing units a step takes, and steps a second.
        "STEPSIZE" => Some(json!(6.0)),
        "STEPSPERSEC" => Some(json!(2.0)),
        "ATTREQ" => Some(json!(1)),
        "USERI1" | "USERI2" | "USERI3" | "USERI4" | "USERI5" => Some(json!(0)),
        "USERR1" | "USERR2" | "USERR3" | "USERR4" | "USERR5" => Some(json!(0.0)),
        "USERS1" | "USERS2" | "USERS3" | "USERS4" | "USERS5" => Some(json!("")),
        // The base relative hyperlinks resolve against ("": the drawing's folder).
        "HYPERLINKBASE" => Some(json!("")),
        // The material new objects get (MATERIALASSIGN's default).
        "CMATERIAL" => Some(json!("ByLayer")),
        // Rendered views' sun on/off and exposure, kept with the drawing's sun.
        "SUNSTATUS" => Some(json!(1)),
        // Layer notification: evaluate new xref layers; report them on plot, open, xref load and
        // layer state restore.
        "LAYEREVAL" => Some(json!(1)),
        "LAYERNOTIFY" => Some(json!(15)),
        // The geographic marker and north arrow shown (GEOGRAPHICLOCATION).
        "GEOMARKERVISIBILITY" => Some(json!(1)),
        "RENDEREXPOSURE" => Some(json!(0.0)),
        // The layer new dimensions go on ("." the current layer); the DIM command's Layer option.
        "DIMLAYER" => Some(json!(".")),
        _ => None,
    }
}

/// An on-off switch: 0 or 1 (or a boolean); 2, -1 and the like are refused.
fn as_bool(v: &Value) -> Option<bool> {
    v.as_bool().or_else(|| as_i(v).filter(|i| (0..=1).contains(i)).map(|i| i == 1))
}
/// QPMODE is -1/0 (off), 1 or 2 (on) in AutoCAD; booleans work too.
/// A whole number from `lo` to `hi`, as a small setting.
fn in_range(v: &Value, lo: i64, hi: i64) -> Option<u8> {
    as_i(v).filter(|i| (lo..=hi).contains(i)).and_then(|i| u8::try_from(i).ok())
}

fn as_i(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_bool().map(i64::from)).or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}
/// A whole number from 0 to `max` (a mode or a small bitcode).
fn small(v: &Value, max: u8) -> Option<u8> {
    as_i(v).filter(|n| (0..=i64::from(max)).contains(n)).and_then(|n| u8::try_from(n).ok())
}
fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(crate::units::parse_distance)).filter(|f| f.is_finite())
}
/// A refusal that says what variable `n` takes: "OSMODE must be a whole number from 0 to 32767.".
fn refuse(n: &str, allowed: &str) -> EngineError {
    EngineError::BadParams { cmd: "setvar".into(), msg: format!("{n} must be {allowed}.") }
}

/// A bitcode from 0 to `max`, whole (a number or typed digits).
fn bitcode(v: &Value, max: u32) -> Option<u32> {
    as_i(v).filter(|m| (0..=i64::from(max)).contains(m)).and_then(|m| u32::try_from(m).ok())
}

/// Angles are kept to the size of the largest coordinate (in degrees); 1e300 would wrap to noise.
const ANGLE_ALLOWED: &str = "an angle from -1e12 to 1e12 degrees";

/// Whether angle `a` (radians) is finite and within [`ANGLE_ALLOWED`].
pub(crate) fn finite_angle(a: f64) -> bool {
    a.is_finite() && a.to_degrees().abs() <= Bound::LARGEST
}

/// The characters a file name or folder can't hold (Windows' rule, which drawings travel to).
const BAD_PATH_CHARS: &[char] = &['<', '>', '|', '*', '?', '"'];

/// A file, folder or program name (FONTALT, SAVEFILEPATH, DCTCUST, MTEXTED…): text of up to 4096
/// characters with no `< > | * ? "` or control character; "" clears it.
pub(crate) fn file_text<'a>(n: &str, v: &'a Value) -> Result<&'a str> {
    let allowed = "a file or folder name (no < > | * ? \" or control characters), or \"\" for none";
    let t = v.as_str().ok_or_else(|| refuse(n, allowed))?;
    let bad = t.chars().count() > 4096 || t.chars().any(|c| c.is_control() || BAD_PATH_CHARS.contains(&c));
    if bad { Err(refuse(n, allowed)) } else { Ok(t) }
}

/// What a dimension variable takes beyond its style field's type, and the value to keep: on-off
/// switches 0 or 1 (2 and -1 refused, as AutoCAD), colours an index 0-256,
/// arrowheads a built-in arrowhead or a block of the drawing ("" or "." closed filled), DIMDSEP
/// one character.
fn dimvar_value(d: &cadaddy_doc::Drawing, n: &str, field: &str, v: &Value) -> Result<Value> {
    match field {
        "arrowBlock" | "arrowBlock1" | "arrowBlock2" | "leaderArrowBlock" => {
            let allowed = "a built-in arrowhead (_DOT, _ARCHTICK, _OPEN, _NONE…), a block of the drawing, or \"\" or . for closed filled";
            let t = v.as_str().map(str::trim).ok_or_else(|| refuse(n, allowed))?;
            if t.is_empty() || t == "." {
                return Ok(json!(""));
            }
            if crate::cmd::names::is_valid(t) && cadaddy_render::Arrowhead::is_known(t) {
                return Ok(json!(t));
            }
            let block = d.block(t).filter(|b| !b.name.starts_with('*')).map(|b| b.name.clone());
            block.map(Value::String).ok_or_else(|| refuse(n, allowed))
        }
        "decimalSeparator" => {
            let one = v.as_str().filter(|t| t.chars().count() == 1 && !t.chars().any(|c| c.is_control() || c.is_whitespace()));
            one.map(|t| json!(t)).ok_or_else(|| refuse(n, "one character, such as . or ,"))
        }
        _ => match serde_json::to_value(cadaddy_doc::DimStyle::default()).ok().and_then(|st| st.get(field).cloned()) {
            Some(Value::Bool(_)) => as_bool(v).map(|b| json!(i32::from(b))).ok_or_else(|| refuse(n, "0 (off) or 1 (on)")),
            // A colour variable holds an index, as AutoCAD's (DIMSTYLE takes names and true colours).
            Some(Value::Object(_)) if !v.is_object() => match as_i(v).filter(|i| (0..=256).contains(i)) {
                Some(i) => Ok(json!(i)),
                None => Err(refuse(n, "a colour number: 0 ByBlock, 1 to 255 or 256 ByLayer")),
            },
            _ => Ok(v.clone()),
        },
    }
}

/// DWGPREFIX: everything up to the last path separator of `path`, or the current folder.
pub(crate) fn dwg_prefix(path: Option<&str>) -> String {
    if let Some(p) = path
        && let Some(i) = p.rfind(['/', '\\'])
    {
        return p.get(..=i).unwrap_or_default().to_string();
    }
    // Unsaved: the user's Documents folder, as AutoCAD (never the program's working folder,
    // which is a system folder when started from the Start menu).
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from);
    let docs = home.map(|h| h.join("Documents")).filter(|d| d.is_dir());
    let mut dir = docs.or_else(|| std::env::current_dir().ok()).map(|d| d.display().to_string()).unwrap_or_default();
    if !dir.is_empty() && !dir.ends_with(['/', '\\']) {
        dir.push(std::path::MAIN_SEPARATOR);
    }
    dir
}

fn as_pt(v: &Value) -> Option<cadaddy_geom::Vec2> {
    crate::cmd::point_value(v).or_else(|| as_f64(v).map(|f| cadaddy_geom::Vec2::new(f, f)))
}

/// Variables `get` reports from session or drawing state that `set` can't change.
const READ_ONLY: &[&str] = &[
    "CMDNAMES",
    "DWGNAME",
    "DWGPREFIX",
    "DWGTITLED",
    "DBMOD",
    "BLOCKEDITOR",
    "CTAB",
    "LASTPOINT",
    "AREA",
    "PERIMETER",
    "DISTANCE",
    "VIEWCTR",
    "VIEWSIZE",
    "EXTMIN",
    "EXTMAX",
    "UNDOCTL",
    "UNDOMARKS",
    "ACADVER",
    "FINGERPRINTGUID",
    "VERSIONGUID",
];

pub fn is_read_only(name: &str) -> bool {
    READ_ONLY.iter().any(|r| r.eq_ignore_ascii_case(name.trim())) || table::is_read_only(&name.trim().to_ascii_uppercase())
}

/// POLARADDANG as typed: up to ten angles in degrees separated by `;` (radians out); `None` when
/// any is not a number or there are too many.
pub fn parse_angle_list(text: &str) -> Option<Vec<f64>> {
    let angles: Option<Vec<f64>> =
        text.split(';').map(str::trim).filter(|t| !t.is_empty()).map(|t| t.parse::<f64>().ok().filter(|a| a.is_finite())).collect();
    Some(angles.filter(|a| a.len() <= 10)?.into_iter().map(f64::to_radians).collect())
}

/// POLARADDANG as shown: degrees separated by `;`.
pub fn format_angle_list(angles: &[f64]) -> String {
    angles.iter().map(|a| format!("{}", (a.to_degrees() * 1e6).round() / 1e6)).collect::<Vec<_>>().join(";")
}

/// The lineweights AutoCAD has, in hundredths of a millimetre.
const LINEWEIGHT_CODES: [i64; 24] = [0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211];

/// How a numeric variable's value is bounded.
#[derive(Clone, Copy)]
enum Bound {
    /// A whole number from the first to the second.
    Whole(i64, i64),
    /// A number from the first to the second.
    Between(f64, f64),
    /// A number greater than 0 (and at most [`Bound::LARGEST`]).
    Positive,
}

impl Bound {
    /// The largest coordinate or size a value may be (the export limit).
    const LARGEST: f64 = 1e12;
    /// A number of 0 or more.
    const NONNEGATIVE: Bound = Bound::Between(0.0, Bound::LARGEST);
}

/// AutoCAD's ranges for the numeric variables that have one (SETVAR refuses the rest with its
/// own message: "Requires an integer value between 0 and 8.").
const RANGES: &[(&str, Bound)] = &[
    ("ANGDIR", Bound::Whole(0, 1)),
    ("ANNOALLVISIBLE", Bound::Whole(0, 1)),
    ("APERTURE", Bound::Between(1.0, 50.0)),
    ("ATTMODE", Bound::Whole(0, 2)),
    ("AUNITS", Bound::Whole(0, 4)),
    ("AUPREC", Bound::Whole(0, 8)),
    ("CELTSCALE", Bound::Positive),
    ("CENTEREXE", Bound::NONNEGATIVE),
    ("CHAMFERA", Bound::NONNEGATIVE),
    ("CHAMFERB", Bound::NONNEGATIVE),
    ("CHAMFERC", Bound::NONNEGATIVE),
    ("CIRCLERAD", Bound::NONNEGATIVE),
    ("CURSORSIZE", Bound::Between(1.0, 100.0)),
    ("DYNRESMODE", Bound::Whole(0, 1)),
    ("DYNRESFPS", Bound::Whole(10, 120)),
    ("DIMADEC", Bound::Whole(-1, 8)),
    ("DIMALTD", Bound::Whole(0, 8)),
    ("DIMALTF", Bound::Positive),
    ("DIMALTRND", Bound::NONNEGATIVE),
    ("DIMALTTD", Bound::Whole(0, 8)),
    ("DIMALTTZ", Bound::Whole(0, 15)),
    ("DIMALTU", Bound::Whole(1, 8)),
    ("DIMALTZ", Bound::Whole(0, 15)),
    ("DIMARCSYM", Bound::Whole(0, 2)),
    ("DIMASZ", Bound::NONNEGATIVE),
    ("DIMATFIT", Bound::Whole(0, 3)),
    ("DIMAUNIT", Bound::Whole(0, 4)),
    ("DIMAZIN", Bound::Whole(0, 3)),
    ("DIMDEC", Bound::Whole(0, 8)),
    ("DIMDLI", Bound::NONNEGATIVE),
    ("DIMEXE", Bound::NONNEGATIVE),
    ("DIMFRAC", Bound::Whole(0, 2)),
    ("DIMFXL", Bound::NONNEGATIVE),
    ("DIMJOGANG", Bound::Between(5.0, 90.0)),
    ("DIMJUST", Bound::Whole(0, 4)),
    ("DIMLUNIT", Bound::Whole(1, 6)),
    ("DIMRND", Bound::NONNEGATIVE),
    ("DIMSCALE", Bound::NONNEGATIVE),
    ("DIMTAD", Bound::Whole(0, 4)),
    ("DIMTDEC", Bound::Whole(0, 8)),
    ("DIMTFAC", Bound::Positive),
    ("DIMTFILL", Bound::Whole(0, 2)),
    ("DIMTMOVE", Bound::Whole(0, 2)),
    ("DIMTOLJ", Bound::Whole(0, 2)),
    ("DIMTSZ", Bound::NONNEGATIVE),
    ("DIMTXT", Bound::Positive),
    ("DIMTZIN", Bound::Whole(0, 3)),
    ("DIMZIN", Bound::Whole(0, 15)),
    ("DONUTID", Bound::NONNEGATIVE),
    ("DONUTOD", Bound::Positive),
    ("FILLETRAD", Bound::NONNEGATIVE),
    ("FILLMODE", Bound::Whole(0, 1)),
    ("GRIDMAJOR", Bound::Whole(1, 100)),
    ("GRIPSIZE", Bound::Between(1.0, 255.0)),
    ("HPSCALE", Bound::Positive),
    ("HPSPACE", Bound::Positive),
    ("ELEVATION", Bound::Between(-Bound::LARGEST, Bound::LARGEST)),
    ("THICKNESS", Bound::Between(-Bound::LARGEST, Bound::LARGEST)),
    ("INSUNITS", Bound::Whole(0, 24)),
    ("LENSLENGTH", Bound::Positive),
    ("LTSCALE", Bound::Positive),
    ("LUNITS", Bound::Whole(1, 5)),
    ("LUPREC", Bound::Whole(0, 8)),
    ("MAXARRAY", Bound::Whole(100, 10_000_000)),
    ("MEASUREMENT", Bound::Whole(0, 1)),
    ("MIRRTEXT", Bound::Whole(0, 1)),
    ("MLEADERSCALE", Bound::NONNEGATIVE),
    ("PICKBOX", Bound::Between(0.0, 50.0)),
    ("PLINEWID", Bound::NONNEGATIVE),
    ("PSLTSCALE", Bound::Whole(0, 1)),
    ("PSVPSCALE", Bound::NONNEGATIVE),
    ("REVCLOUDARCLEN", Bound::Positive),
    ("SKETCHINC", Bound::Positive),
    ("TEXTSIZE", Bound::Positive),
    ("TRACEWID", Bound::NONNEGATIVE),
    ("USERI1", Bound::Whole(-32768, 32767)),
    ("USERI2", Bound::Whole(-32768, 32767)),
    ("USERI3", Bound::Whole(-32768, 32767)),
    ("USERI4", Bound::Whole(-32768, 32767)),
    ("USERI5", Bound::Whole(-32768, 32767)),
];

/// Why `v` is outside the range AutoCAD gives variable `n`; `None` when it is inside, has no
/// range here, or isn't a number (the variable's own check says what it takes then).
fn out_of_range(n: &str, v: &Value) -> Option<String> {
    let x = v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().parse::<f64>().ok()))?;
    // PDMODE: 0-4, plus 32, 64 or 96 for the shape around the point.
    if n == "PDMODE" {
        let ok = x.fract() == 0.0 && (0.0..=100.0).contains(&x) && (x as i64 & 31) <= 4;
        return (!ok).then(|| "PDMODE must be 0 to 4, 32 to 36, 64 to 68 or 96 to 100.".to_string());
    }
    let (_, bound) = RANGES.iter().find(|(name, _)| *name == n)?;
    let fits = match *bound {
        Bound::Whole(lo, hi) => x.fract() == 0.0 && x >= lo as f64 && x <= hi as f64,
        Bound::Between(lo, hi) => x.is_finite() && x >= lo && x <= hi,
        Bound::Positive => x.is_finite() && x > 0.0 && x <= Bound::LARGEST,
    };
    if fits {
        return None;
    }
    // 'nan' or 'inf' isn't out of a range: it isn't a number to compare (battle test 7 B7-020:
    // THICKNESS 'nan' said it must be -1000000000000 or more).
    if !x.is_finite() {
        return Some(format!("{n} must be a finite number."));
    }
    Some(match *bound {
        Bound::Whole(lo, hi) => format!("{n} must be a whole number from {lo} to {hi}."),
        Bound::Between(lo, hi) if hi >= Bound::LARGEST => format!("{n} must be {lo} or more."),
        Bound::Between(lo, hi) => format!("{n} must be from {lo} to {hi}."),
        Bound::Positive => format!("{n} must be greater than 0."),
    })
}

/// The table a name-valued variable points into.
#[derive(Clone, Copy)]
enum Table {
    Layer,
    Linetype,
    Text,
    Dim,
    MLeader,
    Grid,
}

/// Which table variable `n` names an entry of; `None` for the other variables.
fn name_table(n: &str) -> Option<Table> {
    Some(match n {
        "CLAYER" => Table::Layer,
        "CELTYPE" | "DIMLTYPE" | "DIMLTEX1" | "DIMLTEX2" => Table::Linetype,
        "TEXTSTYLE" | "DIMTXSTY" => Table::Text,
        "DIMSTYLE" => Table::Dim,
        "CMLEADERSTYLE" => Table::MLeader,
        "CTABLESTYLE" => Table::Grid,
        _ => return None,
    })
}

/// The table entry `v` names, spelled as the drawing spells it. A name that isn't in the table is
/// refused with AutoCAD's wording; setting a variable never creates the entry.
fn existing_name(s: &Session, n: &str, table: Table, v: &Value) -> Result<String> {
    let t = v.as_str().map(str::trim).ok_or_else(|| EngineError::BadParams { cmd: "setvar".into(), msg: format!("invalid value for {n}") })?;
    let d = s.doc()?;
    let (what, found) = match table {
        Table::Layer => ("layer", d.layer(t).map(|l| l.name.clone())),
        Table::Linetype => {
            let builtin = ["ByLayer", "ByBlock", "Continuous"].into_iter().find(|b| b.eq_ignore_ascii_case(t)).map(str::to_string);
            ("linetype", d.linetype(t).map(|l| l.name.clone()).or(builtin))
        }
        Table::Text => ("text style", d.text_style(t).map(|x| x.name.clone())),
        Table::Dim => ("dimension style", d.dim_style(t).map(|x| x.name.clone())),
        Table::MLeader => ("multileader style", d.mleader_styles.iter().find(|x| x.name.eq_ignore_ascii_case(t)).map(|x| x.name.clone())),
        Table::Grid => ("table style", d.table_styles.iter().find(|x| x.name.eq_ignore_ascii_case(t)).map(|x| x.name.clone())),
    };
    found.ok_or_else(|| EngineError::BadParams { cmd: "setvar".into(), msg: format!("Cannot find {what} \"{t}\".") })
}

pub fn set(s: &mut Session, name: &str, v: &Value) -> Result<()> {
    let n = name.trim().to_ascii_uppercase();
    if is_read_only(&n) {
        return Err(EngineError::BadParams { cmd: "setvar".into(), msg: format!("{n}: read only") });
    }
    if let Some(why) = out_of_range(&n, v) {
        return Err(EngineError::BadParams { cmd: "setvar".into(), msg: why });
    }
    // The current layer, linetype and styles must exist; the stored spelling is the table's.
    let named;
    let v = match name_table(&n) {
        Some(t) => {
            named = Value::String(existing_name(s, &n, t, v)?);
            &named
        }
        None => v,
    };
    // CELWEIGHT: a standard lineweight in hundredths of a millimetre, or -1 ByLayer, -2 ByBlock, -3 default.
    if n == "CELWEIGHT" && !as_i(v).is_some_and(|i| (-3..0).contains(&i) || LINEWEIGHT_CODES.contains(&i)) {
        return Err(EngineError::BadParams { cmd: "setvar".into(), msg: "CELWEIGHT must be a standard lineweight, -1, -2 or -3.".into() });
    }
    // A routine or script can't loosen what loads routines and scripts.
    if matches!(n.as_str(), "SECURELOAD" | "TRUSTEDPATHS") && s.running_code() {
        return Err(EngineError::Other(format!("{n} can't be changed from LISP or a script")));
    }
    let bad = || EngineError::BadParams { cmd: "setvar".into(), msg: format!("invalid value for {n}") };
    match n.as_str() {
        "SECURELOAD" => crate::secureload::agent_may_not_loosen(s, small(v, 2).ok_or_else(bad)?, &s.settings.trustedpaths.clone())?,
        "TRUSTEDPATHS" => {
            let next: String = v.as_str().ok_or_else(bad)?.chars().take(8192).collect();
            crate::secureload::agent_may_not_loosen(s, s.settings.secureload, &next)?;
        }
        _ => {}
    }
    let st = &mut s.settings;
    match n.as_str() {
        // The `color` command's input: ByLayer, ByBlock, a name, an index or a true colour.
        "CECOLOR" => crate::cmd::set_current_color_value(s, v).ok_or_else(bad)?,
        // Bitcodes: a value with a bit AutoCAD doesn't have is refused, not masked into another mode.
        "OSMODE" => st.osmode = bitcode(v, 0x7fff).ok_or_else(|| refuse(&n, "a whole number from 0 to 32767 (the sum of the object snap bits)"))?,
        // AutoCAD's bits go to 16384 (point clouds); the ones CADaddy doesn't snap to are dropped.
        "3DOSMODE" => {
            let bits = bitcode(v, 0x7fff).ok_or_else(|| refuse(&n, "a whole number from 0 to 32767 (the sum of the 3D object snap bits)"))?;
            st.osmode3 = bits & crate::snap3::mode::MASK
        }
        "UCSDETECT" => st.ducs = as_bool(v).ok_or_else(bad)?,
        "OSNAPHATCH" => st.osnaphatch = as_bool(v).ok_or_else(bad)?,
        "ANNOAUTOSCALE" => st.annoautoscale = as_i(v).filter(|i| (-4..=4).contains(i)).ok_or_else(bad)? > 0,
        // A scale of the drawing's list; ANNOAUTOSCALE adds it to the annotative objects.
        "CANNOSCALE" => crate::cmd::annoscale::set_current(s, v.as_str().ok_or_else(bad)?)?,
        "CANNOSCALEVALUE" => return Err(EngineError::BadParams { cmd: "setvar".into(), msg: format!("{n} is read-only") }),
        "ORTHOMODE" => {
            st.orthomode = as_bool(v).ok_or_else(bad)?;
            // Ortho and polar tracking exclude each other.
            st.polarmode &= !st.orthomode;
        }
        "POLARMODE" => st.polar_flags = as_i(v).filter(|b| (0..=15).contains(b)).ok_or_else(bad)? as u32,
        "POLARADDANG" => {
            let text = v.as_str().map(str::to_string).or_else(|| as_f64(v).map(|f| f.to_string())).ok_or_else(bad)?;
            st.polaraddang = parse_angle_list(&text).ok_or_else(bad)?;
        }
        "POLARDIST" => st.polardist = as_f64(v).filter(|d| *d >= 0.0 && *d < 1e12).ok_or_else(bad)?,
        "SNAPTYPE" => st.polarsnap = as_i(v).filter(|b| (0..=1).contains(b)).ok_or_else(bad)? == 1,
        "AUTOSNAP" => {
            let bits = as_i(v).filter(|b| (0..=63).contains(b)).ok_or_else(bad)?;
            st.polarmode = bits & 8 != 0;
            st.otrack = bits & 16 != 0;
            st.orthomode &= !st.polarmode;
        }
        "QNEWTEMPLATE" => crate::cmd::file::set_qnew_template(file_text(&n, v)?),
        "POLARANG" => {
            st.polarang = as_f64(v).filter(|a| *a > 0.0 && *a <= 360.0).ok_or_else(|| refuse(&n, "an angle above 0 and up to 360"))?.to_radians()
        }
        "GRIDMODE" => st.gridmode = as_bool(v).ok_or_else(bad)?,
        "SNAPMODE" => st.snapmode = as_bool(v).ok_or_else(bad)?,
        "SNAPSTYL" => st.isodraft = as_i(v).filter(|b| (0..=1).contains(b)).ok_or_else(bad)? == 1,
        "SNAPISOPAIR" => st.isoplane = as_i(v).and_then(crate::snap::iso::IsoPlane::from_index).ok_or_else(bad)?,
        "SNAPUNIT" | "GRIDUNIT" => {
            let unit = as_pt(v)
                .filter(|p| p.is_finite() && if n == "GRIDUNIT" { p.x >= 0.0 && p.y >= 0.0 } else { p.x > 0.0 && p.y > 0.0 })
                .ok_or_else(bad)?;
            s.doc_mut()?.header.set(&n, cadaddy_doc::HVal::Point(unit.to3(0.0)));
        }
        "GRIDMAJOR" => st.gridmajor = as_f64(v).ok_or_else(bad)?.clamp(1.0, 100.0) as u32,
        "DYNDIGRIP" => st.dyndigrip = as_i(v).filter(|i| (0..=31).contains(i)).and_then(|i| u32::try_from(i).ok()).ok_or_else(bad)?,
        "DYNDIVIS" => st.dyndivis = as_i(v).filter(|i| (0..=2).contains(i)).and_then(|i| u8::try_from(i).ok()).ok_or_else(bad)?,
        "DYNMODE" => st.dynmode = as_bool(v).ok_or_else(bad)?,
        "DYNPIFORMAT" => st.dynpi_cartesian = as_bool(v).ok_or_else(bad)?,
        "DYNPICOORDS" => st.dynpi_absolute = as_bool(v).ok_or_else(bad)?,
        "DYNPROMPT" => st.dynprompt = as_bool(v).ok_or_else(bad)?,
        "LWDISPLAY" => st.lwdisplay = as_bool(v).ok_or_else(bad)?,
        "PLOTTRANSPARENCYOVERRIDE" => {
            st.plot_transparency_override = as_i(v).filter(|i| (0..=2).contains(i)).and_then(|i| u8::try_from(i).ok()).ok_or_else(bad)?
        }
        "SELECTSIMILARMODE" => st.selectsimilarmode = as_i(v).filter(|b| (0..=255).contains(b)).ok_or_else(bad)? as u32,
        "NAVVCUBEDISPLAY" => st.navvcube_display = in_range(v, 0, 3).ok_or_else(bad)?,
        "NAVVCUBELOCATION" => st.navvcube_location = in_range(v, 0, 3).ok_or_else(bad)?,
        "NAVVCUBESIZE" => st.navvcube_size = in_range(v, 0, 4).ok_or_else(bad)?,
        "NAVVCUBEOPACITY" => st.navvcube_opacity = in_range(v, 0, 100).ok_or_else(bad)?,
        "NAVVCUBEORIENT" => st.navvcube_orient = in_range(v, 0, 1).ok_or_else(bad)?,
        "NAVSWHEELSIZEBIG" => st.navswheel_size = in_range(v, 0, 3).ok_or_else(bad)?,
        "NAVSWHEELOPACITYBIG" => st.navswheel_opacity = in_range(v, 25, 90).ok_or_else(bad)?,
        "OBJECTISOLATIONMODE" => {
            st.objectisolationmode = small(v, 1).ok_or_else(bad)?;
            // The open drawings save their hidden objects from now on (or stop saving them).
            let keep = st.objectisolationmode == 1;
            for d in &mut s.docs {
                if d.doc.hidden_saved != keep {
                    std::sync::Arc::make_mut(&mut d.doc).hidden_saved = keep;
                }
            }
        }
        "QPMODE" => st.qpmode = as_i(v).filter(|m| (-1..=2).contains(m)).ok_or_else(|| refuse(&n, "-1 or 0 (off), 1 or 2 (on)"))? > 0,
        "HIGHLIGHT" => st.highlight = as_bool(v).ok_or_else(bad)?,
        "SELECTIONEFFECT" => st.selectioneffect = small(v, 1).ok_or_else(bad)?,
        "SELECTIONPREVIEW" => st.selectionpreview = small(v, 3).ok_or_else(bad)?,
        "MEASURELABELS" => st.measurelabels = small(v, 2).ok_or_else(bad)?,
        "PREVIEWEFFECT" => st.previeweffect = small(v, 2).ok_or_else(bad)?,
        "PREVIEWFILTER" => st.previewfilter = small(v, 63).ok_or_else(bad)?,
        "GRIPS" => st.grips = small(v, 2).ok_or_else(bad)?,
        "GRIPOBJLIMIT" => st.gripobjlimit = as_i(v).filter(|n| (0..=32_767).contains(n)).and_then(|n| u32::try_from(n).ok()).ok_or_else(bad)?,
        "SELECTIONAREA" => st.selectionarea = as_bool(v).ok_or_else(bad)?,
        "WINDOWAREACOLOR" => st.windowareacolor = small(v, 255).filter(|c| *c >= 1).ok_or_else(bad)?,
        "CROSSINGAREACOLOR" => st.crossingareacolor = small(v, 255).filter(|c| *c >= 1).ok_or_else(bad)?,
        "SELECTIONAREAOPACITY" => st.selectionareaopacity = small(v, 100).ok_or_else(bad)?,
        "PICKBOX" => st.pickbox = as_f64(v).ok_or_else(bad)?.clamp(0.0, 50.0),
        "APERTURE" => st.aperture = as_f64(v).ok_or_else(bad)?.clamp(1.0, 50.0),
        "PICKFIRST" => st.pickfirst = as_bool(v).ok_or_else(bad)?,
        "ACADLSPASDOC" => st.acadlspasdoc = as_bool(v).ok_or_else(bad)?,
        "SECURELOAD" => st.secureload = small(v, 2).ok_or_else(bad)?,
        "TRUSTEDPATHS" => {
            st.trustedpaths = v.as_str().ok_or_else(bad)?.chars().take(8192).collect();
        }
        "PICKADD" => st.pickadd = as_bool(v).ok_or_else(bad)?,
        "FILEDIA" => st.filedia = as_i(v).filter(|i| (0..=1).contains(i)).ok_or_else(bad)? as u8,
        "CMDECHO" => st.cmdecho = as_i(v).filter(|i| (0..=1).contains(i)).ok_or_else(bad)? as u8,
        "EXPERT" => st.expert = as_i(v).filter(|i| (0..=5).contains(i)).ok_or_else(bad)? as u8,
        "ATTDIA" => st.attdia = as_i(v).filter(|i| (0..=1).contains(i)).ok_or_else(bad)? as u8,
        "NAVBARDISPLAY" => st.navbardisplay = as_i(v).filter(|i| (0..=1).contains(i)).ok_or_else(bad)? == 1,
        // A workspace name: the interface checks it names a workspace and applies it.
        "WSCURRENT" => {
            st.wscurrent = v
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 64 && !n.chars().any(char::is_control))
                .ok_or_else(bad)?
                .to_string()
        }
        "SELECTIONCYCLING" => st.selectioncycling = as_i(v).filter(|n| (-2..=2).contains(n)).and_then(|n| i8::try_from(n).ok()).ok_or_else(bad)?,
        "PICKDRAG" => st.pickdrag = as_i(v).filter(|b| matches!(b, 0 | 2)).map(|b| b == 2).ok_or_else(bad)?,
        "PICKSTYLE" => st.pickstyle = as_i(v).filter(|b| (0..=3).contains(b)).and_then(|b| u8::try_from(b).ok()).ok_or_else(bad)?,
        "GROUPDISPLAYMODE" => st.groupdisplaymode = small(v, 2).ok_or_else(bad)?,
        "GRIPSIZE" => st.gripsize = as_f64(v).ok_or_else(bad)?.clamp(1.0, 255.0),
        "CURSORSIZE" => st.cursorsize = as_f64(v).ok_or_else(bad)?.clamp(1.0, 100.0),
        "DYNRESMODE" => st.dynres = small(v, 1).ok_or_else(bad)? == 1,
        "DYNRESFPS" => st.dynres_fps = in_range(v, 10, 120).ok_or_else(bad)?,
        "MAXARRAY" => st.maxarray = as_f64(v).ok_or_else(bad)?.clamp(100.0, 10_000_000.0) as u64,
        "ZOOMFACTOR" => st.zoomfactor = as_i(v).filter(|z| (3..=100).contains(z)).ok_or_else(bad)? as u32,
        "MEASUREINIT" => st.measureinit = small(v, 1).ok_or_else(bad)? == 1,
        "FONTALT" => cadaddy_fonts::ttf::set_font_alt(file_text(&n, v)?),
        "FONTFALLBACK" => cadaddy_fonts::ttf::set_fallback_fonts(file_text(&n, v)?),
        "SAVETIME" => {
            let max = crate::autosave::MAX_SAVETIME;
            let minutes = as_f64(v).filter(|m| m.fract() == 0.0 && *m >= 0.0 && *m <= f64::from(max));
            crate::autosave::set_savetime(minutes.ok_or_else(|| refuse(&n, &format!("a whole number of minutes from 0 to {max}")))? as u32)
        }
        "SAVEFILEPATH" => crate::autosave::set_savefilepath(file_text(&n, v)?),
        "AUDITCTL" => crate::audit::set_auditctl(as_i(v).filter(|b| (0..=1).contains(b)).ok_or_else(bad)? == 1),
        "DWGCOPY" => crate::cmd::file::set_dwg_copy(as_bool(v).ok_or_else(bad)?),
        "ACTIVITYLOG" => crate::activity::set_enabled(as_bool(v).ok_or_else(bad)?),
        "DCTMAIN" => crate::cmd::spell::set_main_code(s.doc_mut()?, v.as_str().ok_or_else(bad)?)?,
        "DCTCUST" => crate::cmd::spell::set_dctcust(file_text(&n, v)?),
        "ISAVEBAK" => crate::autosave::set_isavebak(as_bool(v).ok_or_else(bad)?),
        // A number is in degrees; text is an angle typed in AUNITS (SETVAR at the command line).
        "ANGBASE" => {
            let a = match v {
                Value::String(t) => s.angle_settings().amount(t),
                _ => as_f64(v).map(f64::to_radians),
            };
            let a = a.filter(|a| finite_angle(*a)).ok_or_else(|| refuse(&n, ANGLE_ALLOWED))?;
            s.doc_mut()?.header.set_f64("ANGBASE", cadaddy_geom::norm_angle(a));
        }
        // AutoCAD's range: gaps up to 5000 drawing units close a hatch boundary.
        "HPGAPTOL" => s.doc_mut()?.header.set_f64("HPGAPTOL", as_f64(v).filter(|g| (0.0..=5000.0).contains(g)).ok_or_else(bad)?),
        "CONSTRAINTINFER" => s.doc_mut()?.parametric.settings.infer = as_bool(v).ok_or_else(bad)?,
        // Text, whatever it looks like (a base such as "2024" stays text).
        "HYPERLINKBASE" => {
            let t = match v {
                Value::String(t) => t.trim().chars().take(cadaddy_doc::hyperlink::MAX_LEN).collect(),
                Value::Number(x) => x.to_string(),
                _ => return Err(bad()),
            };
            s.doc_mut()?.header.set("HYPERLINKBASE", cadaddy_doc::HVal::Str(t));
        }
        "SUNSTATUS" => s.doc_mut()?.sun.on = as_bool(v).ok_or_else(bad)?,
        "RENDEREXPOSURE" => s.doc_mut()?.sun.exposure = as_f64(v).filter(|e| (-20.0..=20.0).contains(e)).ok_or_else(bad)?,
        // ByLayer, ByBlock or one of the drawing's materials.
        "CMATERIAL" => {
            let t = v.as_str().map(str::trim).ok_or_else(bad)?;
            let d = s.doc()?;
            let name = if t.eq_ignore_ascii_case(cadaddy_doc::material::BY_LAYER) || t.is_empty() {
                cadaddy_doc::material::BY_LAYER.to_string()
            } else if t.eq_ignore_ascii_case(cadaddy_doc::material::BY_BLOCK) {
                cadaddy_doc::material::BY_BLOCK.to_string()
            } else {
                d.material(t).map(|m| m.name.clone()).ok_or_else(bad)?
            };
            s.doc_mut()?.header.set_str("CMATERIAL", &name);
        }
        "CONSTRAINTNAMEFORMAT" => {
            let f = as_f64(v).filter(|f| [0.0, 1.0, 2.0].contains(f)).ok_or_else(bad)?;
            s.doc_mut()?.parametric.settings.name_format = f as u8;
        }
        _ => {
            if let Some(r) = table::set(s, &n, v) {
                return r;
            }
            // Only variables that exist: one the drawing carries, a dimension variable, or one read
            // with a default. Anything else is refused (it used to land in the header unasked).
            let known = s.doc().is_ok_and(|d| d.header.get(&n).is_some())
                || cadaddy_doc::DIMVARS.iter().any(|(v, _)| *v == n)
                || header_default(&n).is_some()
                || READ_HEADER_VARS.contains(&n.as_str());
            if !known {
                return Err(EngineError::BadParams { cmd: "setvar".into(), msg: format!("Unknown variable name: {n}") });
            }
            let d = s.doc_mut()?;
            // A dimension variable takes only the values its style field takes, as in DIMSTYLE and DIMOVERRIDE.
            let dimvar;
            let v = match cadaddy_doc::DIMVARS.iter().find(|(var, _)| *var == n) {
                Some((_, field)) => {
                    dimvar = dimvar_value(d, &n, field, v)?;
                    let mut st = d.dim_style(&d.header.str("DIMSTYLE", "Standard")).cloned().unwrap_or_default();
                    if !st.apply_fields(&serde_json::Map::from_iter([((*field).to_string(), dimvar.clone())])).is_empty() {
                        return Err(bad());
                    }
                    // A real style field (DIMJOGANG, DIMSCALE...) is a real variable, even set to a
                    // whole number first, so a later fraction still fits. It takes the value the style
                    // took.
                    if let Some(f) = serde_json::to_value(&st).ok().and_then(|j| j.get(*field).filter(|f| f.is_f64()).and_then(|f| f.as_f64())) {
                        d.header.set_f64(&n, f);
                        return Ok(());
                    }
                    &dimvar
                }
                None => v,
            };
            // 'nan' / 'inf' typed for a number is refused, not kept as text that reads back as NaN.
            let nonfinite_text = matches!(v, Value::String(t) if t.trim().parse::<f64>().is_ok_and(|f| !f.is_finite()));
            let numeric = matches!(d.header.get(&n), Some(cadaddy_doc::HVal::Real(_) | cadaddy_doc::HVal::Int(_)))
                || matches!(header_default(&n), Some(Value::Number(_)))
                || cadaddy_doc::DIMVARS.iter().any(|(var, _)| *var == n)
                || RANGES.iter().any(|(r, _)| *r == n);
            if nonfinite_text && numeric {
                return Err(EngineError::Other("Requires a number.".into()));
            }
            let val = match v {
                Value::Number(x) if x.is_i64() => cadaddy_doc::HVal::Int(x.as_i64().unwrap_or(0)),
                Value::Number(x) => cadaddy_doc::HVal::Real(x.as_f64().filter(|f| f.abs() <= Bound::LARGEST).ok_or_else(bad)?),
                Value::String(t) => match t.trim().parse::<i64>() {
                    Ok(i) => cadaddy_doc::HVal::Int(i),
                    Err(_) => match t.trim().parse::<f64>() {
                        Ok(f) if f.is_finite() && f.abs() <= Bound::LARGEST => cadaddy_doc::HVal::Real(f),
                        Ok(f) if f.is_finite() => return Err(bad()),
                        _ => cadaddy_doc::HVal::Str(t.clone()),
                    },
                },
                Value::Bool(b) => cadaddy_doc::HVal::Int(i64::from(*b)),
                Value::Array(_) | Value::Object(_) => cadaddy_doc::HVal::Point(as_pt(v).ok_or_else(bad)?.to3(0.0)),
                _ => return Err(bad()),
            };
            // Keep the header type stable for known numeric vars.
            match d.header.get(&n) {
                Some(cadaddy_doc::HVal::Real(_)) => {
                    d.header.set_f64(&n, val.as_f64().filter(|f| f.is_finite()).ok_or_else(bad)?);
                    return Ok(());
                }
                Some(cadaddy_doc::HVal::Int(_)) => {
                    let i = match val {
                        cadaddy_doc::HVal::Int(i) => i,
                        cadaddy_doc::HVal::Real(f) if f.fract() == 0.0 && f.abs() < 1e15 => f as i64,
                        _ => return Err(bad()),
                    };
                    d.header.set_i64(&n, i);
                    return Ok(());
                }
                // A text variable (CLAYER...) keeps what was typed, so a layer named `10` stays a string.
                Some(cadaddy_doc::HVal::Str(_)) => {
                    let text = match v {
                        Value::String(t) => t.clone(),
                        Value::Number(x) => x.to_string(),
                        _ => return Err(bad()),
                    };
                    d.header.set(&n, cadaddy_doc::HVal::Str(text));
                    return Ok(());
                }
                // A point variable takes `x,y` typed at the command line too.
                Some(cadaddy_doc::HVal::Point(_)) => {
                    d.header.set(&n, cadaddy_doc::HVal::Point(as_pt(v).ok_or_else(bad)?.to3(0.0)));
                    return Ok(());
                }
                _ => {}
            }
            d.header.set(&n, val);
        }
    }
    Ok(())
}

pub fn list(s: &Session) -> Value {
    let mut m = serde_json::Map::new();
    if let Ok(d) = s.doc() {
        for (k, v) in &d.header.vars {
            if matches!(k.as_str(), "ANGBASE" | "SNAPUNIT" | "GRIDUNIT" | "CECOLOR") {
                m.insert(k.clone(), get(s, k).unwrap_or(Value::Null));
            } else if !k.starts_with("CADADDY_") {
                m.insert(k.clone(), serde_json::to_value(v).unwrap_or(Value::Null));
            }
        }
    }
    // The session's values last: a drawing's header can carry the same names (ORTHOMODE,
    // LWDISPLAY, an AREA), and `get` reads the session's.
    for n in SESSION_VARS {
        if let Some(v) = get(s, n) {
            m.insert((*n).to_string(), v);
        }
    }
    table::list(s, &mut m);
    Value::Object(m)
}

#[cfg(test)]
mod junk_value_tests {
    use super::*;
    use serde_json::json;

    fn set_var(s: &mut Session, name: &str, v: Value) -> Result<Value> {
        s.execute("setvar", &json!({"name": name, "value": v}))
    }

    /// The junk the variable sweep tries on every variable, by kind of variable.
    #[test]
    fn junk_values_are_refused_and_valid_ones_kept() {
        let mut s = Session::new();
        s.execute("layer.new", &json!({"name": "Walls"})).unwrap();
        let layers_before = s.doc().unwrap().layers.len();
        let junk_names = ["", "   ", "a<b>c|*?", "nonexistent_xyz", "nolayer", "x|y", "line\nbreak"];
        for var in
            ["CLAYER", "CELTYPE", "TEXTSTYLE", "DIMSTYLE", "CMLEADERSTYLE", "CTABLESTYLE", "DIMTXSTY", "DIMLTYPE", "DIMLTEX1", "DIMLTEX2", "CMLSTYLE"]
        {
            let before = get(&s, var);
            for junk in junk_names {
                assert!(set_var(&mut s, var, json!(junk)).is_err(), "{var} accepted {junk:?}");
            }
            assert!(set_var(&mut s, var, json!(12345)).is_err(), "{var} accepted a number");
            assert_eq!(get(&s, var), before, "{var} changed");
        }
        // No junk layer, style or linetype was made on the way.
        let d = s.doc().unwrap();
        assert!(d.layer("nolayer").is_none() && d.layer("").is_none() && d.layer("a<b>c|*?").is_none());
        assert!(d.text_style("nonexistent_xyz").is_none() && d.linetype("nonexistent_xyz").is_none());
        assert_eq!(d.layers.len(), layers_before);
        // Valid names go through, in the table's spelling.
        set_var(&mut s, "CLAYER", json!("walls")).unwrap();
        assert_eq!(get(&s, "CLAYER"), Some(json!("Walls")));
        for lt in ["ByBlock", "bylayer", "Continuous"] {
            set_var(&mut s, "CELTYPE", json!(lt)).unwrap();
        }
        set_var(&mut s, "TEXTSTYLE", json!("standard")).unwrap();
        set_var(&mut s, "DIMSTYLE", json!("Standard")).unwrap();
    }

    #[test]
    fn read_only_enum_and_range_junk_is_refused() {
        let mut s = Session::new();
        for var in ["ACADVER", "FINGERPRINTGUID", "VERSIONGUID"] {
            let e = set_var(&mut s, var, json!("junk")).unwrap_err().to_string();
            assert!(e.contains("read only"), "{var}: {e}");
        }
        for (var, junk) in [
            ("CELWEIGHT", json!(999_999)),
            ("CELWEIGHT", json!(7)),
            ("CELWEIGHT", json!(-4)),
            ("ELEVATION", json!(1e300)),
            ("THICKNESS", json!(-1e300)),
            ("TEXTSIZE", json!(1e300)),
            ("PICKFIRST", json!(2)),
            ("PICKFIRST", json!(-1)),
            ("GRIDMODE", json!(2)),
            ("ORTHOMODE", json!("yes")),
            ("DYNMODE", json!(-1)),
        ] {
            assert!(set_var(&mut s, var, junk.clone()).is_err(), "{var} accepted {junk}");
        }
        for (var, ok) in
            [("CELWEIGHT", json!(50)), ("CELWEIGHT", json!(-2)), ("ELEVATION", json!(12.5)), ("PICKFIRST", json!(1)), ("GRIDMODE", json!(true))]
        {
            set_var(&mut s, var, ok.clone()).unwrap_or_else(|e| panic!("{var} refused {ok}: {e}"));
        }
        assert_eq!(get(&s, "CELWEIGHT"), Some(json!(-2)));
    }

    #[test]
    fn typed_setvar_and_lisp_follow_the_same_rules() {
        let mut s = Session::new();
        let _ = s.cmdline("setvar");
        let _ = s.cmdline("CLAYER");
        let _ = s.cmdline("nolayer");
        let _ = s.cmdline("");
        assert!(s.doc().unwrap().layer("nolayer").is_none(), "typed SETVAR created a layer");
        let _ = s.cmdline("(setvar \"CLAYER\" \"nolayer\")");
        assert!(s.doc().unwrap().layer("nolayer").is_none(), "LISP setvar created a layer");
        assert_eq!(get(&s, "CLAYER"), Some(json!("0")));
    }
}
