//! Menus (in-window menu bar; the native macOS menu is built from the same tree), UI-only
//! commands and keyboard shortcuts.

use serde_json::{Value, json};

use crate::CadApp;

/// The top-level menus, in order.
pub const MENUS: &[&str] = &["File", "Edit", "View", "Insert", "Format", "Tools", "Draw", "Dimension", "Modify", "Window", "Help"];

/// File ▸ Open Recent: one `ui.recent.<n>` item per recent file, then Clear Recent Files.
pub const OPEN_RECENT: &str = "Open Recent";
/// The last item of File ▸ Open Recent.
pub const CLEAR_RECENT: &str = "Clear Recent Files";
const RECENT_ITEM: &str = "ui.recent.";
const RECENT_CLEAR: &str = "ui.recent.clear";

/// UI-only commands: (id, label, menu path, shortcut).
pub const UI_COMMANDS: &[(&str, &str, &[&str], Option<&str>)] = &[
    ("ui.spacemouse", "3D Mouse...", &["Tools", "3D Mouse..."], None),
    ("ui.spacemouse.calibrate", "Calibrate 3D Mouse", &[], None),
    ("ui.spacemouse.navigate", "3D Mouse Navigation", &[], None),
    ("ui.dock", "Arrange Panel", &[], None),
    ("ui.properties", "My Properties", &[], None),
    ("ui.dock.reset", "Reset Panel Layout", &["Window", "Reset Panel Layout"], None),
    ("ui.open", "Open...", &[], Some("Cmd+O")),
    ("ui.newtemplate", "New from Template...", &["File", "New from Template..."], None),
    ("ui.convertpdf", "Convert PDF to DWG...", &["File", "Convert PDF to DWG..."], None),
    ("actmanager", "Action Macro Manager...", &["Tools", "Action Recorder", "Action Macro Manager..."], None),
    ("mepreview", "MEP Review", &["Draw", "Modeling", "MEP Review"], None),
    ("cui", "Customize User Interface...", &["Tools", "Customize", "Interface..."], None),
    ("ui.customize", "Customize Interface", &[], None),
    ("ui.walk", "Walk", &["View", "Walk"], None),
    ("ui.walk.export", "Export Tour Video", &[], None),
    ("ui.gpu", "3D Graphics Limits", &[], None),
    ("ui.bench3d", "3D View Benchmark", &[], None),
    ("ui.pdfimport", "PDF Import...", &[], None),
    ("ui.saveas", "Save As...", &[], None),
    ("ui.sample", "Open Sample Drawing", &["Help", "Open Sample Drawing"], None),
    ("ui.toggle.toolsets", "Tool Sets", &["Window", "Tool Sets"], Some("Cmd+3")),
    ("ui.panel.properties", "Properties Inspector", &["Window", "Properties Inspector"], Some("Cmd+1")),
    ("ui.panel.layers", "Layers Palette", &["Window", "Layers Palette"], None),
    ("ui.toggle.quickcalc", "QuickCalc", &["Window", "QuickCalc"], Some("Cmd+8")),
    ("ui.panel.quickcalc", "QuickCalc", &[], None),
    ("ui.panel.symbols", "Symbols", &["Window", "Symbols"], None),
    ("ui.float.toolSets", "Tool Sets", &["Window", "Palette Windows", "Tool Sets"], None),
    ("ui.float.properties", "Properties", &["Window", "Palette Windows", "Properties"], None),
    ("ui.float.layers", "Layers", &["Window", "Palette Windows", "Layers"], None),
    ("ui.float.externalReferences", "External References", &["Window", "Palette Windows", "External References"], None),
    ("ui.float.symbols", "Symbols", &["Window", "Palette Windows", "Symbols"], None),
    ("ui.float.quickCalc", "QuickCalc", &["Window", "Palette Windows", "QuickCalc"], None),
    ("ui.panel.planstomodel", "Plans to Model", &["Window", "Plans to Model"], None),
    (crate::validatepalette::COMMAND, "Validate", &["Window", "Validate"], None),
    (crate::jobpalette::COMMAND, "Job", &["Window", "Job"], None),
    ("clashdetect", "Clashes", &["Tools", "Building", "Clashes"], None),
    ("drywallpalette", "Drywall Takeoff", &["Tools", "Building", "Drywall Takeoff"], None),
    ("ui.toggle.systemcursor", "Show System Cursor", &["View", "Accessibility", "Show System Cursor"], None),
    ("ui.animations.system", "Use System Setting", &["View", "Accessibility", "Animation Effects", "Use System Setting"], None),
    ("ui.animations.on", "On", &["View", "Accessibility", "Animation Effects", "On"], None),
    ("ui.animations.off", "Off", &["View", "Accessibility", "Animation Effects", "Off"], None),
    ("ui.animations", "Animation Effects", &[], None),
    ("ui.toggle.toolbar", "Tool Bar", &["Window", "Tool Bar"], None),
    ("ui.toggle.ribbon", "Ribbon", &["Window", "Ribbon"], None),
    ("ribbon", "Ribbon", &[], None),
    ("ribbonclose", "Close Ribbon", &[], None),
    ("ui.toggle.filetabs", "File Tab", &["Window", "File Tab"], None),
    ("ui.toggle.statusbar", "Status Bar", &["Window", "Status Bar"], None),
    ("ui.toggle.cmdline", "Command Line", &["Window", "Command Line"], Some("Cmd+9")),
    ("ui.toggle.viewcube", "ViewCube", &["View", "ViewCube", "On"], None),
    ("ui.toggle.ucsicon", "UCS Icon", &["View", "UCS Icon", "On"], None),
    ("ui.theme.system", "Use System Setting", &["View", "Interface Theme", "Use System Setting"], None),
    ("ui.theme.light", "Light", &["View", "Interface Theme", "Light"], None),
    ("ui.theme.dark", "Dark", &["View", "Interface Theme", "Dark"], None),
    ("ui.theme.high-contrast", "High Contrast", &["View", "Interface Theme", "High Contrast"], None),
    ("ui.scale", "Interface Size", &[], None),
    ("ui.scale.100", "100%", &["View", "Interface Size", "100%"], None),
    ("ui.scale.125", "125%", &["View", "Interface Size", "125%"], None),
    ("ui.scale.150", "150%", &["View", "Interface Size", "150%"], None),
    ("ui.scale.200", "200%", &["View", "Interface Size", "200%"], None),
    ("ui.theme", "Interface Theme", &[], None),
    ("ui.saveformat.cdy", "CADaddy Drawing (CDY)", &["File", "Default Save Format", "CADaddy Drawing (CDY)"], None),
    ("ui.saveformat.dxf", "DXF", &["File", "Default Save Format", "DXF"], None),
    ("ui.saveformat.dwg", "DWG", &["File", "Default Save Format", "DWG"], None),
    ("ui.saveformat", "Default Save Format", &[], None),
    ("ui.saveversion.2018", "Version 2018", &["File", "Default Save Format", "Version 2018"], None),
    ("ui.saveversion.2013", "Version 2013", &["File", "Default Save Format", "Version 2013"], None),
    ("ui.saveversion.2010", "Version 2010", &["File", "Default Save Format", "Version 2010"], None),
    ("ui.saveversion.2007", "Version 2007", &["File", "Default Save Format", "Version 2007"], None),
    ("ui.saveversion.2004", "Version 2004", &["File", "Default Save Format", "Version 2004"], None),
    ("ui.saveversion.2000", "Version 2000", &["File", "Default Save Format", "Version 2000"], None),
    ("ui.saveversion", "Default Save Version", &[], None),
    ("ui.toggle.menubar", "In-window Menu Bar", &["Window", "In-window Menu Bar"], None),
    ("menubar", "Menu Bar", &[], None),
    ("ui.hidepalettes", "Hide Palettes", &["Window", "Hide Palettes"], None),
    ("ui.resetpalettes", "Reset Palettes", &["Window", "Reset Palettes"], None),
    ("ui.start", "Start", &["Window", "Start"], None),
    ("ui.dialog.layers", "Layer Properties Manager", &["Window", "Layers"], None),
    ("ui.dialog.blocks", "Blocks", &["Window", "Blocks"], None),
    ("ui.dialog.qselect", "Quick Select...", &[], None),
    ("ui.dialog.parameters", "Parameters Manager", &["Window", "Parameters Manager"], None),
    ("ui.dialog.dsettings", "Drafting Settings...", &[], None),
    ("ui.dialog.about", "About CADaddy", &["Help", "About CADaddy"], None),
    ("ui.dialog.commands", "Command Reference", &["Help", "CADaddy Help"], Some("F1")),
    ("ui.update.check", "Check for Updates...", &["Help", "Check for Updates..."], None),
    ("ui.feedback", "Report a Bug...", &["Help", "Report a Bug..."], None),
    ("ui.diag", "Report a Problem...", &["Help", "Report a Problem..."], None),
    ("ui.dialog.markups", "Markups", &["Window", "Markups"], None),
    ("rfilist", "RFI List", &["Window", "RFI List"], None),
    ("levels", "Levels", &["Window", "Levels"], None),
    ("ifcmodel", "IFC Model", &["Window", "IFC Model"], None),
    ("ltypeeditor", "Linetype Editor...", &["Format", "Linetype Editor..."], None),
    ("pateditor", "Hatch Pattern Editor...", &["Format", "Hatch Pattern Editor..."], None),
    ("fourd", "4D Schedule", &["Window", "4D Schedule"], None),
    ("elementtags", "Element Tags", &["Window", "Element Tags"], None),
    ("parttree", "Model Tree", &["Window", "Model Tree"], None),
    ("ui.dialog.commandhistory", "Command History Palette", &["Window", "Command History Palette"], None),
    ("ui.savescript", "Save Session as Script...", &["Tools", "Save Session as Script..."], None),
    ("ui.dialog.aliases", "Edit Aliases and Shortcuts...", &["Tools", "Customize", "Edit Aliases and Shortcuts..."], None),
    ("ui.shortcuts", "Keyboard Shortcuts", &[], None),
    ("ui.workspace.drafting", "Drafting & Annotation", &["Tools", "Workspaces", "Drafting & Annotation"], None),
    ("ui.workspace.modeling", "3D Modeling", &["Tools", "Workspaces", "3D Modeling"], None),
    ("ui.workspace.electrical", "Electrical", &["Tools", "Workspaces", "Electrical"], None),
    ("ui.workspace.save", "Save Current As...", &["Tools", "Workspaces", "Save Current As..."], None),
    ("ui.workspace.settings", "Workspace Settings...", &["Tools", "Workspaces", "Workspace Settings..."], None),
    ("workspace", "Workspace", &[], None),
    ("navbar", "Navigation Bar", &["View", "Display", "Navigation Bar"], None),
    ("blockspalette", "Blocks Palette", &[], None),
    ("toolpalettes", "Tool Palettes", &["Tools", "Palettes", "Tool Palettes"], None),
    ("ui.feature", "Request a Feature...", &["Help", "Request a Feature..."], None),
    ("ui.donate", "Support CADaddy...", &["Help", "Support CADaddy..."], None),
    ("ui.toggle.history", "Command History", &["Window", "Command History"], Some("F2")),
    ("ui.cmdline.lines", "Command Line History Lines", &[], None),
    ("ui.cmdline.transparency", "Command Line Transparency", &[], None),
    ("ui.autocomplete", "AutoComplete Settings", &[], None),
    ("ui.cmdline.clear", "Clear Command History", &[], None),
    ("ui.dialog.language", "Interface Language", &["Edit", "Interface Language"], None),
    ("ui.language", "Language", &[], None),
    ("ui.noop", "", &[], None),
    ("ui.quit", "Quit CADaddy", &[], Some("Cmd+Q")),
    ("ui.window.new", "Move to New Window", &["Window", "Move to New Window"], None),
    ("newwindow", "New Window", &["Window", "New Window"], None),
    ("ui.window.dockall", "Dock All Windows", &["Window", "Dock All Windows"], None),
    ("ui.quickprops", "Quick Properties Lists", &[], None),
    ("ui.agentlog", "Agent Activity", &["Window", "Agent Activity"], None),
];

