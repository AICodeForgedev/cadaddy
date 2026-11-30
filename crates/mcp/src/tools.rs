//! MCP tool definitions and dispatch.

use serde_json::{Value, json};

use crate::backend::Backend;

/// Rooms per `rooms` list page: by default, and at most.
const ROOMS_PAGE: usize = 50;
const ROOMS_PAGE_MAX: usize = 500;

pub fn tool_definitions(has_ui: bool) -> Value {
    let mut tools = vec![
        json!({"name": "command_line", "description": "Type one line at the CADaddy command line, exactly as a user would at an AutoCAD-style prompt. Starts commands by name or alias (LINE, L, CIRCLE, C, PLINE, RECTANG, MOVE, TRIM, OFFSET, ZOOM…) and answers the active prompt: points `x,y`, relative `@dx,dy`, polar `@dist<angle`, distances, keywords (e.g. `c` for Close), empty text = Enter. Spaces act as Enter, so `circle 0,0 5` works in one call. Returns the new prompt and command-line output, and `error` when the line was refused. In the running app some commands typed alone open a dialog, as in AutoCAD (LAYER, UNITS, DSETTINGS, HATCH, PURGE, FIND, COLOR…): type the dash form (-PURGE, -LAYER), add the input on the same line (`color 1`), or use execute; ui_elements shows an open dialog's controls.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}),
        json!({"name": "script", "description": "Run a multi-line script (like an AutoCAD .scr file): one or more inputs per line, blank line = Enter.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}),
        json!({"name": "execute", "description": "Run any command with JSON parameters (no prompts or dialogs). Use list_commands to find ids and parameter docs. Examples: line {points:[[0,0],[10,0]]}, circle {center:[0,0], radius:5}, layer.new {name:\"Walls\", color:\"red\", current:true}, move {handles:[\"10A\"], delta:[5,0]}, zoom {mode:\"extents\"}. In the running app, interface commands work too, e.g. ui.dock {operation:\"detach\"|\"dock\"|\"open\"|\"close\", panel:\"properties\"} floats a palette in its own window or docks it back.",
            "inputSchema": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}, "required": ["command"]}}),
        json!({"name": "execute_many", "description": "Run many commands in one call and one undo step (up to 10,000): placing hundreds of objects at once instead of a call each. Each result comes back in order; a failed command's result is {error}, or with stopOnError the batch stops there, everything it did is undone, and the reply names the failing command.", "inputSchema": {"type": "object", "properties": {"commands": {"type": "array", "description": "[{command, params}] as for execute"}, "stopOnError": {"type": "boolean"}}, "required": ["commands"]}}),
        json!({"name": "watch_events", "description": "Watch what the user (or anyone) does in CADaddy: after this, events arrive as notifications/cadaddy/event — drawing changed (with added/removed/changed handles, coalesced), selection changed, command started/ended/run, prompt changed, document opened/closed/switched, dialog opened. on:false stops.", "inputSchema": {"type": "object", "properties": {"on": {"type": "boolean"}}}}),
        json!({"name": "list_commands", "description": "List commands with ids, labels, menu paths, aliases and parameter docs. Optional filter: a substring of the command id, label or an alias.",
            "inputSchema": {"type": "object", "properties": {"filter": {"type": "string"}}}}),
        json!({"name": "inspect_drawing", "description": "Summary of the active drawing: entity counts, extents, layers, styles, blocks, layouts, selection, undo history and (optionally) entities with handles and geometry.",
            "inputSchema": {"type": "object", "properties": {"entities": {"type": "boolean"}, "limit": {"type": "integer"}}}}),
        json!({"name": "query_entities", "description": "Entities filtered by type (Line, Circle, Polyline…; also DXF names like LINE and classes like AcDbLine), layer, current selection (selected:true; active space only) and/or a window [[x0,y0],[x1,y1]] (objects whose geometry is inside or crosses it; crossing:false = entirely inside). type and layer take AutoCAD wildcards (* ? # @ . ~ [...]) and comma lists, any case (\"3D-*,A-WALL\"); a filter no type or layer name matches comes back with a warning. Returns count (all matches), returned (this page) and entities, each with extents {min:[x,y,z], max:[x,y,z]}; page with offset and limit (default 500).",
            "inputSchema": {"type": "object", "properties": {"type": {"type": "string"}, "layer": {"type": "string"}, "selected": {"type": "boolean"},
                "window": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2},
                "crossing": {"type": "boolean"}, "limit": {"type": "integer", "minimum": 0}, "offset": {"type": "integer", "minimum": 0}}}}),
        json!({"name": "render", "description": "Render the active drawing to a PNG and return it as an image: fitted to the extents by default, or just the area `window` [[x0,y0],[x1,y1]] (drawing units), e.g. one sheet or one room of a large drawing. With a window and no size the image is 1600 px wide with the window's shape.",
            "inputSchema": {"type": "object", "properties": {"width": {"type": "integer", "minimum": 16}, "height": {"type": "integer", "minimum": 16}, "fit": {"type": "boolean"},
                "window": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2},
                "path": {"type": "string"}, "force": {"type": "boolean", "description": "replace an existing file at `path` (otherwise refused)"}}}}),
        json!({"name": "drawing_summary", "description": "Start here on an unfamiliar drawing: what it holds without its geometry, capped and paged for huge drawings. Units, extents per space, layouts (paper, viewports), layers with object counts (placed and inside blocks), blocks with reference counts (nested included), every text with its position (paged: textOffset, textLimit ≤ 5000, filter textContains), title block attributes, xrefs, images and PDF underlays with found/missing, dimension styles in use. `sections` picks some of: units, extents, layouts, layers, blocks, texts, titleBlocks, references, dimStyles.",
            "inputSchema": {"type": "object", "properties": {"sections": {"type": "array", "items": {"type": "string"}}, "textOffset": {"type": "integer", "minimum": 0},
                "textLimit": {"type": "integer", "minimum": 0}, "textContains": {"type": "string"}}}}),
        json!({"name": "drawing_query", "description": "Find objects across model space and the layouts and get their handles: by type (Line, Circle, Polyline, Block Reference… or DXF name), layer (wildcards * ?), space (all, current, model or a layout name), window [[x0,y0],[x1,y1]] (crossing unless crossing:false), text (texts, attributes and multileaders containing it) and block (references of it). Returns count (all matches), handles and objects {handle, type, layer, space}; page with offset and limit (default 1000).",
            "inputSchema": {"type": "object", "properties": {"type": {"type": "string"}, "layer": {"type": "string"}, "space": {"type": "string"},
                "window": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2},
                "crossing": {"type": "boolean"}, "text": {"type": "string"}, "block": {"type": "string"}, "limit": {"type": "integer", "minimum": 0}, "offset": {"type": "integer", "minimum": 0}}}}),
        json!({"name": "find_text", "description": "Read the drawing's texts: TEXT, MTEXT (formatting removed), block attributes and multileaders, each with its text, insertion point `at`, height, rotation, style, layer and handle. Filter by `contains` (any case), `layer` and/or `window` [[x0,y0],[x1,y1]] around the insertion points; page with offset and limit (default 200). Use it to find room names, sheet titles and notes without reading all the geometry.",
            "inputSchema": {"type": "object", "properties": {"contains": {"type": "string"}, "layer": {"type": "string"},
                "window": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2},
                "limit": {"type": "integer", "minimum": 0}, "offset": {"type": "integer", "minimum": 0}}}}),
        json!({"name": "stairs", "description": "Stairs and ramps of the building spec. action \"detect\" finds them in the plan (tread rows between stringers, UP/DN notes, landings, ramp outlines) and with store: true puts them in the spec (confirmed ones stay); \"list\" gives the spec's stairs with risers, riser and tread sizes and code warnings (commercial limits by default, IBC 1011.5.2: risers 4\"–7\", treads ≥ 11\"; a stair with code: \"irc\" in the spec is checked against the residential 7¾\" / 10\"; ramps ≤ 1:12); \"confirm\" marks names (or all) as checked. A ramp is an outline holding a note that says RAMP (a bare SLOPE or % is not one). model.build then builds them, with 42\" guards on the landings' open sides (IBC 1015.3), and Walk climbs them.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["detect", "list", "confirm"]}, "store": {"type": "boolean"},
                "names": {"type": "array", "items": {"type": "string"}}, "all": {"type": "boolean"}, "confirmed": {"type": "boolean"}}, "required": ["action"]}}),
        json!({"name": "rooms", "description": "The plan's rooms as 3D spaces (found from room name labels inside closed outlines, with their numbers): action \"list\" gives each room's name, number, area (drawing units, sq ft, m²), ceiling height (the building spec's, a ceiling note in the room, the level's, else 9'), volume, finishes (codes written in the room, spec materials) and, with outline: true, its outline, a page at a time (limit, default 50; offset; `next` is the next page's offset; `count` is every room); \"get\" one room by name or number; \"goto\" zooms the view to it; \"build\" puts a see-through volume per room on layer 3D-Rooms (clear: true removes them).",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["list", "get", "goto", "build"]}, "name": {"type": "string"}, "number": {"type": "string"}, "outline": {"type": "boolean"}, "clear": {"type": "boolean"}, "limit": {"type": "integer", "minimum": 1}, "offset": {"type": "integer", "minimum": 0}}, "required": ["action"]}}),
        json!({"name": "bim_types", "description": "BIM element types in the drawing: shared spec records (type mark, description, manufacturer, catalog number, spec section, material, ratings, mounting, raceway/cable make-up). action \"list\" returns all types (filter by mark or category); \"set\" creates or updates one (fields: {key: {value, source?, confidence?} or string}); \"remove\" deletes one; \"get_spec\" reads the spec of entities (resolved through their type mark); \"set_spec\" assigns a type mark to entities; \"unset_spec\" removes the assignment.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["list", "set", "remove", "get_spec", "set_spec", "unset_spec"]},
                "mark": {"type": "string"}, "category": {"type": "string"},
                "fields": {"type": "object"}, "remove_fields": {"type": "array", "items": {"type": "string"}},
                "handles": {"type": "array", "items": {"type": "string"}},
                "create": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "bim_props", "description": "Properties every element of the built model carries itself (outlet: type duplex, mount_height 18 in, circuit G-12, room 131…), each with its source: print (read from a sheet), legend, schedule, spec, note, rule or default (assumed — always marked), user (edited) or computed. action \"get\" {handle | handles} — an element's properties, its kind's standard keys and the missing ones; \"set\" {handle | handles | filter: {kind?, where?}, key, value, unit?, note?} or {…, props: {key: value}}, unset?: [key] (take keys off), replace?: true (the props given are all it keeps) — set values as the user's (kept through a rebuild from the prints); \"find\" {kind?, where: {key: value | \"exists\" | \"missing\"}} — the matching elements; \"batch\" {steps: [{kind?, where?, delta?: [dx, dy, dz?], props?: {key: value}, unit?, note?}], select?} — many corrections in one call (one undo step): each step finds elements as \"find\" does, then moves them and/or sets values on them; \"summary\" {kind?} — per kind: count, values per key, sources per key; \"fill\" {} — put what the readers found on the built model's elements (devices, rooms, doors, walls, ducts, pipes, terminals, equipment), a person's values kept. \"check\" {checks?: [name], level?, limits?} — findings on what the properties say (devices with no circuit or an assumed height, doors in rated walls with no rating, rooms with no number, receptacles in wet rooms without GFCI, circuit load, wire vs breaker, conduit fill, voltage drop, MOCP, terminal cfm vs unit, duct velocity, fire dampers, unserved terminals, unpowered equipment, drainage fixture units vs pipe size, drain slope, fixtures with no waste/vent, water heater recovery, gas pipe size); \"schedule\" {kind: device|door|window|room_finish|light_fixture|equipment|plumbing_fixture|air_distribution|panel|wire|duct|pipe, by?: room|circuit, file?: .csv|.xlsx} — a schedule from the properties. bim.takeoff / bim.bom also group and filter by properties: {group_by: [\"level\", \"circuit\"], filter: {kind: \"device\", type: \"duplex\"}}. Kinds: wall, door, window, room, floor, ceiling, roof, device, fixture, light_fixture, equipment, duct, pipe, conduit.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["get", "set", "find", "batch", "summary", "fill", "check", "schedule"]},
                "handle": {"type": "string"}, "handles": {"type": "array", "items": {"type": "string"}},
                "filter": {"type": "object"}, "kind": {"type": "string"}, "where": {"type": "object"},
                "key": {"type": "string"}, "value": {}, "unit": {"type": "string"}, "note": {"type": "string"},
                "props": {"type": "object"}, "unset": {"type": "array", "items": {"type": "string"}}, "replace": {"type": "boolean"},
                "select": {"type": "boolean"}, "limit": {"type": "integer"}, "steps": {"type": "array", "items": {"type": "object"}}}, "required": ["action"]}}),
        json!({"name": "project_rules", "description": "Project rules: mounting heights, wiring methods, clearances, tolerances, naming and stud/joist layout per device/room type, each with a source (spec section, RFI #) and a tier (field_verified > rfi > submittal > drawing_revision > spec > project_rule > built_in). The highest tier wins. action \"list\" returns all rules (filter by domain); \"get\" resolves one rule (which tier won, what it overrode); \"set\" adds/updates a value with source, tier and reason (shows what changes); \"remove\" deletes a rule or tier; \"preview\" shows what setting would change without modifying; \"label\" gets/sets the project name; \"import\" reads a TOML/JSON file; \"export\" writes one.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["list", "get", "set", "remove", "preview", "label", "import", "export"]},
                "domain": {"type": "string", "enum": ["mounting_height", "wiring_method", "stud_layout", "joist_layout", "clearance", "tolerance", "naming", "custom"]},
                "key": {"type": "string"}, "value": {"type": "string"},
                "tier": {"type": "string", "enum": ["field_verified", "rfi", "submittal", "drawing_revision", "spec", "project_rule", "built_in"]},
                "source": {"type": "string"}, "set_by": {"type": "string"}, "reason": {"type": "string"},
                "label": {"type": "string"}, "path": {"type": "string"}, "merge": {"type": "boolean"}},
                "required": ["action"]}}),
        json!({"name": "codebook", "description": "Building-code rule book: IBC, IRC, NEC, IPC, IMC, IFC, IECC rules as data (section numbers and values in our own words; starter set — verify with your AHJ). Actions:\n- select {code: \"IRC\", edition?: 2021, jurisdiction?: \"County\"} — choose code editions for this project; no args returns the current selection.\n- rules {topic?: \"framing\"|\"electrical\"|\"plumbing\"|\"mechanical\"|\"building\", code?: \"NEC\", section?: \"210.52\", offset?, limit?} — list matching rules with section citations and values.\n- check {scope?: \"framing\"|\"electrical\"|\"plumbing\"|\"mechanical\"|\"building\"|\"all\", walls?: [{id, wall_type, stud_size?, stud_spacing_in, height_ft, ...}], rooms?: [{id, room_type, receptacle_spacing_in?, has_gfci?, ...}]} — run code checks against model data; returns findings with rule_id, cite, expected, found.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["select", "rules", "check"]},
                "code": {"type": "string"}, "edition": {"type": "integer"}, "jurisdiction": {"type": "string"},
                "topic": {"type": "string"}, "section": {"type": "string"}, "scope": {"type": "string"},
                "level": {"type": "string"}, "walls": {"type": "array"}, "rooms": {"type": "array"},
                "plumbing": {"type": "array"}, "mechanical": {"type": "array"}, "building": {"type": "array"},
                "offset": {"type": "integer"}, "limit": {"type": "integer"}}, "required": ["action"]}}),
        json!({"name": "lv_devices", "description": "List fire alarm and low-voltage devices in the project. Paged: use page/page_size to navigate large lists. Filter by system (fire_alarm, data, security, tv, telephone, nurse_call, sound, all) and/or level.",
            "inputSchema": {"type": "object", "properties": {"system": {"type": "string"}, "level": {"type": "string"}, "page": {"type": "integer"}, "page_size": {"type": "integer"}}}}),
        json!({"name": "lv_sleeves", "description": "List LV/FA sleeves at wall and floor crossings. Filter by level and/or system. Each sleeve shows its size (computed from cables at NEC fill), material, fire rating and firestop.",
            "inputSchema": {"type": "object", "properties": {"level": {"type": "string"}, "system": {"type": "string"}, "page": {"type": "integer"}, "page_size": {"type": "integer"}}}}),
        json!({"name": "lv_bom", "description": "Low-voltage bill of materials: device counts, cable footage from routed lengths, supports, sleeves, firestop. When has_lv_docs is false, generates ASSUMED lines plus a document-request item.",
            "inputSchema": {"type": "object", "properties": {"has_lv_docs": {"type": "boolean"}, "page": {"type": "integer"}, "page_size": {"type": "integer"}}}}),
        json!({"name": "lv_connections", "description": "Equipment electrical connections: PTAC, VTAC, RTU, water heater, elevator, fire pump, kitchen, laundry, pool, signage — with disconnect/receptacle/JB type, circuit and panel. Filter by level and/or kind.",
            "inputSchema": {"type": "object", "properties": {"level": {"type": "string"}, "kind": {"type": "string"}, "page": {"type": "integer"}, "page_size": {"type": "integer"}}}}),
        json!({"name": "bim_spec_import", "description": "Read a spec book, schedule or submittal into proposed BIM types for the drawing. action \"import\" reads a PDF or text file and returns proposals with citations; \"accept\" merges chosen proposals into the type catalog. Nothing is applied silently — the agent reviews first. Spec-vs-schedule disagreements produce RFI items. Approved submittals override the spec's \"or equal\"; rejected ones are recorded but not applied.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["import", "accept"]},
                "file": {"type": "string", "description": "path to PDF or text file (for import)"},
                "text": {"type": "string", "description": "inline text instead of file (for import)"},
                "format": {"type": "string", "enum": ["spec", "schedule", "submittal", "auto"], "description": "auto-detected if omitted"},
                "proposals": {"type": "array", "description": "proposals to accept (for accept action)"},
                "overwrite": {"type": "boolean", "description": "replace existing fields instead of merging (for accept)"}
            }, "required": ["action"]}}),
        json!({"name": "new_drawing", "description": "Create a new drawing (imperial by default, or metric).",
            "inputSchema": {"type": "object", "properties": {"metric": {"type": "boolean"}}}}),
        json!({"name": "open", "description": "Open a drawing (CADaddy .cdy, DWG, DXF, DWT; an SVG or PDF is converted) as a new tab that becomes current. Returns its index and any warnings (what reading left out, styles reset). Opening a file that is already open switches to it.", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}),
        json!({"name": "save", "description": "Save the drawing, its format by extension: .cdy (CADaddy's own, keeps everything), .dwg or .dxf (the result's `notKept` and `notKeptDetail` — feature, dropped|changed, count, handles — list what those wouldn't keep, the first time for each format and version; the reply carries them, never a pending notice; the checkexchange command lists it without saving). A .svg, .png or .pdf path exports instead: the drawing keeps its name and unsaved changes. When the file changed on disk since it was opened or last saved the save is refused; `force: true` overwrites it anyway.", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "force": {"type": "boolean", "description": "overwrite a file that changed on disk since the drawing was opened or last saved, or replace another existing file (a path that is not this drawing's own file is refused without it)"},
                "version": {"type": ["string", "integer"], "description": "with a .dwg or .dxf `path` (Save As): the version to save as, a year (2018 or \"2018\"), \"R2018\" or an $ACADVER code (\"AC1032\"), or 12 for a Release 12 DXF; default the drawing's own"},
                "binary": {"type": "boolean", "description": "with a .dxf `path`: write binary DXF instead of text"}}}}),
        json!({"name": "cancel", "description": "Press Escape: cancel the running command (or clear the selection).", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "get_prompt", "description": "What CADaddy is asking for right now: the running command, the prompt text and bare message, its keyword options (type the capital letters to choose one), the default Enter takes, which inputs it accepts (point, number, text, selection), whether a drawing is still opening (`busy`), whether a \"Save changes?\" question is open (`closePrompt`), and the last command-line lines. Use it to step through a command with command_line.",
            "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "wait_until_idle", "description": "Wait until CADaddy is no longer busy (a drawing opening in the background), up to timeoutMs (default 30000). Returns the prompt state, with timedOut: true if it was still busy.",
            "inputSchema": {"type": "object", "properties": {"timeoutMs": {"type": "integer", "minimum": 0}}}}),
        json!({"name": "list_drawings", "description": "The open drawings: index, title, path, whether each has unsaved changes (`modified`), which is current, and their object counts.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "switch_drawing", "description": "Make another open drawing current, by index, path or title.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer", "minimum": 0}, "path": {"type": "string"}, "title": {"type": "string"}}}}),
        json!({"name": "close_drawing", "description": "Close a drawing (the current one by default, or by index, path or title). A drawing with unsaved changes is closed only with save: true (to its own file), saveAs: a path, or discard: true — otherwise the call is refused and nothing is lost.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer", "minimum": 0}, "path": {"type": "string"}, "title": {"type": "string"}, "save": {"type": "boolean"}, "saveAs": {"type": "string"}, "discard": {"type": "boolean"}}}}),
        json!({"name": "close_all", "description": "Close every drawing. Refused (closing nothing) while one has unsaved changes, unless save: true (each saved to its own file; refused if one has none yet) or discard: true.",
            "inputSchema": {"type": "object", "properties": {"save": {"type": "boolean"}, "discard": {"type": "boolean"}}}}),
        json!({"name": "undo", "description": "Undo the last `count` commands (default 1), or with `mode` set a mark (mark), open/close a group (begin/end), go back to the mark (back), turn auto on/off (auto) or set UNDO Control (control). An unknown argument is refused, not ignored.", "inputSchema": {"type": "object", "properties": {"count": {"type": "integer", "minimum": 1, "maximum": 1000}, "mode": {"type": "string", "enum": ["mark", "begin", "end", "back", "auto", "control"]}, "confirm": {"type": "boolean", "description": "mode back with no mark: undo everything (default true)"}, "on": {"type": "boolean", "description": "mode auto, or control combine/layer"}, "control": {"type": "string", "enum": ["all", "none", "one", "combine", "layer"]}}}}),
        json!({"name": "redo", "description": "Redo `count` undone commands (default 1), or every undone command with all: true. An unknown argument is refused, not ignored.", "inputSchema": {"type": "object", "properties": {"count": {"type": "integer", "minimum": 1, "maximum": 1000}, "all": {"type": "boolean"}}}}),
        json!({"name": "select", "description": "Set the selection (commands like MOVE, ERASE and PROPERTIES then act on it): by handles, a window [[x0,y0],[x1,y1]] (crossing: true selects what it touches), all: true, or clear: true; add: true adds to the current selection. Returns the selected handles.",
            "inputSchema": {"type": "object", "properties": {"handles": {"type": "array", "items": {"type": "string"}},
                "window": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2},
                "crossing": {"type": "boolean"}, "all": {"type": "boolean"}, "clear": {"type": "boolean"}, "add": {"type": "boolean"}}}}),
        json!({"name": "get_variable", "description": "Read a system variable (CLAYER, LTSCALE, DIMSCALE, FILEDIA, INSUNITS…).", "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}}),
        json!({"name": "set_variable", "description": "Set a system variable, as SETVAR does (range-checked; read-only ones are refused).",
            "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}, "value": {}}, "required": ["name", "value"]}}),
        json!({"name": "run_lisp", "description": "Evaluate AutoLISP in the current drawing (entget/entmod/ssget/command… and loaded routines). `inputs` answers get… calls in order. Returns the value and printed output.",
            "inputSchema": {"type": "object", "properties": {"code": {"type": "string"}, "inputs": {"type": "array"}}, "required": ["code"]}}),
        json!({"name": "plot", "description": "Plot a layout (or Model) to a PDF file with its page setup, as PLOT does, without the dialog.",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "layout": {"type": "string"}, "force": {"type": "boolean", "description": "replace an existing file at `path` (otherwise refused)"}}, "required": ["path"]}}),
        json!({"name": "project", "description": "Manage projects (groups of related drawings sharing rules, types and standards). Actions: \"create\" {path, name?, metric?, template?}, \"open\" {path}, \"close\", \"info\", \"list\" {status?} (the PROJECTS on this machine: name, path, active/shelved, last opened, disk size, open review items, validation score), \"drawings\" {discipline?, status?, kind?} (the open project's drawings), \"activate\" {name} (opens the drawing into the session), \"shelve\" {save?} (saves and closes the drawing), \"add\" {path, discipline?, kind?, title?}, \"remove\" {name}, \"disk\", \"shelve_project\" {path?} (packs the project into one archive), \"restore_project\" {path} (unpacks it exactly), \"duplicate\" {to, path?, name?}, \"delete\" {path?, confirm: true}, \"company.list\" {domain?}, \"company.set\" {domain, key, value}, \"company.remove\" {domain, key}, \"import_manifest\" {path}, \"validate_manifest\" {path}, \"standards.list\" {domain?}, \"standards.set\" {domain, key, value, source?}, \"standards.remove\" {domain, key}, \"standards.import\" {from, domain?, keys?}.",
            "inputSchema": {"type": "object", "properties": {
                "action": {"type": "string"}, "path": {"type": "string"}, "name": {"type": "string"},
                "metric": {"type": "boolean"}, "discipline": {"type": "string"}, "kind": {"type": "string"},
                "status": {"type": "string"}, "title": {"type": "string"}, "save": {"type": "boolean"},
                "domain": {"type": "string"}, "key": {"type": "string"}, "value": {},
                "source": {"type": "string"}, "from": {"type": "string"},
                "keys": {"type": "array", "items": {"type": "string"}},
                "to": {"type": "string"}, "template": {"type": "string"}, "confirm": {"type": "boolean"}
            }, "required": ["action"]}}),
        json!({"name": "bim_job", "description": "Start here for BIM work on a project (you need no memory of earlier sessions: the project keeps it). One call per step; answers are short, paged (cursor) and capped; repeating a call is safe. Actions, each with an example of params:\n- briefing {} — one page: revision, what is built per level, open review items, recent changes, handoff notes, the next call.\n- note {text: \"Level 2 ducts reviewed to grid D; mech room next\"} — leave a handoff note in the project.\n- import {path: \"/jobs/hotel/prints\"} — open a folder of prints as the project and classify its sheets.\n- links {pdfs: \"/jobs/hotel/prints\"} — the sheet map: callouts and references (SEE SHEET, 3/E-501) resolved, enlarged plans placed on their overall plans and counted once, match lines, unresolved references.\n- build {level: \"LEVEL 2\"} — build the model from the building spec (the same spec gives the same model; the first build drafts the spec from the prints).\n- resume {path: \"/jobs/hotel/prints\"} — open the job kept for those prints (each step is kept in the folder's .cadaddy folder; a new session resumes the last job by itself).\n- review_next {kind: \"mep_guess\"} — the most important open item with candidates and the documents to check.\n- review_list {status: \"open\", cursor: \"c10\"} — the queue, 10 at a time.\n- resolve {id: \"RV-M1a2b3c4d\", answer: {size_in: [14, 10], bottom_ft: 10.5}, citation: {kind: \"drawing\", document: \"M-101\", ref: \"tag at C-4\"}} — answer an item; anything the documents speak to needs a citation (drawing, schedule, spec, submittal, rfi). A concern from code knowledge alone: {id, concern: \"...\"} raises it for review instead of changing the model.\n- defer {id, reason: \"field to verify the beam depth\"} — leave it for a field decision.\n- rfi {id, question: \"Confirm duct size at C-4\"} — put it on the RFI list.\n- batch {kind: \"mep_guess\", system: \"M-DUCT-SUPP\", answer: {...}, citation: {...}} — one answer for many identical items: returns a preview and a token; call again with confirm: token.\n- log {author: \"agent\", approved: false} — what agents decided, for a person to approve.\n- takeoff {} — quantities. rfis {} — the RFI list (20 most severe; rfis {path: \"/jobs/hotel/rfis.csv\"} exports all). export {path: \"/jobs/hotel/model.ifc\"} — the model as IFC.\nLow-level commands (execute) stay available but aren't needed for these.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["briefing", "note", "import", "links", "resume", "build", "review_next", "review_list", "resolve", "defer", "rfi", "batch", "log", "takeoff", "rfis", "export"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "site_takeoff", "description": "Sitework quantities read off a job's civil sheets (grading, site and utility plans, DXF/DWG; none: the open drawing): earthwork cut AND fill between the existing and proposed surfaces (contours and spot grades), paving, curbs, fences, utility structures with RIM/INV, and storm/sanitary/water pipe LF by size and material with trench excavation and backfill. Each line has its status (read, rule, assumed or insufficient data: no number when a surface is missing), source sheets and the objects whose shares add up to it. Paged with offset and limit (default 100); unknown symbols are listed, not guessed. Opens no dialog.",
        "inputSchema": {"type": "object", "properties": {
            "paths": {"type": "array", "description": "civil sheet files: a path, or {path, sheet} to name the sheet", "items": {}},
            "units_per_foot": {"type": "number"}, "offset": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1},
            "elements": {"type": "boolean", "description": "list each line's objects (default true)"}
        }}}),
        json!({"name": "finishes_takeoff", "description": "Finish takeoff from the job's prints (Division 09/10): reads the print set's DXF sheets (A floor plans with room tags, the ROOM FINISHES schedule and FINISH LEGEND, the door and window schedules, the walls) and takes off floor SF, base LF, wall paint (coats, sheen, primer), wall tile, wallcovering/FRP, ceilings with ACT grid and wire, a transition per door between two floor materials, doors/frames/hardware sets, glazing, and specialties from the company's room-type standards (restrooms, hotel guest rooms and baths, corridors). Per-trade totals first, then the lines, 50 a page; each line has its source (plan sheet, schedule sheet and row, or the rule) and status (drawing, schedule, rule, guess). Filter by level, room, unit_type (hotel unit types from unittypes.read) or trade. Nothing read: a message saying what to load (run arch.read first). Opens no dialog.",
        "inputSchema": {"type": "object", "properties": {
            "dir": {"type": "string", "description": "folder of the print set's DXF sheets (none: the open print set's)"},
            "paths": {"type": "array", "items": {"type": "string"}, "description": "DXF sheet files"},
            "level": {"type": "string"}, "room": {"type": "string"}, "unit_type": {"type": "string"},
            "trade": {"type": "string", "enum": ["flooring", "painting", "ceilings", "doors_frames_hardware", "specialties", "glazing"]},
            "page": {"type": "integer", "minimum": 1},
            "rules": {"type": "array", "description": "the company's room-type standards, replacing the built-in table: [{names: [room name words], rule: text, items: [{description, quantity, category}]}]", "items": {"type": "object"}}
        }}}),
        json!({"name": "framing", "description": "Studs and framing from the job's prints: every wall's fixed members (ends, corners, tees, posts, kings, jacks, headers), both rule layouts (laid out from either end; agreed where they coincide), the \"next stud\" dimension and flags. Answers are compact and paged; entries are kept in the job and re-applied on every rebuild, and repeating one changes nothing. Actions, each with an example of params:\n- build {dir: \"/jobs/sample/prints\"} — read the DXF sheets and frame every wall (none: the sheets framed last, else the open print set).\n- list {level: \"1\", flagged: true, offset: 0, limit: 50} — walls with their counts by status.\n- wall {wall: \"F1-003\", members: true} — one wall: members by status and kind, both layouts, next stud, flags.\n- next_stud {wall: \"F1-003\"} — the next-stud dimension from each end under each layout.\n- field_point {wall: \"F1-003\", tape: {from: \"a\", to_near_edge_in: 15.25}, author: \"agent\"} — a measured stud (or centre_in, or photo {refs: [[x, y, in] ×3], pick: [x, y]}); its run and stacked walls snap to field verified.\n- shop_drawing {file: \"/jobs/sample/shop/L1-studs.dxf\", level: \"1\"} — STUD, JOIST/TRUSS, TENDON/PT layers replace the rule members where they cover.\n- view {wall: \"F1-003\"} or {level: \"1\", walk: true} — draw the elevation / plan on FRAMING-* layers (fixed solid, rule ghosted, dimensions) and the members as 3D boxes for Walk.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["build", "list", "wall", "next_stud", "field_point", "shop_drawing", "view"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "asbuilt", "description": "As-built: field changes back into the model, each with who, when, why and a status (pending, field_decision, rfi_answer, change_order, rejected). Only reviewed changes go into the as-built model; pending ones never change it. Kept in the drawing; the design model is the print set's truth.json (`model`, remembered once given). Actions, each with an example of params:\n- record {kind: \"move\", element: \"E-1-REC-3\", to: [42.5, 18.0], status: \"field_decision\", author: \"agent\", reason: \"RFI-12\", model: \"/jobs/sample/prints\"} — one change (kinds move, reroute {path}, type {type}, size {size}, height {height_ft}, add {at, level}, delete, verify, note; `near: [x, y]` with `level` instead of `element` takes the nearest); kind stud {wall, tape: {from: \"a\", to_near_edge_in: 15.25}} enters a measured stud through the framing (framing build first).\n- import_markups {pdf: \"/jobs/sample/review/E-101.pdf\", confirm: false} — the review markups on a printed sheet (clouds, arrows, callouts) mapped to the elements they mark: a preview; confirm: true keeps them as pending changes.\n- list {status: \"pending\", level: \"1\", offset: 0, limit: 50} — the changes, paged.\n- set_status {ids: [\"AB-0001\"], status: \"change_order\", reason: \"CO-4\"} — review changes.\n- compare {include_pending: false} — how the as-built model differs from the design.\n- export {dir: \"/jobs/sample/asbuilt\"} — an as-built sheet per level (DXF, changes on ASBUILT-CHANGES with a status legend) and asbuilt.ifc with CaDaddy_AsBuilt property sets.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["record", "import_markups", "list", "set_status", "compare", "export"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "cover", "description": "Pre-cover hold points: before a wall or ceiling is closed, every wall face (and ceiling) has a rough-in checklist (boxes, cable, protection_plates, firestop, sleeves, grounding, inspection_signed) and the AHJ signs each inspection phase per level. An area can't be marked ready to cover until its items are done and its phases signed; a refusal lists what is open. In-wall photos are filed on the wall face where they were taken. Kept in the drawing. Actions, each with an example of params:\n- init {model: \"/jobs/sample/prints\"} — the record from the print set's truth.json (once; replace: true starts again).\n- status {level: \"1\", ready: false, offset: 0, limit: 50} — per level and per area, paged.\n- check {area: \"W1-003/A\", item: \"firestop\", by: \"agent\"} / uncheck {area, item} — an item done or reopened (reopening takes ready off).\n- sign {phase: \"Rough-In Electrical\", level: \"1\", inspector: \"AHJ\", permit: \"E-1234\"} — one phase on one level.\n- ready {area: \"W1-003/A\", by: \"Foreman\"} — the hold point: {ready: true} or {ready: false, open_items, unsigned_phases, reason}.\n- wall {at: [12.5, 30.2], level: \"1\"} or {wall: \"W1-003\"} — both faces with checklists and photos; a position picks the face on that side.\n- photo {at: [12.5, 30.2], level: \"1\", uri: \"photos/IMG_0042.jpg\", caption: \"boxes at 18 in\"} — filed on the face of the nearest wall on that side (none within 3 ft: refused).",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["init", "status", "check", "uncheck", "sign", "ready", "wall", "photo"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "validate", "description": "Validate the BIM model against its prints, as the judge. CADaddy holds the rules and makes one evidence packet per area (a room, a corridor stretch, an equipment room): print crops, the model drawn over the same crops, a 3D view and wall elevations, objects.json, rules.json and prompt.md. You judge; CADaddy keeps the findings. The loop:\n1. start {scope: \"building\"} (or \"level\" {level}, \"room\" {room: \"101\"}, \"area\" {area}, \"selection\"; trades?, rules?, out_dir?) — starts or resumes a run; returns {run, areas, next}. Areas unchanged since judged are kept.\n2. next {run} — the next area's packet: its folder, prompt.md (inline when short), the rules and the pictures. Read prompt.md and look at every picture it names.\n3. Judge every rule of the packet for every element it applies to: pass, fail, missing (the print shows it, the model hasn't it: no handle), extra (the model has it, no print shows it: its handle) or unsure (unreadable, document not in the packet, print and notes disagree). Never guess: say unsure.\n4. report {run, area, findings: [{rule, handle?, verdict, issue, expected, found, evidence: [{image: \"prints/…png\", sheet, what}], confidence: 0-1, severity?}]} — fail, missing and extra cite at least one print picture of the packet. A bad report is refused whole with every problem listed: fix and send it again.\n5. Repeat next → judge → report until next says done; then status {run} — accuracy per trade and rule, findings, the false-alarm rate from what people rejected, and on a planted copy the planted errors caught and missed.\nplant {count, seed} opens a copy of the drawing with known errors planted, to measure a judge. People accept or reject each finding in the review queue (bim_job review_list {kind: \"validation\"}).",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["start", "next", "report", "status", "plant"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "guided_job", "description": "For prints → model/takeoff/estimate, call guided_job start then loop guided_job next / guided_job answer. The software runs a fixed pipeline (import → classify → levels → rooms → devices → bim.build → takeoff → estimate) and stops with a question at each checkpoint: confirm a scale, name a room, identify an unknown symbol, spot-check a count. The job waits until the question is answered; an answer that changes what a stage read runs that stage (and the ones after it) again and says what changed. Answers become project rules for future runs. A worklist collects every question, finding and action; each resolved action is undoable. Actions:\n- start {pdfs: folder, goal?: \"cdy\"|\"bim\"|\"takeoff\"|\"estimate\"|\"clash\", auto?: true, answers_from?: an earlier job's .cdy (its sheet answers carry to this revision's same sheets)} — create a job; auto: true takes every default and runs to the end (a stage that found nothing, or a sheet reading below the confidence bar, is still asked).\n- next {} — the next question, or done, or stopped (a stage ended on an error and nothing is open: stopped {stage, message, how_to_go_on}, status \"error\" — terminal, stop polling; a correction such as sheets_set goes on from it).\n- answer {id: \"Q-rooms-23\", answer: \"Correct\"} — answer a question (ids come from next: Q-<stage>-<n>); the pipeline resumes (reply: effect, rerun, changed). Many at once: {answers: [{id, answer}, …]} — each stands alone (an unknown or merged id is a warning, the rest are kept) and the stages they change run again once. A level question takes an elevation (\"12'-6\\\"\" or {elevation_ft: 12.5, name: \"Mezzanine\"}). Each question's if_changed says what an answer other than the default runs again and about how long.\n- sheets_set {\"<sheet number>\": {type?, level?, title?, discipline?, scale?, plan_view?: [x0, y0, x1, y1] sheet inches, not_built?, tables?}} — the sheet-index checkpoint (the first question after classify): its evidence names sheet-index.json (every sheet's reading, flags, views with rectangles) and the PNG pictures of each page and a contact sheet; read the pictures and correct many sheets in one call (or answer the checkpoint \"Correct\"). Each correction is a rule over the readers; the levels stage on runs again. The same form also takes views?: [{rect, is: plan|detail|section|schedule|legend|notes|…, level?}] (what each rectangle of a mixed sheet is), not_linework?: [{rect? | layer?, not: wall|device|any}], registration?: {to: \"<plan sheet>\", pairs: [{sheet: [x, y], plan: [x, y]}, …]} and symbols?: [{rect, kind, mark?, mounting?}] (a legend symbol read off its picture); by?: agent|user|<name> is kept with each answer. A reading below the job's confidence bar (start {confidence_bar?}) makes the checkpoint always asked, in auto mode too.\n- questions {all?: bool} — every open question (all: answered ones too) with its crop picture, to answer many at once.\n- review {sheet: \"<sheet number>\"} — everything the job read on one sheet (type, level, scale and source, views and rectangles, tables, confidence and flags, answers given and by whom, what answers kept out, devices read, its registration) and the answer form.\n- set_mode {auto: true} — run the job on unattended from here (answers given are kept); auto: false makes it stop at checkpoints again.\n- status {} — job progress, findings and open worklist items.\n- explain {stage?} — what a stage does and its state.\n- rules {} — learned project rules.\n- report {} — final report.\n- worklist {status?: \"pending\"|\"resolved\"|\"info\", stage?} — the unified worklist.\n- undo {id} — undo a resolved worklist action.",
            "inputSchema": {"type": "object", "properties": {"action": {"type": "string", "enum": ["start", "next", "answer", "set_mode", "status", "explain", "rules", "report", "worklist", "undo"]}, "params": {"type": "object"}}, "required": ["action"]}}),
        json!({"name": "mep", "description": "MEP review: list every run/fitting/item the reader made, grouped by system and level, with confidence and the source of its height and size. Edit a run's size, height or system, mark it reviewed, and rebuild the model keeping hand edits. Actions: \"list\" (default) returns items (paged, default 50), \"edit\" changes one item by its stable id (e.g. \"R1\"); one element at a time, kept through the documents being read again and every rebuild (each change a correction with the documents' value beside it): \"add\" (mep.add: a duct or pipe run, joined from an existing run's end or a unit with from: {run: \"R1\"}; an air terminal or sprinkler head; a piece of equipment with tag, kind, at, size_ft, height_ft), \"move\" (delta_ft: [dx, dy] or to, bottom_ft), \"resize\" (size_in; equipment size_ft, height_ft), \"delete\", \"set\" (type_mark, new_system, kind, properties), each naming its element by handle, run, tag, edit or element + level + at; \"edits\" lists them (applied or orphaned) and revert: \"ME-3\" takes one back; \"casework\" reads the open architectural floor plan's casework and plumbing fixtures with their schedule: each item's tag, kind, 3D family, position, height, source (sheet, schedule) and status (schedule / note / pattern / tag), paged by cursor and limit; place: true makes each item with a family that model.",
        "inputSchema": {"type": "object", "properties": {
            "action": {"type": "string"},
            "level": {"type": "string"}, "system": {"type": "string"}, "guessed_only": {"type": "boolean"},
            "cursor": {"type": "integer", "minimum": 0, "description": "offset for paging (list action)"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "items per page (default 50, max 200)"},
            "id": {"type": "string", "description": "stable run id (e.g. \"R1\")"},
            "size_in": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "bottom_ft": {"type": "number"}, "reviewed": {"type": "boolean"},
            "edited_by": {"type": "string", "description": "who made this edit (default \"agent\")"},
            "rebuild": {"type": "boolean"},
            "place": {"type": "boolean", "description": "casework action: place the 3D family of each read item"},
            "kind": {"type": "string", "description": "casework action: only this kind (e.g. \"vanity\", \"water_closet\"); add/set: the terminal's or unit's kind"},
            "sheet": {"type": "string", "description": "casework action: the sheet number to record as the source"}
        }}}),
        json!({"name": "import_check", "description": "Check the quality of a PDF-imported drawing: scale, layers, text recovery, fills, symbols, grid. Returns pass/fail, a score (0-100), per-check results with evidence for zoom-to, and hard-fail IDs (SCALE, FILLS, SYMBOLS each fail on their own). Optionally check a file by path without opening it.",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string", "description": "file path to check without opening (omit to check the current drawing)"}}}}),
        json!({"name": "bim_from_pdf", "description": "One-call PDF to BIM: reads the print set's sheet index (one PDF of any number of pages, or a folder), imports its plan pages (every page when it has no index), checks quality, drafts a building spec with one stacked level per floor plan and builds the 3D model, saved at `out` (default a temp folder; nothing is written next to the PDFs). Returns .cdy paths, the pages built from, check results, built counts, warnings and exact next steps.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string", "description": "PDF file or folder of PDFs"},
                "out": {"type": "string", "description": ".cdy file to save the model to (default: a temp folder)"},
                "force": {"type": "boolean", "description": "build even if import check fails"}
            }, "required": ["path"]}}),
        json!({"name": "arch_read", "description": "Read the architecture of the open job's prints: doors (mark, hand, the rooms it swings into and from, card reader), windows, the stair and elevator, and rooms with their finishes (floor, base, wall, ceiling) and device plate colours, from the A floor plans, roof plan and door/hardware/window/finish schedules (the guided job's drawing, else the open print set's DXF sheets, else the drawing). Every item carries its source (plan sheet; schedule sheet of its row) and status (drawing, schedule, or guess with why); unmarked doors and rooms without a finish row are listed in misses. Preview by default; apply: true merges it into the building spec (one undo step). With no A sheets it says what to load.",
        "inputSchema": {"type": "object", "properties": {
            "level": {"type": "string", "description": "only this level (code \"2\" or name \"Level 2\")"},
            "apply": {"type": "boolean", "description": "merge into the building spec (default false: preview)"},
            "author": {"type": "string", "description": "who applies it (default \"user\")"},
            "offset": {"type": "integer", "minimum": 0, "description": "first door and room listed"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "doors and rooms listed (default 50)"}
        }}}),
        json!({"name": "callouts", "description": "List cross-reference callouts from the imported print set: section marks, elevation tags, detail bubbles, enlarged-plan boundaries, match lines and key plans. Each callout shows its source sheet, kind, detail number, target sheet, and whether it resolves or is broken (with the reason). With no print set imported it returns no items and a hint saying how to import one.",
        "inputSchema": {"type": "object", "properties": {
            "kind": {"type": "string", "description": "filter by kind: section_mark, elevation_tag, detail_bubble, enlarged_plan, match_line, key_plan"},
            "status": {"type": "string", "description": "filter: resolved or broken"},
            "level": {"type": "string", "description": "filter by level name (matches sheets containing this level)"},
            "page": {"type": "integer", "minimum": 1, "description": "page number (default 1)"},
            "page_size": {"type": "integer", "minimum": 1, "maximum": 200, "description": "items per page (default 50)"}
        }}}),
        json!({"name": "workflows", "description": "The main workflows with exact example calls: pdf-to-bim (PDF → BIM → takeoff → estimate), guided-job, view-3d, plot-set, bim-work, convert-folder. Each flow has its steps with the MCP call, the same steps as cadaddy-cli commands (`cli`), and `guide`: the whole guide as text (what `cadaddy-cli guide` prints).",
            "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "job_status", "description": "Check on background operations. Returns whether CADaddy is busy and what it is doing (opening files, building models, rendering). Long commands like bim.from_pdf and model.build report progress here. Use wait_until_idle to block until done.",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "string", "description": "job id (omit to see all)"}}}}),
    ];
    mep_edit_properties(&mut tools);
    tools.push(element_tool());
    if has_ui {
        tools.push(json!({"name": "screenshot", "description": "Screenshot the CADaddy window (PNG).", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}}}));
        tools.push(json!({"name": "ui_inspect", "description": "UI state: panels, canvas rect, view, cursor and snap, performance.", "inputSchema": {"type": "object", "properties": {}}}));
        tools.push(json!({"name": "answer_close_prompt", "description": "When the app shows \"Save changes to …?\" (a person closed a drawing or the app), answer it: save, discard or cancel. Fails when no such question is open.",
            "inputSchema": {"type": "object", "properties": {"choice": {"type": "string"}}, "required": ["choice"]}}));
        tools.push(json!({"name": "quit_app", "description": "Quit CADaddy. Refused while a drawing has unsaved changes unless save: true (saves each to its own file first) or discard: true.",
            "inputSchema": {"type": "object", "properties": {"save": {"type": "boolean"}, "discard": {"type": "boolean"}}}}));
        tools.push(json!({"name": "ui_elements", "description": "The controls on screen now, dialogs and menus included: label, role (button, checkbox, radio, tab, combobox, textedit, value, menuitem, link), screen rectangle [x,y,w,h], enabled, selected, focused. Filter by exact `label` or `role`. Click one with ui_click {x, y, space:\"screen\"} at its centre; visible false means a menu, popup or window covers it (the click would reach that).",
            "inputSchema": {"type": "object", "properties": {"label": {"type": "string"}, "role": {"type": "string"}, "focused": {"type": "boolean"}}}}));
        tools.push(json!({"name": "ui_click", "description": "Click in the drawing area at world coordinates (or screen with space:\"screen\"). Right button = Enter.", "inputSchema": {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}, "space": {"type": "string"}, "button": {"type": "string"}}, "required": ["x", "y"]}}));
    }
    json!({ "tools": tools })
}

/// The `mep` tool's parameters for one element at a time (mep.add, mep.move, mep.resize,
/// mep.delete, mep.set, mep.edits), apart from its literal (one `json!` that large overflows the
/// macro's recursion).
fn mep_edit_properties(tools: &mut [Value]) {
    let Some(props) = tools.iter_mut().find(|t| t["name"] == "mep").and_then(|t| t["inputSchema"]["properties"].as_object_mut()) else { return };
    let text = |d: &str| json!({"type": "string", "description": d});
    let pair = |d: &str| json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": d});
    let more = [
        ("handle", text("add/move/resize/delete/set: the built element (hex handle)")),
        ("run", text("add/move/resize/delete/set: a run by its stable id")),
        ("tag", text("equipment by its tag (add: the new unit's tag)")),
        ("edit", text("an element an earlier add put in, by that edit's id (\"ME-2\")")),
        ("element", text("add: run|duct|pipe|terminal|diffuser|register|grille|sprinkler|equipment; with level and at, the element nearest there")),
        ("at", pair("drawing units: a terminal's or unit's place, or where to find an element")),
        (
            "points",
            json!({"type": "array", "items": {"type": "array", "items": {"type": "number"}}, "description": "add run: its path, drawing units"}),
        ),
        ("from", json!({"type": "object", "description": "add: what the new run starts on ({run}, {tag}, {handle}, {edit}; end: start|end)"})),
        ("to", json!({"description": "add: what the new run ends on (as from); move: [x, y] where it goes"})),
        ("delta_ft", pair("move: by how much, feet")),
        ("size_ft", pair("equipment plan size, feet")),
        ("height_ft", json!({"type": "number"})),
        ("type_mark", text("set: equipment's type mark")),
        ("new_system", text("set: a run's or terminal's new system")),
        ("properties", json!({"type": "object", "description": "set: name → value (null removes one of equipment's)"})),
        ("systems", json!({"type": "array", "items": {"type": "string"}})),
        ("made", text("add: drawn|derived|inferred (default inferred)")),
        ("basis", text("add: why it is there")),
        ("reason", text("why: kept with the correction")),
        ("by", text("user or agent")),
        ("revert", text("edits action: the edit to take back")),
        ("status", text("edits action: applied|orphaned")),
    ];
    for (k, v) in more {
        props.insert(k.to_string(), v);
    }
}