/// Long engine workflows a person runs from a panel rather than from a menu item of their own:
/// (the command, the menu or ribbon command that opens the panel). Every long command
/// ([`cadaddy_engine::CommandSpec::long`]) has a menu item, a ribbon button or a row here, or the
/// agents' guide (docs/guide/for-ai-agents.md) names it as one for agents and scripts (Q6266).
pub const PANEL_WORKFLOWS: &[(&str, &str)] = &[
    ("job.next", crate::jobpalette::COMMAND),
    ("job.answer", crate::jobpalette::COMMAND),
    ("job.set_mode", crate::jobpalette::COMMAND),
    ("validate", crate::validatepalette::COMMAND),
    ("model.build", "ui.panel.planstomodel"),
    ("levels.read", "levels"),
    ("model.clashes", "clashdetect"),
    ("model.clashes.report", "clashdetect"),
    ("drywall.takeoff", "drywallpalette"),
];

/// Typed commands that open a dialog only when typed alone: with more on the line (`color 1`,
/// a script) the command runs at the command line with that input.
pub(crate) const DIALOG_WHEN_ALONE: &[&str] = &["purge", "pu", "find", "color", "col", "colour"];

pub fn is_ui_command(id: &str) -> bool {
    UI_COMMANDS.iter().any(|c| c.0 == id)
}

/// Run a UI-only command. `None` if `id` isn't one.
pub fn run_ui_command(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    crate::i18n::with_language(app.language(), || run_ui_command_inner(app, id, params))
}

/// MARKUPIMPORT or REDLINE.IMPORT from a menu or typed alone: echoed as a command, then the
/// reviewed PDF from the file dialog. With no dialog (an agent's request, FILEDIA 0, no picker)
/// the history says how to give the file, since a UI command's error isn't shown (battle test
/// 0.7.8 #12: it did nothing, silently).
///
/// In Model space the command needs placement (`from`/`to` or `scale`+`at`); the menu echoes
/// what to type instead of silently placing at the origin.
fn import_markups(app: &mut CadApp, id: &str, name: &str) -> Result<Value, String> {
    app.session.echo(format!("Command: {}", id.to_ascii_uppercase()));
    let off = file_dialogs_off(app);
    match app.services.pick_pdf.as_ref().or(app.services.pick_open.as_ref()).map(|p| p()) {
        Some(Some(path)) => {
            // In Model space, prompt for placement instead of silently defaulting.
            if app.session.space() == cadaddy_engine::doc::Space::Model {
                let esc = path.replace('\\', "\\\\").replace('"', "\\\"");
                app.session.echo(format!(
                    "{name}: in Model space, specify placement. Type one of:\n  \
                     {id} {{\"path\": \"{esc}\", \"from\": [[px1,py1],[px2,py2]], \"to\": [[x1,y1],[x2,y2]]}}\n  \
                     {id} {{\"path\": \"{esc}\", \"scale\": 48, \"at\": [0,0]}}"
                ));
                return Err(format!("{name}: pass `from`/`to` or `scale`+`at` in Model space"));
            }
            app.run(id, json!({ "path": path })).inspect(|_| app.ui.dialog = Some("markups".into()))
        }
        // Cancelled.
        Some(None) if !off && !crate::dialog_refused() => Ok(Value::Null),
        _ => {
            let msg = format!("{name}: there is no file dialog here; run it with parameters, e.g. {id} {{\"path\": \"review.pdf\"}}");
            app.session.echo(msg.clone());
            Err(msg)
        }
    }
}

/// FILEDIA 0: file commands ask for the file name on the command line instead of opening a file
/// dialog, as scripts expect.
fn file_dialogs_off(app: &CadApp) -> bool {
    cadaddy_engine::sysvars::get(&app.session, "FILEDIA").and_then(|v| v.as_i64()) == Some(0)
}

/// A user's QSAVE: a drawing with no file yet picks one, and saving over a file that would lose
/// content asks first. `None` lets the engine save. JSON calls carry params and never get here;
/// they report the loss in their result instead.
fn user_qsave(app: &mut CadApp) -> Option<Result<Value, String>> {
    if app.session.state().is_ok_and(|s| s.path.is_none()) {
        return run_ui_command(app, "ui.saveas", &Value::Null);
    }
    app.hold_lossy_save().then_some(Ok(Value::Null))
}