/// The `element` tool (Q6686): one building element of any family placed, edited, moved or
/// deleted by hand (element.add, element.edit, element.move, element.delete, element.list).
fn element_tool() -> Value {
    let text = |d: &str| json!({"type": "string", "description": d});
    let num = |d: &str| json!({"type": "number", "description": d});
    let pair = |d: &str| json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": d});
    let mut props = serde_json::Map::new();
    for (k, v) in [
        ("action", text("add (default) | edit | move | delete | list")),
        (
            "family",
            text(
                "add: joist, rim, blocking, truss, rafter, header, plate, stud, beam, column, footing, brace, wall, floor, ceiling, roof, soffit, railing, door, window, base_cabinet, wall_cabinet, tall_cabinet, countertop, shelving, casework, bed, desk, table, chair, sofa, dresser, wardrobe, furniture, equipment, device, light, plumbing_fixture, or any other name (a generic element); list: only this family",
            ),
        ),
        ("handle", text("edit/move/delete: the element (hex handle)")),
        ("level", text("its level (default the host's); list: only this level")),
        ("start", pair("a line's start (members, walls, railings, cabinet runs)")),
        ("end", pair("a line's end")),
        (
            "points",
            json!({"type": "array", "items": {"type": "array", "items": {"type": "number"}}, "description": "a line's points, or a slab/ceiling/roof outline"}),
        ),
        ("at", pair("a point element's place (column, piece, device, door, window)")),
        ("unit", text("drawing (default) | ft | in: of every plan coordinate")),
        ("host", text("a wall (door/window in it; a piece against its face), a ceiling (hung under it), a floor or roof (set on it): hex handle")),
        ("justify", text("center | left | right: a line's body beside its line")),
        ("rotation_deg", num("a point element's turn, counter-clockwise")),
        ("size", text("nominal lumber \"2x10\" or inches \"36x24x30\"")),
        (
            "size_in",
            json!({"type": "array", "items": {"type": "number"}, "minItems": 1, "maxItems": 3, "description": "inches: a line [across, vertical]; a point [width, depth, height]; a door/window [width, height]; an outline [thickness]; a height of 0 reaches the level above"}),
        ),
        ("bottom_ft", num("its underside over its level's floor, feet")),
        ("top_ft", num("its top over its level's floor, feet")),
        ("elevation_ft", num("its underside, absolute feet")),
        ("type", text("type name or what it is bought as")),
        ("kind", text("a device's or equipment's kind")),
        ("tag", text("its mark")),
        ("type_mark", text("its type mark")),
        ("material", text("its material")),
        ("spec_section", text("its specification section")),
        ("circuit", text("its circuit")),
        ("properties", json!({"type": "object", "description": "name → value (edit: null removes one)"})),
        ("made", text("drawn | derived | inferred (default drawn with a sheet, else inferred)")),
        ("sheet", text("the sheet that draws it")),
        ("basis", text("why it is there")),
        ("unsure", json!({"type": "boolean"})),
        ("note", text("a note kept with it")),
        ("by", text("user | agent")),
        ("repeat", json!({"type": "object", "description": "add: {count, spacing_in, direction?: [dx, dy]}: copies side by side (a joist layout)"})),
        ("delta_ft", json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 3, "description": "move: [dx, dy, dz?] feet"})),
        ("to", pair("move: where its start or point goes")),
        ("rotate_deg", num("move: turn about its start or point")),
        ("cursor", json!({"type": "integer", "minimum": 0, "description": "list: offset"})),
        ("limit", json!({"type": "integer", "minimum": 1, "maximum": 500, "description": "list: per page (default 100)"})),
    ] {
        props.insert(k.to_string(), v);
    }
    json!({"name": "element", "description": "Place ONE building element by hand where the sheets put it, when the builders miss it or get it wrong: any family (joist, beam, truss, column, wall, slab, door, window, cabinet run, bed, equipment, device, luminaire, or any other name) by a line (start/end), a point (at + rotation_deg), an outline (points) or a host (a wall, ceiling or floor), with its level, height (bottom_ft / top_ft / elevation_ft, else the family's), size (size or size_in, else the family's generic size by rule), type, tag, properties and provenance (sheet, made, basis, unsure). It is a normal model element (every view, takeoff, BOM, clash, bim.element, AR export) kept through every rebuild (an add override). Actions: add (default; repeat lays copies side by side), edit (any value; the element is laid out again), move (delta_ft, to, rotate_deg, level; a generated element: a move override), delete (a generated element: a delete override), list. Ducts, pipes and terminals: the mep tool; conduit: conduit.route.",
        "inputSchema": {"type": "object", "properties": Value::Object(props)}})
}

/// A new session picks up the job kept last (Q5276): when no print set is open and the drawing
/// is empty, the kept print set and drawing are opened again. What was resumed, if anything.
fn resume_kept(b: &mut dyn Backend) -> Option<Value> {
    exec(b, "printset.resume", json!({"auto": true})).ok().filter(|r| r["resumed"] == json!(true))
}

/// Keep the job in the print folder after a step that changed it, so the next session resumes
/// it. Nothing to keep (no print set open) isn't worth a word; a folder that can't be written is.
fn keep(b: &mut dyn Backend, out: &mut Value) {
    if let Err(e) = exec(b, "printset.keep", json!({}))
        && !e.contains("no print-set project open")
        && let Some(o) = out.as_object_mut()
    {
        o.insert("not_kept".into(), json!(e.chars().take(200).collect::<String>()));
    }
}

/// The briefing's next call as a `bim_job` call that runs as given (`{action, params}`).
fn bim_job_next(call: &str) -> Value {
    let action = |a: &str, p: Value| json!({"action": a, "params": p});
    if call.starts_with("bim.build") {
        action("build", json!({}))
    } else if call.starts_with("review.next") {
        action("review_next", json!({}))
    } else if call.starts_with("bim.takeoff") || call.starts_with("takeoff") {
        action("takeoff", json!({}))
    } else if call.starts_with("printset.open") {
        action("import", json!({"path": "<the folder of prints>"}))
    } else {
        Value::Null
    }
}