fn run_ui_command_inner(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if params.is_null()
        && file_dialogs_off(app)
        && matches!(
            cadaddy_engine::cmd::resolve_alias(id).as_str(),
            "open" | "saveas" | "recover" | "xattach" | "imageattach" | "attach" | "dgnimport" | "dgnattach" | "dgnexport"
        )
    {
        return None;
    }
    // DGN files from the menus: the file dialog first (without one, the command asks).
    if params.is_null() && matches!(id, "dgnimport" | "dgnattach" | "dgnexport") {
        let picked = if id == "dgnexport" {
            let stem = app.session.state().map(|st| st.title.clone()).unwrap_or_else(|_| "Drawing".into());
            app.services.pick_save.as_ref().map(|f| f(&format!("{stem}.dgn")))
        } else {
            app.services.pick_open.as_ref().map(|f| f())
        };
        match picked {
            Some(Some(path)) => return Some(app.run(id, serde_json::json!({ "path": path }))),
            Some(None) => return Some(Ok(Value::Null)),
            None => {}
        }
    }
    // The steering wheel and the quick views are shown by the app.
    if let Some(r) = crate::navwheel::route(app, None, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::quickview::route(app, id, params) {
        return Some(r);
    }
    if let Some(result) = crate::spacemouse::route(app, id, params) {
        return Some(result);
    }
    if let Some(r) = crate::xrefs::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::bedit::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::managers::route(app, id, params) {
        return Some(r);
    }
    // Window ▸ Palette Windows: a palette into a window of its own, or back.
    if let Some(panel) = id.strip_prefix("ui.float.") {
        let operation = match crate::docking::Panel::parse(panel) {
            Ok(p) if app.ui.docking.is_detached(p) => "dock",
            Ok(_) => "detach",
            Err(e) => return Some(Err(e)),
        };
        return Some(crate::docking::command(app, false, &json!({"operation": operation, "panel": panel})));
    }
    if id == "ui.properties" {
        return Some(crate::palettes::my_properties_command(app, params));
    }
    if id == "ui.quickprops" {
        return Some(crate::quick::lists_command(app, params));
    }
    if matches!(id, "ui.dock" | "ui.dock.reset") {
        return Some(crate::docking::command(app, id == "ui.dock.reset", params));
    }
    if matches!(id, "ui.panel.properties" | "ui.panel.layers") {
        let panel = if id == "ui.panel.properties" { "properties" } else { "layers" };
        return Some(crate::docking::command(app, false, &json!({"operation":"open", "panel":panel})));
    }
    if id == "ui.panel.planstomodel" || (id == "planstomodel" && params.is_null()) {
        return Some(crate::planstomodel::open(app));
    }
    // Automation ▸ Validate opens its panel; Automation ▸ Takeoff (a click, no parameters) runs
    // the takeoff into its window. With parameters AUTOMATION.TAKEOFF is the engine's command.
    if id == crate::validatepalette::COMMAND {
        return Some(crate::validatepalette::open(app));
    }
    // Automation ▸ Job, Window ▸ Job, and JOB.START from a menu or typed alone open the Job
    // panel (its start form when no job runs); with parameters JOB.START is the engine's command.
    if id == crate::jobpalette::COMMAND || (id == crate::jobpalette::START && params.is_null()) {
        return Some(crate::jobpalette::open(app));
    }
    if id == crate::takeoffwin::COMMAND && params.is_null() {
        return Some(crate::takeoffwin::run(app));
    }
    // SYMBOLS typed or from a menu opens the symbol library palette, expanded.
    if id == "ui.panel.symbols" || (id == "symbols" && params.is_null()) {
        // A layout saved before the palette existed has no place for it: the first time it goes
        // under Properties in the right column; afterwards it returns where it was closed.
        let panel = crate::docking::Panel::Symbols;
        let first = !app.ui.docking.layout.contains(&panel) && !app.ui.docking.hidden.iter().any(|(p, _)| *p == panel);
        let open = crate::docking::command(app, false, &json!({"operation":"open", "panel":"symbols"}));
        if first && app.ui.docking.layout.contains(&crate::docking::Panel::Properties) {
            let _ = crate::docking::command(app, false, &json!({"operation":"move", "panel":"symbols", "target":"properties", "zone":"bottom"}));
        }
        let _ = crate::docking::command(app, false, &json!({"operation":"setStackOpen", "panel":"symbols", "open": true}));
        return Some(open);
    }
    if id == "ui.toggle.quickcalc" {
        return Some(crate::palettes::quickcalc::toggle(app));
    }
    // Explicit opens remain idempotent; typed QUICKCALC with JSON parameters uses the engine's CAL alias.
    if id == "ui.panel.quickcalc" || (matches!(id, "quickcalc" | "qc") && params.is_null()) {
        return Some(crate::palettes::quickcalc::open(app));
    }
    if let Some(r) = crate::plotstyles::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::options::route(app, id, params) {
        return Some(r);
    }
    let toggle = |b: &mut bool, p: &Value| {
        *b = p.get("on").and_then(Value::as_bool).unwrap_or(!*b);
    };
    // When a file command should ask for a file. The `ui.*` commands are the pickers; the engine's
    // OPEN/SAVEAS/QSAVE ask only when typed or chosen from a menu (no parameters), so JSON calls
    // never open a picker.
    let no_path =
        if id.starts_with("ui.") { params.is_null() || (params.get("path").is_none() && params.get("data").is_none()) } else { params.is_null() };
    if id == RECENT_CLEAR {
        app.ui.recent_files.clear();
        return Some(Ok(Value::Null));
    }
    if let Some(i) = id.strip_prefix(RECENT_ITEM).and_then(|n| n.parse::<usize>().ok()) {
        let Some(path) = app.ui.recent_files.get(i).cloned() else { return Some(Err(format!("no recent file {i}"))) };
        app.open_path(&path);
        return Some(Ok(Value::Null));
    }
    let r = match id {
        "ui.language" => {
            let Some(preference) = params.get("lang").and_then(Value::as_str).and_then(crate::i18n::Preference::parse) else {
                return Some(Err(format!("language must be {}", crate::i18n::Preference::codes())));
            };
            app.ui.interface_language = preference;
            let shown = app.language();
            if shown != preference.resolve(&app.system_languages) {
                app.set_status(match preference.resolve(&app.system_languages) {
                    "ko" => "No font covers the Korean interface, so it stays in English. Install a Hangul font (Malgun Gothic or Nanum Gothic), or build with a Hang/Kore craft-fonts face.",
                    "ja" => "No font covers the Japanese interface, so it stays in English. Install a Japanese font (Yu Gothic, Meiryo, Hiragino Sans or Noto Sans CJK JP).",
                    _ => "No Chinese font is installed, so the interface stays in English. Install one (Noto Sans CJK, for example) to use Chinese.",
                });
            }
            Ok(json!({"interfaceLanguage": preference.code(), "shown": shown}))
        }
        // Convert PDF to DWG (application menu) and PDF Import (Insert tab; PDFIMPORT typed
        // without a path, as AutoCAD asks for the file): pick the PDF, then the options dialog.
        "ui.convertpdf" => crate::pdfdlg::begin(app, true),
        "actmanager" => {
            app.ui.dialog = Some(crate::actionsdlg::DIALOG.into());
            Ok(Value::Null)
        }
        "cui" => {
            app.ui.dialog = Some(crate::customui::DIALOG.into());
            Ok(Value::Null)
        }
        "ui.customize" => crate::customui::command(app, params),
        // FILEDIA 0: PDFIMPORT asks for the file on the command line instead.
        "ui.pdfimport" if file_dialogs_off(app) => {
            app.start("pdfimport");
            Ok(Value::Null)
        }
        "ui.pdfimport" => crate::pdfdlg::begin(app, false),
        "pdfimport" if no_path && app.services.pick_pdf.is_some() && !file_dialogs_off(app) => crate::pdfdlg::begin(app, false),
        "ui.open" | "open" if no_path => {
            let picked = app.services.pick_open.as_ref().and_then(|f| f());
            if let Some(p) = picked {
                app.open_path(&p);
            }
            Ok(Value::Null)
        }
        // APPLOAD typed or chosen from a menu: the `.lsp` file picker, starting where the last
        // one came from. JSON calls carry `path` and never open one. A picked file is loaded as a
        // typed name is, through the interactive command, so a routine it starts that asks for a
        // point waits for it; on the web (no file system) it says to drop the file instead.
        "appload" | "ap" if params.is_null() => {
            if app.services.no_file_system {
                let hint = "APPLOAD: there is no file system here; drop a .lsp file on the window to load it";
                app.session.echo(hint.to_string());
                app.set_status(hint);
                return Some(Ok(Value::Null));
            }
            // FILEDIA 0 or an agent's request: the engine asks for the name on the command line.
            if file_dialogs_off(app) || crate::agent_call_active() {
                return None;
            }
            let pick = app.services.pick_lisp.as_ref()?;
            let dir = app.ui.last_lisp_dir.clone().unwrap_or_default();
            let Some(path) = pick(&dir) else { return Some(Ok(Value::Null)) };
            if let Some(dir) = std::path::Path::new(&path).parent().and_then(|p| p.to_str()).filter(|d| !d.is_empty()) {
                app.ui.last_lisp_dir = Some(dir.to_string());
            }
            if let Err(e) = app.session.start("appload") {
                return Some(Err(e.to_string()));
            }
            app.cmdline(&path);
            Ok(Value::Null)
        }
        // Pick a template (.dwt or .dxf) and start a new drawing from it.
        "ui.newtemplate" => {
            if let Some(p) = app.services.pick_open.as_ref().and_then(|f| f()) {
                return Some(app.session.execute("new", &json!({ "template": p })).map_err(|e| e.to_string()));
            }
            Ok(Value::Null)
        }
        // RECOVER from the menu or typed: pick the file. Without a picker the engine asks for the
        // file name on the command line.
        "recover" if no_path && app.services.pick_open.is_some() => {
            if let Some(p) = app.services.pick_open.as_ref().and_then(|f| f()) {
                let r = app.run("recover", json!({ "path": p }));
                app.opened(r);
            }
            Ok(Value::Null)
        }
        "ui.saveas" | "saveas" if no_path => {
            let title = app.session.state().map(|s| s.title.clone()).ok();
            let name = app.ui.save_format.suggested_name(title.as_deref());
            if let Some(p) = app.services.pick_save.as_ref().and_then(|f| f(&name)) {
                return Some(app.session.execute("saveas", &saveas_params(&app.ui, &app.session, &p)).map_err(|e| e.to_string()));
            }
            Ok(Value::Null)
        }
        "qsave" if no_path => return user_qsave(app),
        // EXPORTPDF from the menu or typed: ask where to save the PDF (PLOT and PRINT open the Plot
        // dialog, `managers::route`). JSON calls (scripts, control channel, MCP) always carry
        // params, never get here and never open a dialog.
        "exportpdf" if params.is_null() && app.session.state().is_ok() => {
            let pick = app.services.pick_save.as_ref()?;
            let title = app.session.state().map(|s| s.title.clone()).unwrap_or_default();
            let stem = std::path::Path::new(&title).file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty());
            let Some(path) = pick(&format!("{}.pdf", stem.unwrap_or_else(|| "Drawing".into()))) else { return Some(Ok(Value::Null)) };
            let r = app.session.execute("exportpdf", &json!({ "path": path })).map_err(|e| e.to_string());
            app.session.echo(match &r {
                Ok(_) => format!("Plotted to {path}"),
                Err(e) => e.clone(),
            });
            r
        }
        // The current drawing (or `{index}`) into a window of its own; all of them back.
        "ui.window.new" => {
            let index = params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()).unwrap_or(app.session.active);
            crate::tearoff::tear_off(app, index, None).map(|()| json!({ "windows": app.torn.len() }))
        }
        "newwindow" => {
            let index = params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()).unwrap_or(app.session.active);
            crate::tearoff::new_window(app, index).map(|()| json!({ "windows": app.torn.len() }))
        }
        "ui.window.dockall" => {
            for uid in app.torn.iter().map(|w| w.uid).collect::<Vec<_>>() {
                crate::tearoff::dock(app, uid);
            }
            Ok(json!({ "windows": 0 }))
        }
        "ui.agentlog" => {
            app.ui.dialog = Some(crate::agentdlg::DIALOG.into());
            Ok(Value::Null)
        }
        "ui.sample" => {
            let d = cadaddy_engine::sample::default_sample();
            app.session.open_drawing(d, "Bracket", None);
            app.canvas.zoom_pending = true;
            app.ui.start_tab = false;
            Ok(Value::Null)
        }
        "ui.toggle.toolsets" => {
            if params.get("on").and_then(Value::as_bool) == Some(true) {
                return Some(crate::docking::command(app, false, &json!({"operation":"open", "panel":"toolSets"})));
            }
            toggle(&mut app.ui.show_toolsets, params);
            Ok(Value::Null)
        }
        "ui.toggle.palettes" => {
            toggle(&mut app.ui.show_palettes, params);
            Ok(Value::Null)
        }
        "ui.toggle.ribbon" => {
            toggle(&mut app.ui.ribbon, params);
            Ok(Value::Null)
        }
        "ribbon" => {
            app.ui.ribbon = true;
            Ok(Value::Null)
        }
        "ribbonclose" => {
            app.ui.ribbon = false;
            Ok(Value::Null)
        }
        "ui.toggle.toolbar" => {
            toggle(&mut app.ui.show_toolbar, params);
            Ok(Value::Null)
        }
        "ui.toggle.filetabs" => {
            toggle(&mut app.ui.show_file_tabs, params);
            Ok(Value::Null)
        }
        // Typed or chosen from a menu or the tool bar: ask for the file (or show the preview).
        "export" | "exp" | "import" | "imp" | "publish" | "preview" | "pre" if params.is_null() && app.session.state().is_ok() => {
            return Some(crate::exchange::route(app, id));
        }
        "ui.toggle.statusbar" => {
            toggle(&mut app.ui.show_status_bar, params);
            Ok(Value::Null)
        }
        "ui.toggle.cmdline" => {
            toggle(&mut app.ui.show_command_line, params);
            Ok(Value::Null)
        }
        "ui.toggle.systemcursor" => {
            toggle(&mut app.ui.system_cursor, params);
            Ok(Value::Null)
        }
        // 3DWALK and 3DFLY: walk mode in the drawing's tab, walking or flying (switching when it
        // is already open).
        "3dwalk" | "3dw" | "3dfly" | "3df" => {
            let fly = matches!(id, "3dfly" | "3df");
            if app.walk.is_none()
                && let Err(e) = crate::walk::open(app)
            {
                return Some(Err(e));
            }
            if let Some(w) = app.walk.as_mut() {
                w.walker.fly = fly;
                w.walker.vz = 0.0;
            }
            Ok(json!({ "mode": if fly { "fly" } else { "walk" } }))
        }
        // Orbit the 3D view for `frames` frames (2° each); `ui.inspect` reports the frames per
        // second in `perf3d.benchFps`.
        "ui.bench3d" => {
            let frames = params.get("frames").and_then(Value::as_u64).unwrap_or(240).clamp(1, 100_000) as u32;
            crate::shaded::bench(app, frames);
            Ok(Value::Null)
        }
        "ui.gpu" => {
            // `{"lose": true}`: lose the graphics device as a driver reset or a GPU out of memory
            // would, to test the recovery (the window is made again on a new device).
            if params.get("lose").and_then(Value::as_bool) == Some(true) {
                return Some(Ok(crate::devicelost::lose_device(app)));
            }
            // The 3D views' GPU limits; forced ones for tests and machines that misreport.
            if params.get("reset").and_then(Value::as_bool) == Some(true) {
                app.gpu_caps = app.wgpu_rs.as_ref().map_or_else(crate::gpucaps::GpuCaps::default, crate::gpucaps::GpuCaps::detect);
            } else if params.is_object() {
                app.gpu_caps.force(params);
            }
            app.canvas.shade.reset_gpu();
            if let Some(w) = app.walk.as_mut() {
                // (Uploaded again too: a new renderer starts empty.)
                w.reset_gpu();
            }
            Ok(app.gpu_caps.json())
        }
        // A saved camera tour rendered to frames (and an MP4 with ffmpeg), for agents and scripts.
        "ui.walk.export" => crate::walk::export::run(app, params),
        "ui.walk" => {
            // Toggles: opens walk mode on the active drawing, or goes back to the canvas.
            if app.walk.is_some() {
                crate::walk::close(app);
                Ok(Value::Null)
            } else {
                crate::walk::open(app).map(|()| Value::Null)
            }
        }
        "ui.toggle.viewcube" => {
            toggle(&mut app.ui.show_viewcube, params);
            Ok(Value::Null)
        }
        "ui.toggle.ucsicon" => {
            toggle(&mut app.ui.show_ucs_icon, params);
            Ok(Value::Null)
        }
        "ui.toggle.menubar" | "menubar" => {
            toggle(&mut app.ui.in_window_menu, params);
            Ok(Value::Null)
        }
        "ui.theme.system" | "ui.theme.light" | "ui.theme.dark" | "ui.theme.high-contrast" => {
            let pref = crate::theme::ThemePref::parse(id.trim_start_matches("ui.theme.")).unwrap_or_default();
            set_theme(app, pref)
        }
        // `{"theme": "system"|"light"|"dark"}` sets the choice; without it, reports it.
        // Interface size apart from the OS scaling: `{"scale": 1.25}` (or the menu's presets).
        "ui.scale" | "ui.scale.100" | "ui.scale.125" | "ui.scale.150" | "ui.scale.200" => {
            let preset = id.strip_prefix("ui.scale.").and_then(|p| p.parse::<f32>().ok()).map(|p| p / 100.0);
            match preset.or_else(|| params.get("scale").and_then(Value::as_f64).map(|v| v as f32)) {
                Some(s) if s.is_finite() && (0.5..=3.0).contains(&s) => {
                    app.ui.ui_scale = s;
                    Ok(json!({ "scale": s }))
                }
                Some(_) => Err("scale must be from 0.5 to 3 (50 % to 300 %)".into()),
                None => Ok(json!({ "scale": app.ui.ui_scale })),
            }
        }
        "ui.theme" => match params.get("theme").and_then(Value::as_str) {
            Some(name) => match crate::theme::ThemePref::parse(name) {
                Some(pref) => set_theme(app, pref),
                None => Err(format!("unknown theme \"{name}\" (system, light, dark or high-contrast)")),
            },
            None => Ok(theme_json(app)),
        },
        "ui.animations.system" | "ui.animations.on" | "ui.animations.off" => {
            let pref = crate::animation::AnimationPref::parse(id.trim_start_matches("ui.animations.")).unwrap_or_default();
            Ok(set_animations(app, pref))
        }
        // `{"animations": "system"|"on"|"off"}` sets the choice; without it, reports it.
        "ui.animations" => match params.get("animations").and_then(Value::as_str) {
            Some(name) => match crate::animation::AnimationPref::parse(name) {
                Some(pref) => Ok(set_animations(app, pref)),
                None => Err(format!("unknown animations choice \"{}\" (system, on or off)", name.chars().take(40).collect::<String>())),
            },
            None => Ok(animations_json(app)),
        },
        "ui.saveformat.cdy" | "ui.saveformat.dxf" | "ui.saveformat.dwg" => {
            let format = crate::SaveFormat::parse(id.trim_start_matches("ui.saveformat.")).unwrap_or_default();
            Ok(set_save_format(app, format))
        }
        // `{"format": "cdy"|"dxf"|"dwg"}` sets the default save format for new drawings; without it,
        // reports it.
        "ui.saveformat" => match params.get("format").and_then(Value::as_str) {
            Some(name) => match crate::SaveFormat::parse(name) {
                Some(format) => Ok(set_save_format(app, format)),
                None => Err(format!("unknown save format \"{name}\" (cdy, dxf or dwg)")),
            },
            None => Ok(json!({ "saveFormat": app.ui.save_format.as_str() })),
        },
        // `{"version": "2000"…"2018"}` sets the version new drawings are saved in; without it,
        // reports it.
        id if id.starts_with("ui.saveversion") => {
            let name = id
                .strip_prefix("ui.saveversion.")
                .map(str::to_string)
                .or_else(|| params.get("version").map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)));
            match name {
                Some(name) => match crate::SaveVersion::parse(&name) {
                    Some(v) => {
                        app.ui.save_version = v.year().to_string();
                        app.session.echo(format!("New drawings will be saved as version {v}"));
                        Ok(json!({ "saveVersion": app.ui.save_version }))
                    }
                    None => Err(format!("unknown version \"{}\" (2000, 2004, 2007, 2010, 2013 or 2018)", name.chars().take(40).collect::<String>())),
                },
                None => Ok(json!({ "saveVersion": app.ui.save_version })),
            }
        }
        "ui.hidepalettes" => {
            app.ui.show_palettes = false;
            app.ui.show_toolsets = false;
            Ok(Value::Null)
        }
        "ui.resetpalettes" => {
            let (menu, theme, interface_language, save_format) = (app.ui.in_window_menu, app.ui.theme, app.ui.interface_language, app.ui.save_format);
            let (animations, save_version) = (app.ui.animations, std::mem::take(&mut app.ui.save_version));
            app.ui = crate::UiState { in_window_menu: menu, theme, animations, interface_language, save_format, save_version, ..Default::default() };
            Ok(Value::Null)
        }
        "ui.start" => {
            app.ui.start_tab = true;
            Ok(Value::Null)
        }
        // The expanded command history (AutoCAD's text window; TEXTSCR opens it).
        "ui.toggle.history" | "textscr" => {
            let open = json!({"on": true});
            toggle(&mut app.cmd.expanded, if id == "textscr" { &open } else { params });
            Ok(json!({ "on": app.cmd.expanded }))
        }
        // `{"lines": n}`: how many history lines show above the command line (0–12); without it, reports it.
        "ui.cmdline.lines" => {
            if let Some(n) = params.get("lines").and_then(Value::as_u64) {
                app.ui.history_lines = n.min(crate::cmdline::MAX_LINES as u64) as usize;
            }
            Ok(json!({ "lines": app.ui.history_lines }))
        }
        // `{"percent": 0–80}`: the command line's transparency; without it, reports it.
        "ui.cmdline.transparency" => match params.get("percent").map(|v| v.as_u64().filter(|p| *p <= 80)) {
            Some(None) => Err("percent must be 0 to 80".to_string()),
            Some(Some(p)) => {
                app.ui.cmdline_transparency = p as u8;
                Ok(json!({ "percent": p }))
            }
            None => Ok(json!({ "percent": app.ui.cmdline_transparency })),
        },
        // AutoComplete settings: `{enabled?, sysvars?, midString?}` (booleans), or `{toggle: name}`.
        "ui.autocomplete" => {
            let a = &mut app.ui.autocomplete;
            match params.get("toggle").and_then(Value::as_str) {
                Some("enabled") => a.enabled = !a.enabled,
                Some("sysvars") => a.sysvars = !a.sysvars,
                Some("midString") => a.mid_string = !a.mid_string,
                Some(other) => return Some(Err(format!("unknown setting \"{other}\" (enabled, sysvars or midString)"))),
                None => {}
            }
            for (k, f) in [("enabled", &mut a.enabled), ("sysvars", &mut a.sysvars), ("midString", &mut a.mid_string)] {
                if let Some(b) = params.get(k).and_then(Value::as_bool) {
                    *f = b;
                }
            }
            Ok(json!({ "enabled": a.enabled, "sysvars": a.sysvars, "midString": a.mid_string }))
        }
        "ui.cmdline.clear" => {
            app.session.log.clear();
            Ok(Value::Null)
        }
        "ui.dialog.language"
        | "ui.dialog.layers"
        | "ui.dialog.blocks"
        | "ui.dialog.dsettings"
        | "ui.dialog.about"
        | "ui.dialog.qselect"
        | "ui.dialog.parameters" => {
            app.ui.dialog = Some(id.trim_start_matches("ui.dialog.").to_string());
            Ok(Value::Null)
        }
        "ui.dialog.commands" => {
            // F1 / Help: the page of the named command, else of the running one, else the list.
            let named = params.get("command").and_then(Value::as_str);
            open_help(app, named);
            Ok(Value::Null)
        }
        "ui.dialog.close" => {
            app.ui.dialog = None;
            Ok(Value::Null)
        }
        "ui.quit" => {
            app.quit_requested = true;
            Ok(Value::Null)
        }
        "ui.noop" => Ok(Value::Null),
        "ui.update.check" => {
            crate::update::check_now(app);
            Ok(Value::Null)
        }
        // The update-gate drives the card programmatically (no mouse clicks needed).
        "ui.update.status" => {
            let phase = match &app.update.phase {
                crate::update::Phase::Idle => "idle",
                crate::update::Phase::Checking { .. } => "checking",
                crate::update::Phase::Available(_) => "available",
                crate::update::Phase::Downloading(_) => "downloading",
                crate::update::Phase::Ready(_) => "ready",
                crate::update::Phase::Failed(_) => "failed",
            };
            let version = match &app.update.phase {
                crate::update::Phase::Available(r) | crate::update::Phase::Downloading(r) | crate::update::Phase::Ready(r) => {
                    Some(r.version.as_str())
                }
                _ => None,
            };
            let mut v = json!({ "phase": phase, "showing": app.update.showing, "scripted": app.has_control_channel() });
            if let Some(ver) = version {
                v["version"] = json!(ver);
            }
            Ok(v)
        }
        "ui.update.accept" => {
            // Same as clicking the "Update" button on the card.
            if let crate::update::Phase::Available(r) = &app.update.phase {
                let r = r.clone();
                if let Some(u) = &app.updater {
                    if u.can_install() {
                        u.download(&r);
                        app.update.phase = crate::update::Phase::Downloading(r);
                        Ok(json!({ "downloading": true }))
                    } else {
                        Err("this build can't install updates".into())
                    }
                } else {
                    Err("no updater".into())
                }
            } else {
                Err(format!("update not available (phase: {:?})", app.update.phase))
            }
        }
        "ui.update.restart" => {
            // Same as clicking "Restart Now": installs and relaunches.
            if matches!(app.update.phase, crate::update::Phase::Ready(_)) {
                if let Some(u) = &app.updater {
                    u.relaunch_after_install();
                }
                app.quit_requested = true;
                Ok(json!({ "restarting": true }))
            } else {
                Err(format!("update not ready (phase: {:?})", app.update.phase))
            }
        }
        // The feedback form and the fundraiser open in the browser ([`crate::support`]).
        "ui.dialog.aliases" => {
            app.ui.dialog = Some("aliasedit".into());
            Ok(Value::Null)
        }
        "ui.shortcuts" => crate::aliasdlg::run(app, params),
        "ui.workspace.drafting" | "ui.workspace.modeling" | "ui.workspace.electrical" => {
            let name = match id {
                "ui.workspace.modeling" => "3D Modeling",
                "ui.workspace.electrical" => "Electrical",
                _ => cadaddy_engine::DEFAULT_WORKSPACE,
            };
            crate::workspaces::set(app, name).map(|()| json!({ "current": name }))
        }
        "ui.workspace.save" => {
            app.ui.dialog = Some("workspace.save".into());
            Ok(Value::Null)
        }
        "ui.workspace.settings" => {
            app.ui.dialog = Some("workspace.settings".into());
            Ok(Value::Null)
        }
        "workspace" => crate::workspaces::run(app, params),
        "navbar" => crate::workspaces::run_navbar(app, params),
        "blockspalette" => {
            app.ui.dialog = Some("blocks".into());
            Ok(Value::Null)
        }
        "toolpalettes" if params.is_null() => {
            app.ui.dialog = Some("toolpalettes".into());
            Ok(Value::Null)
        }
        "toolpalettes" => crate::toolpalettes::run(app, params),
        "undohistory" | "commandhistory" if params.is_null() => {
            app.ui.dialog = Some(id.to_string());
            Ok(Value::Null)
        }
        "ui.dialog.commandhistory" => {
            app.ui.dialog = Some("commandhistory".into());
            Ok(Value::Null)
        }
        "ui.savescript" => {
            crate::historypalettes::save_script(app);
            Ok(Value::Null)
        }
        "ui.diag" => {
            app.ui.dialog = Some("diag".into());
            Ok(Value::Null)
        }
        "ui.feedback" | "ui.feature" | "ui.donate" => {
            let url = match id {
                "ui.feedback" => crate::support::feedback_url("bug"),
                "ui.feature" => crate::support::feedback_url("idea"),
                _ => crate::support::donate_url(),
            };
            app.pending_url = Some(url.clone());
            Ok(json!({ "url": url }))
        }
        // From a menu or typed, closing asks about unsaved changes; JSON calls close without asking.
        "close" if params.is_null() => {
            app.request_close(None);
            Ok(Value::Null)
        }
        "closeall" if params.is_null() => {
            app.request_close_all();
            Ok(Value::Null)
        }
        "layer" | "la" | "layers" if params.is_null() => {
            app.ui.dialog = Some("layers".into());
            Ok(Value::Null)
        }
        // Typed or menu-invoked (no parameters) these open their dialogs; JSON calls run the command.
        "aliasedit" if params.is_null() => {
            app.ui.dialog = Some("aliasedit".into());
            Ok(Value::Null)
        }
        "adcenter" | "dc" | "adc" | "dcenter" if params.is_null() => {
            app.ui.dialog = Some("adcenter".into());
            Ok(Value::Null)
        }
        // From the menu or typed: the scan file from the file dialog.
        "pointcloudattach" | "pcattach" if params.is_null() => match app.services.pick_open.as_ref().map(|p| p()) {
            Some(Some(path)) => app.run("pointcloudattach", json!({ "path": path })),
            Some(None) => Ok(Value::Null),
            None => {
                Err("POINTCLOUDATTACH: there is no file dialog here; run it with parameters, e.g. pointcloudattach {\"path\": \"scan.las\"}".into())
            }
        },
        "clashdetect" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::clashpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "countlist" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::countpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "review.log" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::agentpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "project.rules.list" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::projrulespalette::DIALOG.into());
            Ok(Value::Null)
        }
        "mepreview" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::meppalette::DIALOG.into());
            Ok(Value::Null)
        }
        "drywallpalette" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::drywallpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "markups" if params.is_null() => {
            app.ui.dialog = Some("markups".into());
            Ok(Value::Null)
        }
        "ui.dialog.markups" => {
            app.ui.dialog = Some("markups".into());
            Ok(Value::Null)
        }
        "rfilist" => {
            app.ui.dialog = Some(crate::rfipalette::DIALOG.into());
            Ok(Value::Null)
        }
        "levels" => {
            app.ui.dialog = Some(crate::levelspalette::DIALOG.into());
            Ok(Value::Null)
        }
        "ifcmodel" => {
            app.ui.dialog = Some(crate::ifcpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "parttree" => {
            app.ui.dialog = Some(crate::partpalette::DIALOG.into());
            Ok(Value::Null)
        }
        "ltypeeditor" => {
            app.ui.dialog = Some(crate::lteditor::LINETYPE.into());
            Ok(Value::Null)
        }
        "pateditor" => {
            app.ui.dialog = Some(crate::lteditor::PATTERN.into());
            Ok(Value::Null)
        }
        // From the menu or the palette: the IFC file from the file dialog, then the palette.
        "ifc.open" if params.is_null() => match app.services.pick_open.as_ref().map(|p| p()) {
            Some(Some(path)) => app.run("ifc.open", json!({ "path": path })).inspect(|_| app.ui.dialog = Some(crate::ifcpalette::DIALOG.into())),
            Some(None) => Ok(Value::Null),
            None => Err("IFC.OPEN: there is no file dialog here; run it with parameters, e.g. ifc.open {\"path\": \"model.ifc\"}".into()),
        },
        "bcf.import" if params.is_null() => match app.services.pick_open.as_ref().map(|p| p()) {
            Some(Some(path)) => app.run("bcf.import", json!({ "path": path })),
            Some(None) => Ok(Value::Null),
            None => Err("BCF.IMPORT: there is no file dialog here; run it with parameters, e.g. bcf.import {\"path\": \"issues.bcf\"}".into()),
        },
        // The save dialogs below ask before they name an existing file: the export may replace it.
        "cobie.export" if params.is_null() => match app.services.pick_save.as_ref().map(|p| p("COBie.xlsx")) {
            Some(Some(path)) => app.run("cobie.export", json!({ "path": path, "force": true })).inspect(|r| {
                let errors = r["validation"]["errors"].as_u64().unwrap_or(0);
                app.set_status(if errors == 0 {
                    format!("COBie: {path}")
                } else {
                    format!("COBie: {path} ({errors} problems: cobie.validate lists them)")
                });
            }),
            Some(None) => Ok(Value::Null),
            None => Err("COBIE.EXPORT: there is no file dialog here; run it with parameters, e.g. cobie.export {\"path\": \"COBie.xlsx\"}".into()),
        },
        "handover.schedules" if params.is_null() => match app.services.pick_save.as_ref().map(|p| p("Schedules.xlsx")) {
            Some(Some(path)) => app.run("handover.schedules", json!({ "path": path, "force": true })),
            Some(None) => Ok(Value::Null),
            None => Err(
                "HANDOVER.SCHEDULES: there is no file dialog here; run it with parameters, e.g. handover.schedules {\"path\": \"Schedules.xlsx\"}"
                    .into(),
            ),
        },
        // From the menu: where to save, then the export (without a path the command returns the bytes).
        "dwfout" | "dwfxout" if params.is_null() => {
            let (default, name) = if id == "dwfout" { ("drawing.dwf", "DWFOUT") } else { ("drawing.dwfx", "DWFXOUT") };
            match app.services.pick_save.as_ref().map(|p| p(default)) {
                Some(Some(path)) => app.run(id, json!({ "path": path })),
                Some(None) => Ok(Value::Null),
                None => Err(format!("{name}: there is no file dialog here; run it with parameters, e.g. {id} {{\"path\": \"{default}\"}}")),
            }
        }
        "bcf.export" if params.is_null() => match app.services.pick_save.as_ref().map(|p| p("issues.bcf")) {
            Some(Some(path)) => app.run("bcf.export", json!({ "path": path, "force": true })),
            Some(None) => Ok(Value::Null),
            None => Err("BCF.EXPORT: there is no file dialog here; run it with parameters, e.g. bcf.export {\"path\": \"issues.bcf\"}".into()),
        },
        "fourd" => {
            app.ui.dialog = Some(crate::fourdpalette::DIALOG.into());
            Ok(Value::Null)
        }
        // From the menu: pick the schedule, then show it in the 4D palette.
        "fourd.import" if params.is_null() => {
            app.session.echo("Command: FOURD.IMPORT".to_string());
            match app.services.pick_open.as_ref().map(|p| p()) {
                Some(Some(path)) => {
                    app.run("fourd.import", json!({ "path": path })).inspect(|_| app.ui.dialog = Some(crate::fourdpalette::DIALOG.into()))
                }
                Some(None) if !file_dialogs_off(app) && !crate::dialog_refused() => Ok(Value::Null),
                _ => {
                    let msg = "FOURD.IMPORT: there is no file dialog here; run it with parameters, e.g. fourd.import {\"path\": \"schedule.csv\"}"
                        .to_string();
                    app.session.echo(msg.clone());
                    Err(msg)
                }
            }
        }
        "elementtags" => {
            app.ui.dialog = Some(crate::tagspalette::DIALOG.into());
            Ok(Value::Null)
        }
        // From the menu or typed: the reviewed PDF from the file dialog.
        // From the menu: pick the reviewed PDF, then its markups go on a layer per reviewer.
        "redline.import" if params.is_null() => import_markups(app, "redline.import", "IMPORT REDLINE MARKUPS"),
        "markupimport" if params.is_null() => import_markups(app, "markupimport", "MARKUPIMPORT"),
        // From the menu or the Start page: the Convert Drawings window.
        "dwgconvert" | "cdyconvert" if params.is_null() => {
            app.ui.dialog = Some(crate::convertdlg::DIALOG.into());
            Ok(Value::Null)
        }
        "etransmit" if params.is_null() => {
            app.ui.dialog = Some("etransmit".into());
            Ok(Value::Null)
        }
        "standards" | "checkstandards" | "laytrans" if params.is_null() => {
            app.ui.dialog = Some(id.to_ascii_lowercase());
            Ok(Value::Null)
        }
        "sheetset" | "ssm" if params.is_null() => crate::sheetsets::open(app),
        "qselect" | "qs" if params.is_null() => {
            app.ui.dialog = Some("qselect".into());
            Ok(Value::Null)
        }
        // Typed or picked: the Object Selection Filters dialog.
        "filter" | "fi" if params.is_null() => {
            app.ui.dialog = Some(crate::filterdlg::DIALOG.into());
            Ok(Value::Null)
        }
        // Typed or from the menu: the Insert Hyperlink dialog (objects selected first).
        "hyperlink" if params.is_null() => {
            crate::hyperlinks::start(app);
            Ok(Value::Null)
        }
        // Typed or from the menu: the Materials Browser (its layer row is MATERIALATTACH's dialog).
        "materials" | "mat" | "rmat" | "materialattach" if params.is_null() => {
            app.ui.dialog = Some(crate::materials::DIALOG.into());
            Ok(Value::Null)
        }
        // Typed or from the menu: the Plot Stamp dialog. JSON calls keep running the command.
        "plotstamp" if params.is_null() && app.session.state().is_ok() => {
            crate::plotstampdlg::open(app);
            Ok(Value::Null)
        }
        // Typed or from the menu: the Drawing Properties dialog and the System Variable Monitor.
        "dwgprops" if params.is_null() && app.session.state().is_ok() => {
            crate::dwgpropsdlg::open(app);
            Ok(Value::Null)
        }
        "sysvarmonitor" if params.is_null() => {
            app.ui.dialog = Some(crate::dwgpropsdlg::MONITOR.into());
            Ok(Value::Null)
        }
        "units" | "un" if params.is_null() => {
            app.ui.dialog = Some("units".into());
            Ok(Value::Null)
        }
        "parameters" | "par" if params.is_null() => {
            app.ui.dialog = Some("parameters".into());
            Ok(Value::Null)
        }
        "parametersclose" if params.is_null() => {
            if app.ui.dialog.as_deref() == Some("parameters") {
                app.ui.dialog = None;
            }
            Ok(Value::Null)
        }
        "dsettings" | "ds" | "se" if params.is_null() => {
            app.ui.dialog = Some("dsettings".into());
            Ok(Value::Null)
        }
        // Typed or from a menu (no parameters): the Hatch and Gradient dialog (HPDLGMODE 1) and the
        // Hatch Edit dialog. -HATCH, -HATCHEDIT and JSON calls keep the command line and the JSON form.
        "hatch" | "h" | "bh" | "gradient" | "gd" if params.is_null() && crate::hatchdlg::dialog_on(app) => {
            crate::hatchdlg::open_create(app, matches!(id, "gradient" | "gd"));
            Ok(Value::Null)
        }
        // TOLERANCE typed or from the menu: the Geometric Tolerance dialog (the JSON form and
        // scripts keep the command line).
        "tolerance" | "tol" if params.is_null() && app.session.state().is_ok() => {
            crate::toldlg::open_new(app);
            Ok(Value::Null)
        }
        // Typed or from a menu: the Data Extraction wizard. -DATAEXTRACTION and JSON calls keep
        // the command line and the JSON form.
        "dataextraction" | "dx" | "eattext" if params.is_null() && app.session.state().is_ok() => {
            crate::extractdlg::open(app);
            Ok(Value::Null)
        }
        // Typed or from a menu: the Check Spelling dialog. -SPELL and JSON calls keep the command
        // line and the JSON form.
        "spell" | "sp" if params.is_null() && app.session.state().is_ok() => {
            crate::spelldlg::open(app);
            Ok(Value::Null)
        }
        // Typed or from Format ▸ Layer States Manager…: the dialog. JSON calls list the states.
        "layerstate" | "las" if params.is_null() && app.session.state().is_ok() => {
            crate::layerstates::open(app, None);
            Ok(Value::Null)
        }
        "hatchedit" | "he" if params.is_null() && app.session.state().is_ok() => {
            crate::hatchdlg::open_edit(app);
            Ok(Value::Null)
        }
        // Typed alone or from a menu: the Purge, Find and Replace and Select Color dialogs.
        // -PURGE and a typed line with more after the command (`color 1`) keep the command line.
        "purge" | "pu" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some("purge".into());
            Ok(Value::Null)
        }
        "laywalk" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::laywalkdlg::DIALOG.into());
            Ok(Value::Null)
        }
        // From the menu or the ribbon: the Layer Merge / Layer Delete dialogs. JSON calls and typed
        // lines keep running the command.
        "laymrg" | "laydel" if params.is_null() && app.session.state().is_ok() => {
            crate::layerremovedlg::open(app, id == "laydel");
            Ok(Value::Null)
        }
        "activity" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some(crate::activitypalette::DIALOG.into());
            Ok(Value::Null)
        }
        "find" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some("find".into());
            Ok(Value::Null)
        }
        "color" | "col" | "colour" if params.is_null() && app.session.state().is_ok() => {
            app.ui.dialog = Some("color".into());
            Ok(Value::Null)
        }
        "rhaiedit" if params.is_null() => {
            app.ui.dialog = Some(crate::scripteditor::DIALOG.into());
            Ok(Value::Null)
        }
        "properties" | "pr" | "props" | "ch" if params.is_null() => {
            crate::docking::command(app, false, &json!({"operation":"open", "panel":"properties"}))
        }
        _ => return None,
    };
    Some(r)
}