/// The `bim_job` tool: one job-level action per call (see its description).
fn bim_job(b: &mut dyn Backend, a: &Value) -> Result<Value, String> {
    let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
    let action = a.get("action").and_then(Value::as_str);
    if action == Some("resume") {
        return exec(b, "printset.resume", params);
    }
    let resumed = if action == Some("import") { None } else { resume_kept(b) };
    let mut out = bim_job_action(b, action, params)?;
    if matches!(action, Some("import" | "build" | "note" | "resolve" | "defer" | "rfi" | "batch")) {
        keep(b, &mut out);
    }
    if action == Some("briefing") {
        let next = bim_job_next(out["next"]["call"].as_str().unwrap_or_default());
        if !next.is_null() {
            out["next"]["bim_job"] = next;
        }
    }
    if let (Some(r), Some(o)) = (resumed, out.as_object_mut()) {
        o.insert("resumed".into(), json!({"name": r["name"], "folder": r["folder"]}));
    }
    Ok(out)
}

fn bim_job_action(b: &mut dyn Backend, action: Option<&str>, params: Value) -> Result<Value, String> {
    let command = match action {
        Some("briefing") => "project.briefing",
        Some("note") => "project.note",
        Some("build") => "bim.build",
        Some("review_next") => "review.next",
        Some("review_list") => "review.list",
        Some("resolve") => "review.resolve",
        Some("defer") => "review.defer",
        Some("rfi") => "review.rfi_draft",
        Some("batch") => "review.batch",
        Some("log") => "review.log",
        // The model's quantities (by level and trade), not the 2D linework lengths.
        Some("takeoff") => "bim.takeoff",
        Some("export") => "export",
        Some("rfis") => {
            // The RFI list: exported in full with a path, else a compact page.
            if params.get("path").is_some() {
                return exec(b, "rfi.export", params);
            }
            let v = exec(b, "rfi.list", params)?;
            let items: Vec<Value> = v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .take(20)
                .map(|i| json!({"id": i["id"], "title": i["title"], "severity": i["severity"], "status": i["status"], "level": i["level"]}))
                .collect();
            return Ok(
                json!({"total": v["total"], "bySeverity": v["bySeverity"], "items": items, "more": "bim_job rfis {path: \"rfis.csv\"} exports the whole list"}),
            );
        }
        Some("import") => {
            // The job kept for these prints, if any, goes on (its drawing: spec, model, review).
            if let Some(path) = params.get("path").filter(|p| p.is_string()) {
                let _ = exec(b, "printset.resume", json!({"path": path, "auto": true}));
            }
            // Open the prints as the project, classify sheets, then run readers.
            let opened = exec(b, "printset.open", params)?;
            let classified = exec(b, "printset.classify", json!({}))?;
            // Run each reader in dependency order on the classified sheets.
            let mut reader_results = json!({});
            for (cmd, key) in [
                ("structure.read", "structure"),
                ("walls.read", "walls"),
                ("ceilings.read", "ceilings"),
                ("arch.read", "arch"),
                ("ducts.read", "ducts"),
                ("pipes.read", "pipes"),
                ("conduit.read", "conduit"),
                ("trays.read", "trays"),
                ("sprinklers.read", "sprinklers"),
                ("gear.read", "gear"),
                ("mep.equipment.read", "equipment"),
                ("mep.read_devices", "devices"),
                ("site.read", "site"),
                ("mep.heights", "heights"),
                ("rfi.read", "rfis"),
            ] {
                match exec(b, cmd, json!({})) {
                    Ok(v) => {
                        reader_results[key] = json!({"ok": true, "summary": v.get("message")});
                    }
                    Err(e) => {
                        reader_results[key] = json!({"ok": false, "error": e.chars().take(200).collect::<String>()});
                    }
                }
            }
            return Ok(
                json!({"opened": {"name": opened["name"], "sheets": opened["sheets"], "revision": opened["revision"]}, "classified": classified, "readers": reader_results, "next": "bim_job build {}"}),
            );
        }
        Some("links") => {
            // The sheet map, short: callouts counted by kind, the first unresolved ones.
            let v = exec(b, "printset.links", params)?;
            let mut by_kind: std::collections::BTreeMap<String, (u64, u64)> = std::collections::BTreeMap::new();
            for c in v["callouts"].as_array().into_iter().flatten() {
                let e = by_kind.entry(c["kind"].as_str().unwrap_or("?").to_string()).or_default();
                e.0 += 1;
                if c["resolved"] == true {
                    e.1 += 1;
                }
            }
            let kinds: serde_json::Map<String, Value> = by_kind.into_iter().map(|(k, (n, r))| (k, json!({"count": n, "resolved": r}))).collect();
            let unresolved: Vec<Value> = v["unresolved"].as_array().into_iter().flatten().take(20).cloned().collect();
            return Ok(json!({
                "sheets": v["sheets"].as_array().map_or(0, Vec::len), "pages_read": v["pages_read"],
                "callouts": v["callouts"].as_array().map_or(0, Vec::len), "resolved_pct": v["resolved_pct"], "by_kind": kinds,
                "enlarged": v["enlarged"], "match_lines": v["match_lines"], "levels": v["levels"], "double_counted": v["double_counted"],
                "unresolved": unresolved, "unresolved_total": v["unresolved"].as_array().map_or(0, Vec::len),
                "more": "execute printset.links {pdfs} for every callout and fact",
            }));
        }
        Some(other) => {
            return Err(format!(
                "bim_job has no action `{}` — use briefing, note, import, links, resume, build, review_next, review_list, resolve, defer, rfi, batch, log, takeoff, rfis or export",
                other.chars().take(30).collect::<String>()
            ));
        }
        None => return Err("bim_job needs an action — start with {action: \"briefing\"}".into()),
    };
    exec(b, command, params)
}

/// Rooms listed a page at a time (`limit`, default [`ROOMS_PAGE`]; `offset`), within the agent
/// answer cap: `count` stays every room, `next` is the next page's offset.
fn rooms_page(mut v: Value, a: &Value) -> Value {
    let offset = a.get("offset").and_then(Value::as_u64).map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let limit = a.get("limit").and_then(Value::as_u64).map_or(ROOMS_PAGE, |n| usize::try_from(n).unwrap_or(ROOMS_PAGE).clamp(1, ROOMS_PAGE_MAX));
    let Some(all) = v.get_mut("rooms").and_then(Value::as_array_mut) else { return v };
    let total = all.len();
    let mut page: Vec<Value> = std::mem::take(all).into_iter().skip(offset).take(limit).collect();
    let mut shown = page.len();
    loop {
        let mut out = v.clone();
        out["rooms"] = json!(page);
        out["offset"] = json!(offset);
        if offset.saturating_add(shown) < total {
            out["next"] = json!(offset + shown);
        }
        if out.to_string().len() <= cadaddy_engine::cmd::agentready::ANSWER_MAX || page.len() <= 1 {
            return out;
        }
        page.pop();
        shown = page.len();
    }
}

fn exec(b: &mut dyn Backend, command: &str, params: Value) -> Result<Value, String> {
    b.call("engine.execute", json!({"command": command, "params": params}))
}

fn text(v: &Value) -> Value {
    json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(v).unwrap_or_default()}]})
}

fn err_text(e: &str) -> Value {
    let clean: String = e.chars().map(|c| if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' { '\u{FFFD}' } else { c }).collect();
    json!({"content": [{"type": "text", "text": clean}], "isError": true})
}

/// Whether `v` fits the subset of JSON Schema the tool definitions use: `type`, `items`,
/// `minItems`, `maxItems` and `minimum`.
fn fits(v: &Value, schema: &Value) -> bool {
    let typed = match schema["type"].as_str() {
        Some("string") => v.is_string(),
        // JSON Schema integers include numbers such as 2.0.
        Some("integer") => v.as_f64().is_some_and(|f| f.fract() == 0.0),
        Some("number") => v.is_number(),
        Some("boolean") => v.is_boolean(),
        Some("array") => v.is_array(),
        Some("object") => v.is_object(),
        _ => true,
    };
    let len = v.as_array().map(Vec::len);
    typed
        && schema["minimum"].as_f64().is_none_or(|m| v.as_f64().is_none_or(|f| f >= m))
        && schema["minItems"].as_u64().is_none_or(|m| len.is_none_or(|n| n as u64 >= m))
        && schema["maxItems"].as_u64().is_none_or(|m| len.is_none_or(|n| n as u64 <= m))
        && (schema["items"].is_null() || v.as_array().is_none_or(|a| a.iter().all(|i| fits(i, &schema["items"]))))
}

/// A number as a person writes it (`1`, not `1.0`).
fn plain_number(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

/// What a property's schema asks for, in words ("a whole number ≥ 1", "a list of 2 numbers").
fn describe(schema: &Value) -> String {
    let one = match schema["type"].as_str() {
        Some("string") => "text",
        Some("integer") => "a whole number",
        Some("number") => "a number",
        Some("boolean") => "true or false",
        Some("array") => "a list",
        Some("object") => "an object",
        _ => "a valid value",
    };
    if schema["type"] == "array" {
        let items = &schema["items"];
        let of = if items.is_null() {
            "items".to_string()
        } else if items["type"] == "array" && items["minItems"].is_u64() && items["minItems"] == items["maxItems"] {
            format!("lists of {} {}", items["minItems"], describe_plural(&items["items"]))
        } else {
            describe_plural(items).to_string()
        };
        return match (schema["minItems"].as_u64(), schema["maxItems"].as_u64()) {
            (Some(a), Some(b)) if a == b => format!("a list of {a} {of}"),
            (Some(a), Some(b)) => format!("a list of {a} to {b} {of}"),
            (Some(a), None) => format!("a list of at least {a} {of}"),
            (None, Some(b)) => format!("a list of at most {b} {of}"),
            (None, None) if schema["items"].is_null() => one.to_string(),
            (None, None) => format!("a list of {of}"),
        };
    }
    match schema["minimum"].as_f64() {
        Some(m) => format!("{one} ≥ {}", plain_number(m)),
        None => one.to_string(),
    }
}

/// The plural of what a schema asks for ("numbers").
fn describe_plural(schema: &Value) -> &'static str {
    match schema["type"].as_str() {
        Some("string") => "text values",
        Some("integer") => "whole numbers",
        Some("number") => "numbers",
        Some("boolean") => "true/false values",
        Some("array") => "lists",
        Some("object") => "objects",
        _ => "items",
    }
}

/// Arguments checked against the tool's input schema: an object, required properties present and
/// each given property fitting its schema (`null` counts as not given). `Err` is the
/// invalid-params message.
fn check_args(name: &str, args: &Value) -> Result<Value, String> {
    let defs = tool_definitions(true);
    let schema = defs["tools"].as_array().and_then(|t| t.iter().find(|t| t["name"] == name)).map(|t| t["inputSchema"].clone());
    let Some(schema) = schema else { return Err(format!("unknown tool `{name}`")) };
    let a = match args {
        Value::Null => json!({}),
        Value::Object(_) => args.clone(),
        _ => return Err(format!("`arguments` of `{name}` must be an object")),
    };
    for key in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if a.get(key).is_none_or(Value::is_null) {
            return Err(format!("`{name}` needs `{key}`"));
        }
    }
    for (key, prop) in schema["properties"].as_object().into_iter().flatten() {
        if let Some(v) = a.get(key).filter(|v| !v.is_null())
            && !fits(v, prop)
        {
            return Err(format!("`{key}` of `{name}` must be {}", describe(prop)));
        }
    }
    Ok(a)
}