/// SAVEAS parameters for a path picked in the Save dialog: a drawing that has no file yet is saved
/// in the default save version; one opened from a file keeps that file's version.
pub(crate) fn saveas_params(ui: &crate::UiState, session: &cadaddy_engine::Session, path: &str) -> Value {
    let untitled = session.state().is_ok_and(|s| s.path.is_none());
    // The version is a DWG/DXF one: a .cdy file has none.
    if cadaddy_engine::cmd::file::is_cdy(path) {
        return json!({ "path": path });
    }
    match crate::SaveVersion::parse(&ui.save_version) {
        Some(v) if untitled => json!({ "path": path, "version": v.year() }),
        _ => json!({ "path": path }),
    }
}

fn set_save_format(app: &mut CadApp, format: crate::SaveFormat) -> Value {
    app.ui.save_format = format;
    app.session.echo(format!("New drawings will be saved as {}", format.as_str().to_ascii_uppercase()));
    json!({ "saveFormat": format.as_str() })
}

fn set_theme(app: &mut CadApp, pref: crate::theme::ThemePref) -> Result<Value, String> {
    app.ui.theme = pref;
    Ok(theme_json(app))
}

/// The theme choice and, for an explicit choice, the theme it shows (System resolves on the next
/// frame against the OS appearance; see `ui.inspect` → `theme`).
fn theme_json(app: &CadApp) -> Value {
    let shown = match app.ui.theme {
        crate::theme::ThemePref::System => app.shown_theme(),
        p => p.resolve(None),
    };
    json!({ "theme": app.ui.theme.as_str(), "shown": if shown == egui::Theme::Light { "light" } else { "dark" } })
}

fn set_animations(app: &mut CadApp, pref: crate::animation::AnimationPref) -> Value {
    app.ui.animations = pref;
    let shown = if app.shows_animations() { "on" } else { "off" };
    app.session.echo(match pref {
        crate::animation::AnimationPref::System => format!("Animation effects follow the system setting ({shown})"),
        _ => format!("Animation effects are {shown}"),
    });
    animations_json(app)
}

/// The animation effects choice and whether the interface animates with it (System resolves
/// against the OS setting).
fn animations_json(app: &CadApp) -> Value {
    json!({ "animations": app.ui.animations.as_str(), "shown": app.shows_animations() })
}

/// A menu entry.
#[derive(Clone, Debug)]
pub enum Entry {
    Item { label: String, id: String, shortcut: Option<String>, enabled: bool },
    Sub { label: String, children: Vec<Entry> },
}

/// The full menu tree from the command registry plus UI commands, in registration order.
pub fn tree(app: &CadApp) -> Vec<(String, Vec<Entry>)> {
    let mut out: Vec<(String, Vec<Entry>)> = MENUS.iter().map(|m| (m.to_string(), Vec::new())).collect();
    let mut add = |path: &[&str], label: &str, id: &str, shortcut: Option<&str>, enabled: bool| {
        let Some((top, rest)) = path.split_first() else { return };
        let Some((_, entries)) = out.iter_mut().find(|(m, _)| m == top) else { return };
        let mut cur = entries;
        let n = rest.len();
        for (i, seg) in rest.iter().enumerate() {
            if i + 1 == n {
                cur.push(Entry::Item {
                    label: if seg.is_empty() { label.to_string() } else { seg.to_string() },
                    id: id.to_string(),
                    shortcut: shortcut.map(str::to_string),
                    enabled,
                });
            } else {
                let pos = cur.iter().position(|e| matches!(e, Entry::Sub { label, .. } if label == seg));
                let idx = match pos {
                    Some(p) => p,
                    None => {
                        cur.push(Entry::Sub { label: seg.to_string(), children: Vec::new() });
                        cur.len() - 1
                    }
                };
                let Some(Entry::Sub { children, .. }) = cur.get_mut(idx) else { return };
                cur = children;
            }
        }
    };
    for c in cadaddy_engine::command_specs() {
        if !c.menu.is_empty() {
            add(c.menu, c.label, c.id, c.shortcut, (c.enabled)(&app.session).is_ok());
        }
    }
    for (id, label, menu, sc) in UI_COMMANDS {
        if !menu.is_empty() {
            add(menu, label, id, *sc, true);
        }
    }
    if let Some((_, file)) = out.iter_mut().find(|(m, _)| m == "File") {
        let at = file.iter().position(|e| matches!(e, Entry::Item { id, .. } if id == "open")).map_or(0, |i| i + 1);
        file.insert(at, Entry::Sub { label: OPEN_RECENT.into(), children: recent_entries(app) });
    }
    out
}