/// Whether a command-catalog entry's id, label or one of its aliases contains `f` (lower case).
fn command_matches(c: &Value, f: &str) -> bool {
    let has = |s: &str| s.to_ascii_lowercase().contains(f);
    ["id", "label"].iter().any(|k| c[*k].as_str().is_some_and(has))
        || c["aliases"].as_array().is_some_and(|a| a.iter().filter_map(Value::as_str).any(has))
}

/// Run a tool. `Err` is a protocol error (unknown tool, or arguments that don't fit its input
/// schema), answered with JSON-RPC invalid params; a failing tool is an `isError` result.
pub fn call_tool(b: &mut dyn Backend, name: &str, args: &Value) -> Result<Value, String> {
    let mut a = check_args(name, args)?;
    // `find_text {pattern}`: what an agent tries first; the texts command filters by `contains`.
    if name == "find_text"
        && let Some(o) = a.as_object_mut()
        && !o.contains_key("contains")
        && let Some(p) = o.remove("pattern").filter(|p| !p.is_null())
    {
        o.insert("contains".into(), p);
    }
    let unknown = unknown_args(name, &a);
    // A tool whose default action changes the drawing never runs with an argument it doesn't have.
    if STRICT_ARGS.contains(&name)
        && let Some(first) = unknown.first()
    {
        return Err(first.replace("(it was ignored)", "(nothing was done)"));
    }
    let mut out = run_tool(b, name, a)?;
    // A failed call says what was wrong in its own message; a warning glued onto it names the
    // same parameter a second time.
    if !unknown.is_empty() && out["isError"] != true {
        add_warnings(&mut out, &unknown);
    }
    Ok(out)
}

/// Tools whose default action changes the drawing or the session: an unknown argument is an error.
const STRICT_ARGS: &[&str] = &["undo", "redo", "close_drawing", "close_all", "switch_drawing", "cancel", "quit_app"];

/// The names in `args` that tool `name`'s input schema doesn't list, as warnings.
fn unknown_args(name: &str, args: &Value) -> Vec<String> {
    let defs = tool_definitions(true);
    let Some(schema) = defs["tools"].as_array().and_then(|t| t.iter().find(|t| t["name"] == name)).map(|t| &t["inputSchema"]) else {
        return Vec::new();
    };
    if schema["additionalProperties"].as_bool() == Some(true) {
        return Vec::new();
    }
    let known = schema["properties"].as_object();
    args.as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| !v.is_null() && !known.is_some_and(|p| p.contains_key(*k)))
        .map(|(k, _)| format!("`{}` is not a parameter of {name} (it was ignored); see tools/list for its parameters", cadaddy_engine::clip_input(k)))
        .collect()
}

/// Add `warnings` to a tool result: into its JSON text when that is an object, else as a line of
/// text after it.
fn add_warnings(out: &mut Value, warnings: &[String]) {
    let Some(content) = out["content"].as_array_mut() else { return };
    // A result that starts with something else (render answers with an image) gets the warnings as a text line after it.
    let Some(item) = content.first_mut().filter(|c| c["type"] == "text") else {
        content.push(json!({"type": "text", "text": format!("warnings: {}", warnings.join("; "))}));
        return;
    };
    match item["text"].as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()) {
        Some(Value::Object(mut o)) => {
            let w = o.entry("warnings").or_insert_with(|| json!([]));
            if let Some(a) = w.as_array_mut() {
                a.extend(warnings.iter().map(|m| json!(m)));
            }
            item["text"] = json!(serde_json::to_string_pretty(&Value::Object(o)).unwrap_or_default());
        }
        _ => {
            if let Some(c) = out["content"].as_array_mut() {
                c.push(json!({"type": "text", "text": format!("warnings: {}", warnings.join("; "))}));
            }
        }
    }
}