/// The items of File ▸ Open Recent: the recent files by name, newest first, then Clear Recent Files.
pub fn recent_entries(app: &CadApp) -> Vec<Entry> {
    let mut entries: Vec<Entry> = app
        .ui
        .recent_files
        .iter()
        .enumerate()
        .map(|(i, path)| Entry::Item { label: file_name(path), id: format!("{RECENT_ITEM}{i}"), shortcut: None, enabled: true })
        .collect();
    let enabled = !app.ui.recent_files.is_empty();
    entries.push(Entry::Item { label: CLEAR_RECENT.into(), id: RECENT_CLEAR.into(), shortcut: None, enabled });
    entries
}

/// The file name of `path` (the whole path when it has none).
pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string())
}

/// Turn a registry shortcut ("Cmd+Shift+Z") into the form shown on this platform: macOS symbols ("⇧⌘Z") or
/// Windows/Linux text ("Ctrl+Shift+Z"). `mac` comes from the runtime OS (`ctx.os()`), so the web build is right too.
pub(crate) fn shortcut_label(s: &str, mac: bool) -> String {
    if !mac {
        // Redo is Ctrl+Y on Windows and Linux (Ctrl+Shift+Z works too); macOS keeps ⇧⌘Z.
        if s == "Cmd+Shift+Z" {
            return "Ctrl+Y".into();
        }
        return s.replace("Cmd+", "Ctrl+");
    }
    let shift = if s.contains("Shift+") { "⇧" } else { "" };
    let cmd = if s.contains("Cmd+") { "⌘" } else { "" };
    format!("{shift}{cmd}{}", s.replace("Cmd+", "").replace("Shift+", ""))
}

pub(crate) fn entry_ui(ui: &mut egui::Ui, e: &Entry, clicked: &mut Option<String>) {
    match e {
        Entry::Item { label, id, shortcut, enabled } => {
            let mut b = egui::Button::new(crate::i18n::t(label));
            if let Some(s) = shortcut {
                b = b.shortcut_text(shortcut_label(s, ui.ctx().os().is_mac()));
            }
            let resp = ui.add_enabled(*enabled, b);
            // Agents see it as a menu item (`ui.elements`); a submenu's sizing pass draws nothing.
            if ui.is_rect_visible(resp.rect) {
                crate::control::record_widget(ui, &resp, &crate::i18n::t(label), "menuitem", None);
            }
            note_hover(&resp, id);
            if resp.clicked() {
                *clicked = Some(id.clone());
                ui.close();
            }
        }
        Entry::Sub { label, children } => {
            ui.menu_button(crate::i18n::menu(label), |ui| {
                for c in children {
                    entry_ui(ui, c, clicked);
                }
            });
        }
    }
}

pub fn menu_bar(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = crate::theme::Tokens::get();
    let tree = tree(app);
    let mut clicked = None;
    egui::Panel::top("cc_menubar").exact_size(22.0).frame(egui::Frame::NONE.fill(t.chrome_dark).inner_margin(egui::Margin::symmetric(6, 0))).show(
        ui,
        |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                // A right-to-left interface starts the menus at the right edge.
                let layout = if crate::i18n::rtl() { egui::Layout::right_to_left(egui::Align::Center) } else { *ui.layout() };
                ui.with_layout(layout, |ui| {
                    // Titles first, so a hovered title can take over before any menu is drawn.
                    let titles: Vec<egui::Response> = tree.iter().map(|(name, _)| ui.add(egui::Button::new(crate::i18n::menu(name)))).collect();
                    switch_on_hover(ui.ctx(), &titles);
                    for ((_, entries), title) in tree.iter().zip(&titles) {
                        egui::Popup::menu(title).show(|ui| {
                            for e in entries {
                                entry_ui(ui, e, &mut clicked);
                            }
                        });
                    }
                });
            });
        },
    );
    if let Some(id) = clicked {
        activate(app, &id);
    }
}

/// Where the command under the pointer is kept for F1: (frame, command id).
fn hover_key() -> egui::Id {
    egui::Id::new("help_hovered_command")
}

/// Note that the pointer is over the menu item or button of command `id`, so F1 gives its help.
pub(crate) fn note_hover(resp: &egui::Response, id: &str) {
    if resp.hovered() {
        let frame = resp.ctx.cumulative_frame_nr();
        resp.ctx.data_mut(|d| d.insert_temp(hover_key(), (frame, id.to_string())));
    }
}

/// The command whose menu item or button the pointer was over this frame or the last (key
/// presses are read before the menus are drawn), when it has a help page.
pub(crate) fn hovered_command(ctx: &egui::Context) -> Option<&'static str> {
    let (frame, id) = ctx.data(|d| d.get_temp::<(u64, String)>(hover_key()))?;
    if frame.saturating_add(1) < ctx.cumulative_frame_nr() {
        return None;
    }
    cadaddy_engine::find_command(&id).map(|c| c.id)
}

/// Open the Command Reference on `named` (an id or alias), else on the running command, else on
/// the whole list. A name that is no command opens the list and says so.
pub(crate) fn open_help(app: &mut CadApp, named: Option<&str>) {
    let named = named.map(str::trim).filter(|n| !n.is_empty());
    let page = match named {
        Some(n) => {
            let found = cadaddy_engine::find_by_id_or_alias(n.trim_start_matches(['\'', '_', '.'])).map(|c| c.id);
            if found.is_none() {
                app.session.echo(format!("Unknown command \"{}\".", n.to_ascii_uppercase()));
            }
            found.map(str::to_string)
        }
        None => app.session.running.as_ref().map(|r| r.id.clone()),
    };
    app.ui.dialog = Some(page.map_or_else(|| "commands".to_string(), |id| format!("commands:{id}")));
}

/// HELP or ? typed at the command line or started from a menu: in the app it opens the Command
/// Reference (`HELP LINE` on LINE; HELP alone, or 'HELP during a command, on the running
/// command). The JSON form (`HELP {"command": "LINE"}`) and `engine.execute` stay the engine's
/// answer for agents. During a command only the transparent 'HELP / '? is help: a bare ? is an
/// answer to the prompt (-LAYER's list option, say); Help > Help (`typed` false) is help at any
/// time. Returns whether the line was HELP.
pub(crate) fn help_line(app: &mut CadApp, line: &str, typed: bool) -> bool {
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else { return false };
    if typed && app.session.prompting() && !first.starts_with('\'') {
        return false;
    }
    let name = first.trim_start_matches(['\'', '_', '.']);
    if name.is_empty() || cadaddy_engine::cmd::resolve_alias(name) != "help" {
        return false;
    }
    let rest: Vec<&str> = words.collect();
    if rest.first().is_some_and(|w| w.starts_with('{')) {
        return false;
    }
    app.session.echo(format!("Command: {}", first.to_ascii_uppercase()));
    open_help(app, rest.first().copied());
    true
}

/// While one menu of the bar is open, pointing at another title opens that menu instead.
fn switch_on_hover(ctx: &egui::Context, titles: &[egui::Response]) {
    let is_open = |title: &egui::Response| egui::Popup::is_id_open(ctx, egui::Popup::default_response_id(title));
    if !titles.iter().any(is_open) {
        return;
    }
    // A click on a title toggles its menu by itself.
    if let Some(title) = titles.iter().find(|t| t.hovered() && !t.clicked() && !is_open(t)) {
        egui::Popup::open_id(ctx, egui::Popup::default_response_id(title));
    }
}

/// Activate a menu command. QuickCalc toggles transparently; other items clear pending
/// command-line text and start their command interactively.
pub fn activate(app: &mut CadApp, id: &str) {
    if id == "ui.toggle.quickcalc" {
        run_transparent(app, id);
        return;
    }
    app.cmd.buffer.clear();
    app.start(id);
}

/// Run `id` with default parameters without cancelling the active command, as the drafting
/// toggles (F3, F7-F12, the status bar buttons) are in AutoCAD.
pub fn run_transparent(app: &mut CadApp, id: &str) {
    match app.session.execute(id, &json!({})) {
        Ok(v) => {
            if let Some(m) = v.get("message").and_then(Value::as_str) {
                app.session.echo(m.to_string());
            }
        }
        Err(_) => {
            let _ = app.run(id, json!({}));
        }
    }
}

/// The built-in keyboard shortcuts and function keys: (shortcut, command).
pub fn default_shortcuts() -> Vec<(egui::KeyboardShortcut, &'static str)> {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
    let cmd = Modifiers::COMMAND;
    let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    vec![
        (sc(cmd_shift, Key::A), "pickstyle"),
        (sc(cmd_shift, Key::Z), "redo"),
        (sc(cmd, Key::Z), "u"),
        (sc(cmd, Key::Y), "redo"),
        (sc(cmd, Key::N), "new"),
        (sc(cmd, Key::O), "ui.open"),
        (sc(cmd_shift, Key::S), "ui.saveas"),
        (sc(cmd, Key::S), "qsave"),
        (sc(cmd, Key::P), "plot"),
        (sc(cmd, Key::A), "selectall"),
        (sc(cmd_shift, Key::C), "copybase"),
        (sc(cmd, Key::C), "copyclip"),
        (sc(cmd, Key::X), "cutclip"),
        (sc(cmd_shift, Key::V), "pasteblock"),
        (sc(cmd, Key::V), "pasteclip"),
        (sc(cmd, Key::Num1), "ui.panel.properties"),
        (sc(cmd, Key::Num2), "adcenter"),
        (sc(cmd, Key::Num3), "ui.toggle.toolsets"),
        (sc(cmd, Key::Num9), "ui.toggle.cmdline"),
        (sc(Modifiers::NONE, Key::F1), "ui.dialog.commands"),
        (sc(Modifiers::NONE, Key::F2), "ui.toggle.history"),
        (sc(Modifiers::NONE, Key::F3), "osnap"),
        (sc(Modifiers::NONE, Key::F5), "isoplane"),
        (sc(cmd, Key::E), "isoplane"),
        (sc(Modifiers::NONE, Key::F7), "grid"),
        (sc(Modifiers::NONE, Key::F8), "ortho"),
        (sc(Modifiers::NONE, Key::F9), "snap"),
        (sc(Modifiers::NONE, Key::F10), "polar"),
        (sc(Modifiers::NONE, Key::F11), "otrack"),
        (sc(Modifiers::NONE, Key::F12), "dynmode"),
        // A print set's sheets, one at a time (`cadaddy_engine::sheetnav`).
        (sc(Modifiers::NONE, Key::PageDown), "sheet.next"),
        (sc(Modifiers::NONE, Key::PageUp), "sheet.previous"),
    ]
}

/// Keyboard shortcuts and function keys: the built-in ones as the user changed them
/// ([`crate::aliasdlg::effective_shortcuts`]).
pub fn shortcuts(app: &mut CadApp, ctx: &egui::Context) {
    let pairs = crate::aliasdlg::effective_shortcuts(app);
    crate::clipboard::mirror(app, ctx);
    if app.closing.is_some() {
        return;
    }
    // A palette toggle is global even while its expression field owns keyboard focus.
    if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Num8))) {
        run_transparent(app, "ui.toggle.quickcalc");
    }
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    // Cmd/Ctrl+C, X and V arrive as clipboard events, not key presses.
    let mut fire: Vec<String> = crate::clipboard::shortcut_commands(app, ctx).into_iter().map(str::to_string).collect();
    ctx.input_mut(|i| {
        for (s, id) in &pairs {
            if i.consume_shortcut(s) && !fire.contains(id) {
                fire.push(id.clone());
            }
        }
    });
    for id in fire {
        let id = id.as_str();
        // Page Up and Page Down step through a print set's sheets; Walk moves with them.
        if id.starts_with("sheet.") && (app.walk.is_some() || app.session.print_sheets().is_empty()) {
            continue;
        }
        // F1 over a menu item or toolbar/ribbon button: that command's help page.
        if id == "ui.dialog.commands"
            && let Some(hovered) = hovered_command(ctx)
        {
            open_help(app, Some(hovered));
            continue;
        }
        // ISOPLANE (F5, Ctrl+E) switches the plane without cancelling the active command.
        if id == "isoplane" {
            if let Some(m) = app.session.execute(id, &json!({})).ok().and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string)) {
                app.session.echo(m);
            }
            continue;
        }
        // Toggles run transparently (they don't cancel the active command).
        let transparent = ["osnap", "grid", "ortho", "snap", "polar", "otrack", "dynmode", "pickstyle", "sheet.next", "sheet.previous"].contains(&id);
        if id == "sheet.next" || id == "sheet.previous" {
            // Off the UI thread when the sheet is out of memory (Q6418).
            crate::sheetload::run_sheet(app, id, json!({}));
        } else if transparent || id.starts_with("ui.") {
            run_transparent(app, id);
        } else {
            activate(app, id);
        }
    }
}

#[cfg(test)]
mod workflow_entries {
    use std::collections::BTreeSet;

    use super::{PANEL_WORKFLOWS, UI_COMMANDS};
    use crate::ribbon;

    const GUIDE: &str = include_str!("../../../docs/guide/for-ai-agents.md");