fn run_tool(b: &mut dyn Backend, name: &str, a: Value) -> Result<Value, String> {
    let r = match name {
        "command_line" => b.call("cmdline.input", a),
        "script" => b.call("cmdline.script", a),
        "execute" => b.call(
            "engine.execute",
            json!({"command": a.get("command").cloned().unwrap_or(Value::Null), "params": a.get("params").cloned().unwrap_or(json!({}))}),
        ),
        "execute_many" => b.call("engine.executeMany", json!({"commands": a.get("commands").cloned().unwrap_or(json!([])), "stopOnError": a.get("stopOnError").cloned().unwrap_or(json!(false))})),
        "watch_events" => b.call("events.subscribe", json!({"on": a.get("on").and_then(Value::as_bool).unwrap_or(true)})),
        "list_commands" => b.call("engine.commands", json!({"filter": a.get("filter").cloned().unwrap_or(Value::Null)})).map(|v| {
            let f = a.get("filter").and_then(Value::as_str).map(str::to_ascii_lowercase);
            match (v, f) {
                (Value::Array(items), Some(f)) => Value::Array(items.into_iter().filter(|c| command_matches(c, &f)).collect()),
                (v, _) => v,
            }
        }),
        "inspect_drawing" => b.call("drawing.inspect", a),
        "query_entities" => b.call("engine.execute", json!({"command": "entities", "params": a})),
        "find_text" => b.call("engine.execute", json!({"command": "texts", "params": a})),
        "drawing_summary" => b.call("drawing.summary", a),
        "drawing_query" => b.call("drawing.query", a),
        "stairs" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("detect") => "stairs.detect",
                Some("confirm") => "stairs.confirm",
                _ => "stairs.list",
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            b.call("engine.execute", json!({"command": command, "params": params}))
        }
        "rooms" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("get") => "rooms.get",
                Some("goto") => "rooms.goto",
                Some("build") => "rooms.build",
                _ => "rooms.list",
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
                o.remove("limit");
                o.remove("offset");
                // A list leaves the outlines out unless asked: a whole building's would flood
                // an agent's context.
                if command == "rooms.list" && !o.contains_key("outline") {
                    o.insert("outline".into(), json!(false));
                }
            }
            let r = b.call("engine.execute", json!({"command": command, "params": params}));
            if command == "rooms.list" { r.map(|v| rooms_page(v, &a)) } else { r }
        }
        "bim_types" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("set") => "bim.set_type",
                Some("remove") => "bim.remove_type",
                Some("get_spec") => "bim.get_spec",
                Some("set_spec") => "bim.set_spec",
                Some("unset_spec") => "bim.unset_spec",
                _ => "bim.types",
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            b.call("engine.execute", json!({"command": command, "params": params}))
        }
        "bim_props" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("get") => "bim.props.get",
                Some("set") => "bim.props.set",
                Some("find") => "bim.props.find",
                Some("batch") => "bim.props.batch",
                Some("summary") => "bim.props.summary",
                Some("fill") => "bim.props.fill",
                Some("check") => "bim.props.check",
                Some("schedule") => "bim.schedule",
                _ => return Ok(err_text("bim_props needs an action: get, set, find, batch, summary, fill, check or schedule")),
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            exec(b, command, params)
        }
        "codebook" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("select") => "code.select",
                Some("rules") => "code.rules",
                Some("check") => "code.check",
                Some(other) => return Err(format!(
                    "codebook has no action `{other}` — use select, rules or check"
                )),
                None => return Err("codebook needs an action — start with {action: \"select\"}".into()),
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            b.call("engine.execute", json!({"command": command, "params": params}))
        }
        "project_rules" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("list") | None => "project.rules.list",
                Some("get") => "project.rules.get",
                Some("set") => "project.rules.set",
                Some("remove") => "project.rules.remove",
                Some("preview") => "project.rules.preview",
                Some("label") => "project.rules.label",
                Some("import") => "project.rules.import",
                Some("export") => "project.rules.export",
                Some(other) => return Err(format!(
                    "project_rules has no action `{other}` — valid actions: list, get, set, remove, preview, label, import, export"
                )),
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            // Default set_by to "agent" for MCP calls to set.
            if command == "project.rules.set"
                && let Some(o) = params.as_object_mut()
                && !o.contains_key("set_by")
            {
                o.insert("set_by".to_string(), json!("agent"));
            }
            b.call("engine.execute", json!({"command": command, "params": params}))
        }
        "bim_spec_import" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("accept") => "bim.spec_accept",
                _ => "bim.spec_import",
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            b.call("engine.execute", json!({"command": command, "params": params}))
        }
        "new_drawing" => b.call("engine.execute", json!({"command": "new", "params": a})),
        "open" => b.call("app.open", a),
        "save" => b.call("app.save", a),
        "cancel" => b.call("cmdline.key", json!({"key": "escape"})),
        "get_prompt" => b.call("cmdline.state", json!({})),
        "wait_until_idle" => {
            let limit = a.get("timeoutMs").and_then(Value::as_u64).unwrap_or(30_000).min(600_000);
            let start = std::time::Instant::now();
            loop {
                let st = b.call("cmdline.state", json!({}));
                let busy = st.as_ref().is_ok_and(|v| v["busy"] == json!(true));
                if !busy {
                    break st;
                }
                if start.elapsed().as_millis() as u64 >= limit {
                    break st.map(|mut v| {
                        v["timedOut"] = json!(true);
                        v
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
        "list_drawings" => exec(b, "document.list", a),
        "switch_drawing" => exec(b, "document.switch", a),
        "close_drawing" => exec(b, "document.close", a),
        "close_all" => exec(b, "document.closeall", a),
        "undo" => {
            // The engine's own options pass through; a bare call undoes `count` (default 1).
            let mut params = a.clone();
            if a.get("mode").is_none_or(Value::is_null)
                && let Some(o) = params.as_object_mut()
            {
                o.entry("count").or_insert(json!(1));
            }
            exec(b, "undo", params)
        }
        "redo" if a.get("all") == Some(&json!(true)) => exec(b, "mredo", json!({"all": true})),
        "redo" => exec(b, "redo", json!({"count": a.get("count").cloned().unwrap_or(json!(1))})),
        "select" => exec(b, "select", a).and_then(|mut r| {
            // The reply names what is selected, not only how many.
            let d = b.call("drawing.inspect", json!({"entities": false}))?;
            r["handles"] = d["selection"].clone();
            Ok(r)
        }),
        "get_variable" => exec(b, "getvar", a),
        "set_variable" => exec(b, "setvar", a),
        // An evaluation error is the tool's error, with what was printed before it.
        "run_lisp" => exec(b, "lisp", a).and_then(|r| match r.get("error").and_then(Value::as_str) {
            Some(e) => Err(format!(
                "LISP error: {e}{}",
                r["output"].as_array().filter(|o| !o.is_empty()).map(|o| format!(" (output: {})", Value::Array(o.clone()))).unwrap_or_default()
            )),
            None => Ok(r),
        }),
        "plot" => exec(b, "exportpdf", a),
        "lv_devices" => exec(b, "lv.devices", a),
        "lv_sleeves" => exec(b, "lv.sleeves", a),
        "lv_bom" => exec(b, "lv.bom", a),
        "lv_connections" => exec(b, "lv.connections", a),
        "bim_job" => bim_job(b, &a),
        "validate" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("start") => "validate",
                Some("next") => "validate.next",
                Some("report") => "validate.report",
                Some("status") => "validate.status",
                Some("plant") => "validate.plant",
                Some(other) => {
                    return Err(format!("validate has no action `{}` — use start, next, report, status or plant", other.chars().take(30).collect::<String>()));
                }
                None => return Err("validate needs an action — start with {action: \"start\", params: {scope: \"building\"}}".into()),
            };
            exec(b, command, a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({})))
        }
        "guided_job" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("start") => "job.start",
                Some("next") => "job.next",
                Some("answer") => "job.answer",
                Some("status") => "job.status",
                Some("explain") => "job.explain",
                Some("rules") => "job.rules",
                Some("report") => "job.report",
                Some("worklist") => "job.worklist",
                Some("undo") => "job.undo",
                Some("set_mode") => "job.set_mode",
                Some("sheets_set") => "job.sheets.set",
                Some("questions") => "job.questions",
                Some("review") => "job.sheets.review",
                Some(other) => {
                    return Err(format!(
                        "guided_job has no action `{}` — use start, next, answer, questions, sheets_set, review, set_mode, status, explain, rules, report, worklist or undo",
                        other.chars().take(30).collect::<String>()
                    ));
                }
                None => return Err("guided_job needs an action — start with {action: \"start\", params: {pdfs: \"...\", goal: \"estimate\"}}".into()),
            };
            let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            let resumed = if command == "job.start" { None } else { resume_kept(b) };
            exec(b, command, params).map(|mut out| {
                if matches!(command, "job.start" | "job.next" | "job.answer" | "job.sheets.set" | "job.set_mode" | "job.undo") {
                    keep(b, &mut out);
                }
                if let (Some(r), Some(o)) = (resumed, out.as_object_mut()) {
                    o.insert("resumed".into(), json!({"name": r["name"], "folder": r["folder"]}));
                }
                out
            })
        }
        "site_takeoff" => exec(b, "site.takeoff", a),
        "finishes_takeoff" => exec(b, "finishes.takeoff", a),
        "framing" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("build") => "framing.build",
                Some("list") => "framing.list",
                Some("wall") => "framing.wall",
                Some("next_stud") => "framing.next_stud",
                Some("field_point") => "framing.field_point",
                Some("shop_drawing") => "framing.shop_drawing",
                Some("view") => "framing.view",
                Some(other) => {
                    return Err(format!(
                        "framing has no action `{}` — use build, list, wall, next_stud, field_point, shop_drawing or view",
                        other.chars().take(30).collect::<String>()
                    ));
                }
                None => return Err("framing needs an action — start with {action: \"build\", params: {dir: \"<folder of DXF sheets>\"}}".into()),
            };
            let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            exec(b, command, params)
        }
        "asbuilt" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("record") => "asbuilt.record",
                Some("import_markups") => "asbuilt.import_markups",
                Some("list") => "asbuilt.list",
                Some("set_status") => "asbuilt.set_status",
                Some("compare") => "asbuilt.compare",
                Some("export") => "asbuilt.export",
                Some(other) => {
                    return Err(format!(
                        "asbuilt has no action `{}` — use record, import_markups, list, set_status, compare or export",
                        other.chars().take(30).collect::<String>()
                    ));
                }
                None => return Err("asbuilt needs an action — start with {action: \"list\"} or {action: \"import_markups\", params: {pdf: \"<marked-up sheet PDF>\", model: \"<print set folder>\"}}".into()),
            };
            let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            exec(b, command, params)
        }
        "cover" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("init") => "cover.init",
                Some("status") => "cover.status",
                Some("check") => "cover.check",
                Some("uncheck") => "cover.uncheck",
                Some("sign") => "cover.sign",
                Some("ready") => "cover.ready",
                Some("wall") => "cover.wall",
                Some("photo") => "cover.photo",
                Some(other) => {
                    return Err(format!(
                        "cover has no action `{}` — use init, status, check, uncheck, sign, ready, wall or photo",
                        other.chars().take(30).collect::<String>()
                    ));
                }
                None => return Err("cover needs an action — start with {action: \"status\"} or {action: \"init\", params: {model: \"<print set folder>\"}}".into()),
            };
            let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            exec(b, command, params)
        }
        "element" => {
            let command = match a.get("action").and_then(Value::as_str) {
                None | Some("add") => "element.add",
                Some("edit") => "element.edit",
                Some("move") => "element.move",
                Some("delete") => "element.delete",
                Some("list") => "element.list",
                Some(other) => {
                    return Err(format!("element has no action `{}` — use add, edit, move, delete or list", other.chars().take(30).collect::<String>()));
                }
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            exec(b, command, params)
        }
        "mep" => {
            if a.get("action").and_then(Value::as_str) == Some("casework") {
                // The casework list pages by offset.
                let mut params = json!({});
                for k in ["place", "kind", "sheet", "limit"] {
                    if let Some(v) = a.get(k).filter(|v| !v.is_null()) {
                        params[k] = v.clone();
                    }
                }
                if let Some(c) = a.get("cursor").filter(|v| !v.is_null()) {
                    params["offset"] = c.clone();
                }
                exec(b, "casework.read", params)
            } else {
                let command = match a.get("action").and_then(Value::as_str) {
                    Some("edit") => "mep.edit",
                    Some("add") => "mep.add",
                    Some("move") => "mep.move",
                    Some("resize") => "mep.resize",
                    Some("delete") => "mep.delete",
                    Some("set") => "mep.set",
                    Some("edits") => "mep.edits",
                    _ => "mep.list",
                };
                let mut params = a.clone();
                if let Some(o) = params.as_object_mut() {
                    o.remove("action");
                }
                exec(b, command, params)
            }
        }
        "project" => {
            let command = match a.get("action").and_then(Value::as_str) {
                Some("create") => "project.create",
                Some("open") => "project.open",
                Some("close") => "project.close",
                Some("info") => "project.info",
                Some("list") => "project.list",
                Some("drawings") => "project.drawings",
                Some("duplicate") => "project.duplicate",
                Some("delete") => "project.delete",
                Some("company.list") => "project.company.list",
                Some("company.set") => "project.company.set",
                Some("company.remove") => "project.company.remove",
                Some("activate") => "project.activate",
                Some("shelve") => "project.shelve",
                Some("add") => "project.add",
                Some("remove") => "project.remove",
                Some("disk") => "project.disk",
                Some("shelve_project") => "project.shelve_project",
                Some("restore_project") => "project.restore_project",
                Some("import_manifest") => "project.import_manifest",
                Some("validate_manifest") => "project.validate_manifest",
                Some("standards.list") => "project.standards.list",
                Some("standards.set") => "project.standards.set",
                Some("standards.remove") => "project.standards.remove",
                Some("standards.import") => "project.standards.import",
                other => {
                    return Err(format!(
                        "project: unknown action {}; use create, open, close, info, list, drawings, activate, shelve, add, remove, disk, shelve_project, restore_project, duplicate, delete, company.list, company.set, company.remove, import_manifest, validate_manifest, standards.list, standards.set, standards.remove or standards.import",
                        other.map_or_else(|| "(none)".to_string(), |a| format!("`{a}`"))
                    ));
                }
            };
            let mut params = a.clone();
            if let Some(o) = params.as_object_mut() {
                o.remove("action");
            }
            exec(b, command, params)
        }
        "answer_close_prompt" => b.call("app.answerClose", a),
        "quit_app" => {
            // Refuse before quitting rather than lose work: the app's own quit discards.
            let save = a.get("save").and_then(Value::as_bool) == Some(true);
            let discard = a.get("discard").and_then(Value::as_bool) == Some(true);
            if !save && !discard {
                let open = b.call("engine.execute", json!({"command": "document.list", "params": {}}));
                let modified: Vec<String> = open
                    .ok()
                    .and_then(|v| v["drawings"].as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d["modified"] == json!(true))
                    .filter_map(|d| d["title"].as_str().map(str::to_string))
                    .collect();
                if !modified.is_empty() {
                    return Ok(err_text(&format!("unsaved changes in {}: pass save: true or discard: true", modified.join(", "))));
                }
            }
            b.call("app.quit", a)
        }
        "screenshot" => b.call("ui.screenshot", a),
        "ui_inspect" => b.call("ui.inspect", json!({})),
        "ui_click" => b.call("ui.pointer", a),
        "ui_elements" => b.call("ui.elements", a),
        "import_check" => exec(b, "import.check", a),
        "bim_from_pdf" => exec(b, "bim.from_pdf", a),
        "workflows" => return Ok(text(&cadaddy_engine::workflows::to_json())),
        "job_status" => {
            // Query the backend's command state: busy, running command, prompt.
            let st = b.call("cmdline.state", json!({}));
            match st {
                Ok(v) => {
                    let busy = v.get("busy").and_then(Value::as_bool).unwrap_or(false);
                    let running = v.get("running").cloned().unwrap_or(Value::Null);
                    return Ok(text(&json!({
                        "busy": busy,
                        "running": running,
                        "idle": !busy,
                        "hint": if busy { "wait_until_idle {} — blocks until done" } else { "ready for the next command" },
                    })));
                }
                Err(e) => return Ok(err_text(&e)),
            }
        }
        "render" => {
            return Ok(match b.call("ui.render", a) {
                Ok(v) => match v.get("pngBase64").and_then(Value::as_str) {
                    Some(data) => json!({"content": [{"type": "image", "data": data, "mimeType": "image/png"}]}),
                    None => text(&v),
                },
                Err(e) => err_text(&e),
            });
        }
        "callouts" => exec(b, "callouts.list", a),
        "arch_read" => exec(b, "arch.read", a),
        other => return Err(format!("unknown tool `{other}`")),
    };
    Ok(match r {
        Ok(v) => text(&v),
        Err(e) => err_text(&e),
    })
}