    /// The commands the agents' guide names as for agents and scripts only (one per line between
    /// its markers).
    fn agent_only() -> BTreeSet<&'static str> {
        let start = "<!-- agent-only workflows: start -->";
        let end = "<!-- agent-only workflows: end -->";
        let list = GUIDE.split_once(start).and_then(|(_, rest)| rest.split_once(end)).map_or("", |(list, _)| list);
        list.lines().filter_map(|l| l.trim().strip_prefix("- `")?.split_once('`').map(|(id, _)| id)).collect()
    }

    /// Every command a ribbon button, flyout or slide-out runs.
    fn ribbon_commands() -> BTreeSet<&'static str> {
        let mut out = BTreeSet::new();
        for panel in ribbon::TABS.iter().flat_map(|t| t.panels) {
            out.extend(panel.more.iter().map(|f| f.1));
            for item in panel.items {
                let btns: &[ribbon::Btn] = match item {
                    ribbon::Item::Large(b) => std::slice::from_ref(b),
                    ribbon::Item::Smalls(bs) => bs,
                    ribbon::Item::Layers => &[],
                };
                for b in btns {
                    out.insert(b.cmd);
                    out.extend(b.flyout.iter().map(|f| f.1));
                }
            }
        }
        out
    }

    /// A click reaches `id`: an engine command or UI command on a menu, or a ribbon button.
    fn on_menu_or_ribbon(id: &str, ribbon: &BTreeSet<&str>) -> bool {
        cadaddy_engine::find_command(id).is_some_and(|c| !c.menu.is_empty())
            || UI_COMMANDS.iter().any(|c| c.0 == id && !c.2.is_empty())
            || ribbon.contains(id)
    }

    /// Q6266 (test-asus-winsmoke: the guided job had no menu, ribbon or panel): every long engine
    /// workflow has a way in from the window — a menu item, a ribbon button, or a panel one of them
    /// opens — or the agents' guide says it is for agents and scripts only. Neither both nor
    /// neither.
    #[test]
    fn every_long_workflow_has_a_way_in_from_the_window_or_is_documented_for_agents() {
        let ribbon = ribbon_commands();
        let agent_only = agent_only();
        assert!(agent_only.len() >= 10, "the guide's list wasn't read: {agent_only:?}");
        let mut problems = Vec::new();
        for c in cadaddy_engine::command_specs().iter().filter(|c| c.long) {
            let reached = on_menu_or_ribbon(c.id, &ribbon) || PANEL_WORKFLOWS.iter().any(|(w, _)| *w == c.id);
            match (reached, agent_only.contains(c.id)) {
                (false, false) => problems.push(format!("{}: no menu item, ribbon button or panel, and the agents' guide doesn't name it", c.id)),
                (true, true) => problems.push(format!("{}: has a way in from the window, but the agents' guide lists it as for agents only", c.id)),
                _ => {}
            }
        }
        for (workflow, entry) in PANEL_WORKFLOWS {
            if cadaddy_engine::find_command(workflow).is_none() {
                problems.push(format!("{workflow}: no such command"));
            }
            if !on_menu_or_ribbon(entry, &ribbon) {
                problems.push(format!("{workflow}: its panel's command {entry} is on no menu or ribbon"));
            }
        }
        for id in &agent_only {
            if !cadaddy_engine::find_command(id).is_some_and(|c| c.long) {
                problems.push(format!("{id}: the agents' guide lists it, but it is no long command"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The guided job's way in: Tools ▸ Guided Job ▸ Start Job... (the engine's command, which
    /// the app turns into the Job panel's start form), Window ▸ Job, and Automation ▸ Job.
    #[test]
    fn the_guided_job_is_on_the_menus_and_the_ribbon() {
        let start = cadaddy_engine::find_command("job.start").expect("job.start");
        assert_eq!(start.menu, ["Tools", "Guided Job", "Start Job..."]);
        assert!(UI_COMMANDS.iter().any(|c| c.0 == crate::jobpalette::COMMAND && c.2 == ["Window", "Job"]));
        assert!(ribbon_commands().contains(crate::jobpalette::COMMAND));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use cadaddy_engine::Session;
    use cadaddy_engine::cmd::file::{IoHooks, io, set_io};
    use serde_json::{Value, json};

    use crate::{CadApp, Services};

    fn fake_plot(_: &cadaddy_doc::Drawing, _: &cadaddy_doc::Space, _: &Value) -> Result<Vec<u8>, String> {
        Ok(b"%PDF-1.4 test".to_vec())
    }

    /// An app whose save dialog records the suggested name and answers `answer`.
    fn app_with_picker(answer: Option<String>) -> (CadApp, Rc<RefCell<Vec<String>>>) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&asked);
        let services = Services {
            pick_folder: None,
            pick_save_image: None,
            pick_pdf: None,
            read_clipboard: None,
            system_clipboard: None,
            thumbnail: None,
            pick_image: None,
            pick_open: None,
            pick_save: Some(Box::new(move |name: &str| {
                log.borrow_mut().push(name.to_string());
                answer.clone()
            })),
            ..Services::default()
        };
        (CadApp::new(Session::new(), services), asked)
    }

    #[test]
    fn plot_and_print_open_the_plot_dialog_and_exportpdf_asks_for_a_file() {
        set_io(IoHooks {
            read: |_, _| Err("no reader in tests".into()),
            write: |_, _| Err("no writer in tests".into()),
            plot: Some(fake_plot),
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        if io().and_then(|h| h.plot).is_none() {
            return; // another test installed hooks without a plotter first
        }
        let path = std::env::temp_dir().join(format!("cadaddy-print-test-{}.pdf", std::process::id()));
        let ps = path.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);
        let (mut app, asked) = app_with_picker(Some(ps.clone()));

        // Toolbar, menu, Cmd+P and typed PRINT open the Plot dialog; its OK asks for the file.
        app.start("plot");
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        app.ui.dialog = None;
        app.cmdline("print");
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        assert!(asked.borrow().is_empty());

        // EXPORTPDF asks where to save straight away.
        app.start("exportpdf");
        assert_eq!(*asked.borrow(), vec!["Drawing1.pdf".to_string()]);
        assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF"));
        assert!(app.session.log.iter().any(|l| l.contains(&ps)));
        let _ = std::fs::remove_file(&path);

        // Programmatic calls never open a dialog.
        app.ui.dialog = None;
        let r = app.run("plot", json!({})).unwrap();
        assert!(r["data"].is_string());
        assert_eq!(asked.borrow().len(), 1);
        assert!(app.ui.dialog.is_none());
    }

    #[test]
    fn cancelled_export_writes_nothing() {
        let (mut app, asked) = app_with_picker(None);
        app.start("exportpdf");
        assert_eq!(asked.borrow().len(), 1);
        assert!(app.session.running.is_none());
    }
}

#[cfg(test)]
mod shortcut_label_tests {
    use super::shortcut_label;

    #[test]
    fn shortcut_label_per_platform() {
        assert_eq!(shortcut_label("Cmd+Shift+Z", true), "⇧⌘Z");
        assert_eq!(shortcut_label("Cmd+Z", true), "⌘Z");
        assert_eq!(shortcut_label("Cmd+Shift+Z", false), "Ctrl+Y");
        assert_eq!(shortcut_label("Cmd+Z", false), "Ctrl+Z");
        assert_eq!(shortcut_label("Shift+F3", false), "Shift+F3");
        assert_eq!(shortcut_label("Shift+F3", true), "⇧F3");
        assert_eq!(shortcut_label("F1", false), "F1");
        assert_eq!(shortcut_label("F1", true), "F1");
    }
}

#[cfg(test)]
mod units_dialog_tests {
    use cadaddy_engine::Session;
    use serde_json::json;

    use crate::{CadApp, Services};

    #[test]
    fn units_typed_opens_dialog_json_runs_command() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.cmdline("UNITS");
        assert_eq!(app.ui.dialog.as_deref(), Some("units"));
        app.ui.dialog = None;
        app.start("un");
        assert_eq!(app.ui.dialog.as_deref(), Some("units"));
        app.ui.dialog = None;
        let r = app.run("units", json!({ "lunits": 4, "luprec": 3, "insunits": 4 })).unwrap();
        assert_eq!(r["lunits"], 4);
        assert!(app.ui.dialog.is_none(), "JSON calls never open dialogs");
        let h = &app.session.doc().unwrap().header;
        assert_eq!((h.i64("LUNITS", 0), h.i64("LUPREC", 0), h.i64("INSUNITS", 0)), (4, 3, 4));
    }
}

#[cfg(test)]
mod menu_path_tests {
    use cadaddy_engine::Session;

    use super::{Entry, UI_COMMANDS, tree};
    use crate::{CadApp, Services, ribbon};

    /// Whether the menu tree holds `id` at `path` (its top menu, its submenus, its own label).
    fn on_menu(menus: &[(String, Vec<Entry>)], path: &[&str], id: &str) -> bool {
        let Some((top, rest)) = path.split_first() else { return false };
        let Some(mut entries) = menus.iter().find(|(m, _)| m == top).map(|(_, e)| e.as_slice()) else { return false };
        let Some((last, subs)) = rest.split_last() else { return false };
        for seg in subs {
            let Some(children) = entries.iter().find_map(|e| match e {
                Entry::Sub { label, children } if label == seg => Some(children.as_slice()),
                _ => None,
            }) else {
                return false;
            };
            entries = children;
        }
        entries.iter().any(|e| matches!(e, Entry::Item { label, id: i, .. } if i == id && label == last))
    }

    /// Q6310 (the owner looked for BIM View under View, where its help said it was): every
    /// command whose help names a menu path is on that menu, under that label.
    #[test]
    fn every_menu_path_a_commands_help_names_is_on_that_menu() {
        let app = CadApp::new(Session::new(), Services::default());
        let menus = tree(&app);
        let mut missing = Vec::new();
        for c in cadaddy_engine::command_specs().iter().filter(|c| !c.menu.is_empty()) {
            let help = c.help_page().menu_path;
            assert_eq!(help, c.menu.join(" > "), "{}: its help page's menu path", c.id);
            if !on_menu(&menus, c.menu, c.id) {
                missing.push(format!("{}: its help says Menu: {help}, but that menu has no such item", c.id));
            }
        }
        for (id, _, path, _) in UI_COMMANDS.iter().filter(|c| !c.2.is_empty()) {
            if !on_menu(&menus, path, id) {
                missing.push(format!("{id}: listed under {}, but that menu has no such item", path.join(" > ")));
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    /// Q6310: View ▸ 3D BIM and the View ribbon tab's 3D BIM button, one click each, the help
    /// naming the menu item.
    #[test]
    fn three_d_bim_is_on_the_view_menu_and_the_view_ribbon_tab() {
        let app = CadApp::new(Session::new(), Services::default());
        let menus = tree(&app);
        assert!(on_menu(&menus, &["View", "3D BIM"], "view.bim3d"), "View ▸ 3D BIM");
        let c = cadaddy_engine::find_command("view.bim3d").expect("the 3D BIM command");
        assert_eq!(c.help_page().menu_path, "View > 3D BIM");
        let view = ribbon::TABS.iter().find(|t| t.name == "View").expect("the View tab");
        let on_tab = view.panels.iter().flat_map(|p| p.items).any(|i| match i {
            ribbon::Item::Large(b) => b.cmd == "view.bim3d" && b.label == "3D BIM",
            ribbon::Item::Smalls(bs) => bs.iter().any(|b| b.cmd == "view.bim3d"),
            ribbon::Item::Layers => false,
        });
        assert!(on_tab, "the View tab has a 3D BIM button");
    }
}
