# CADaddy control protocol

Start the desktop app with `--control PORT` (or `CADADDY_CONTROL_PORT=PORT`). It listens on
`127.0.0.1:PORT` for JSON lines: one request per line, one reply per line. A port given with
`--control` wins over the variable; a bare `--control` keeps the variable's port.

```json
{"id": 1, "method": "cmdline.input", "params": {"text": "circle 0,0 5"}}
{"id": 1, "ok": true, "result": {"prompt": "Command:", "output": ["Command: CIRCLE"], ...}}
```

## The token

Unless the user turned it off (Options ▸ System ▸ Require a token for control connections), the app
makes a random token each time it starts and writes it, for each port it listens on, to
`control/<port>.token` in its settings folder (`CADADDY_CONFIG_DIR`, else
`~/Library/Application Support/CADaddy` on macOS, `%APPDATA%\CADaddy` on Windows,
`~/.config/cadaddy` on Linux), readable by the user only. A connection's first request must present
it, either as

```json
{"id": 0, "method": "auth", "params": {"token": "…"}}
{"id": 0, "ok": true, "result": {"authenticated": true}}
```

or as a top-level `"token"` on the first request. Anything else first is answered
`{"ok": false, "error": "unauthorized: …"}`, logged, and the connection closed. Until then request
lines are limited to 64 KiB. `cadaddy-cli mcp` reads the token itself (`CADADDY_CONTROL_TOKEN`
overrides the file). An app that needs no token answers `auth` with success too.

Errors come back as `{"id": …, "ok": false, "error": "message"}`. An unknown method's error points
to `control.methods`, which lists the methods the server answers.

A line that is not a JSON object with a string `method` (an HTTP request, text that isn't JSON,
bytes that aren't UTF-8) gets one error reply and the server closes the connection; nothing sent
after it runs. Blank lines are skipped.

The server bounds what a client can hold: 16 connections at once (more get an error line and are
closed), 256 MiB per request line (longer closes the connection), 64 queued requests (more are
answered `{"ok": false, "error": "busy: …", "state": "not-run"}`), 500 requests per second per
connection on average with bursts of 2000 (more are answered `"rate limited: …"`, `state: "not-run"`,
and the connection stays open), and 10 minutes idle or 30 seconds per blocked reply write before the
socket is closed. Refused connections are logged.

The server waits up to 60 s for the app to answer a request. After that it replies with a timeout, and
`state` tells whether sending the request again is safe:

- `{"id": …, "ok": false, "error": "timeout", "state": "not-run"}`: the app had not started the request.
  It is cancelled and will never run, so sending it again is safe.
- `{"id": …, "ok": false, "error": "timeout", "state": "may-have-run"}`: the app had already started it.
  It may still finish and change the drawing, and its late result is discarded. Inspect the drawing
  (`drawing.inspect`) before sending it again.

The table below describes top-level control-protocol methods: names for the request's `method`
field. `engine.commands` returns a separate command catalog, not a list of additional methods.

| Method | Params | What it does |
|---|---|---|
| `auth` | `{token}` | Present the control token (see above); first on a connection. |
| `cmdline.input` | `{text}` | Type a line at the command line exactly like a user. Starts commands by name/alias and answers prompts (points `x,y`, `@dx,dy`, `@d<a`, distances, keywords, empty = Enter). Spaces act as Enter except at text prompts. |
| `cmdline.script` | `{text}` | Run a multi-line script (like `.scr` files). |
| `cmdline.key` | `{key: "enter"\|"escape"}` | Press Enter or Escape. Replies like `cmdline.input`: the state, `output`, and `error` when Enter was refused. |
| `cmdline.state` | | Current prompt (text and bare message), keywords, default, accepted input kinds, `busy` (a drawing still opening), `closePrompt`, history tail. |
| `engine.execute` | `{command, params}` | Run any command with JSON parameters. Never opens a dialog. `command` is an alias of this method, with the same parameters and result. |
| `engine.executeMany` | `{commands: [{command, params}], stopOnError?}` | Run up to 10,000 commands in one request as one undo step; returns `{results, ran}` (a failed command's result is `{error}`). With `stopOnError` the first failure stops the batch and puts every drawing back as it was: `{results, ran, error: {index, command, message}, undone}`. MCP: `execute_many`. |
| `events.subscribe` | `{on?}` | Start recording events for `events.poll` (`on: false` stops and forgets them). Returns `{subscribed, seq}`. MCP: `watch_events`. |
| `events.poll` | `{since?}` | The events after `since`, oldest first, and `next` (the `since` for the next poll); at most 1,000 are kept (`dropped` counts the rest). Each has `seq` and `type`: `command.started` / `command.ended` / `command.run`, `drawing.changed` (`added`, `removed`, `changed` handles, `counts`; coalesced between polls), `selection.changed`, `prompt.changed`, `document.opened` / `closed` / `switched`, `dialog.opened`. |
| `engine.commands` | `{filter?}` | Every command (or those whose id, label or an alias contains `filter`): id, label, menu path, shortcut, aliases, params doc, enabled. |
| `drawing.inspect` | `{entities?, limit?}` | Drawing summary (counts, extents, layers, styles, blocks, layouts, selection, undo) and entities with handles and geometry. |
| `drawing.summary` | `{sections?, textOffset?, textLimit?, textContains?}` | What the drawing holds, capped and paged: units, extents per space, layouts, layers and blocks with object counts, every text with its position, title block attributes, xrefs/images/underlays found or missing, dimension styles in use. |
| `drawing.query` | `{type?, layer?, space?, window?, crossing?, text?, block?, limit?, offset?}` | Objects by type, layer (wildcards), space, region, text or block, as handles (paged). |
| `ui.inspect` | | UI state, canvas rect, view, cursor and snap, performance counters; `closePrompt`: the drawing a "Save changes?" prompt is asking about (null when none); `helpPage`: the command whose page the Command Reference (F1, HELP) shows, null when it is closed or on its list; and actual egui keyboard focus (`focus.id`, `focus.label`, `focus.role`). |
| `ui.elements` | `{label?, role?, focused?}` | Observed toolbar, tab, drafting and layer-palette controls from the latest UI frame, plus the labelled controls of dialogs and menus (from egui's accessibility tree, built from the first control request on: roles `button`, `checkbox`, `radio`, `combobox`, `textedit`, `value`, `menuitem`, `link`; a dialog's tabs are `button`s). Filters match exactly. Menu items are `menuitem`s. Each entry has its real egui `id`, label, role, rectangle `[x,y,width,height]`, enabled/visible/selected state and current focus; `visible` is false when the control is off screen or under an open menu, popup or window (a click at its centre would reach that instead). |
| `ui.menu.list` / `ui.menu.invoke` | `{command}` | The menu tree; invoke an item like a click (interactive). |
| `ui.pointer` | `{x, y, space?: "world"\|"screen", button?, action?: "click"\|"move"}` | Click in the drawing area (world coordinates by default). Right button = Enter. |
| `ui.click` / `ui.move` | `{x, y, button?, shift?, ctrl?}` | Real egui pointer events in screen points (reach every widget). |
| `ui.drag` | `{x, y, to: [x, y], path?: [[x, y], ...], button?, shift?, release?: bool}` | Real press, move and release (drag the command line's top edge, the ViewCube ring…). `path` moves through those points first (a freehand lasso); `release: false` keeps the button down. |
| `ui.release` | `{x, y, button?, shift?}` | Real button release: ends a `ui.drag` sent with `release: false`. |
| `ui.key` / `ui.text` | `{key, cmd?, shift?, alt?}` / `{text}` | Synthetic keyboard input. |
| `ui.ime` | `{preedit}` or `{commit}` | Synthetic input method events, as a Chinese, Japanese or Korean IME sends them: the composition so far (an empty `preedit` ends it), or the text it commits. Whatever has the keyboard (the command line, the MTEXT editor, a dialog's text box) receives them. |
| `ui.set` | UiState fields | Show/hide palettes, toolbars, command line, ViewCube…; `theme: "system"\|"light"\|"dark"` (also `engine.execute` with `ui.theme {theme}`); `ui.inspect` reports the theme shown (`theme`: light/dark). `animations: "system"\|"on"\|"off"` (also `ui.animations {animations}`) shows or hides animation effects (dialog and menu fades, smoothed scrolling), `system` following the operating system's setting; `ui.inspect` reports whether they show (`animations`: true/false). `saveFormat: "dxf"\|"dwg"` (also `ui.saveformat {format}`) is the format Save As suggests for new drawings; `saveVersion: "2000"`…`"2018"` (also `ui.saveversion {version}`) the version it saves them in (SAVEAS also takes `version` and `binary` directly). |
| `ui.resize` | `{width, height}` | Resize the window. |
| `ui.focus` | | Activate the native window. Does not assign focus to a widget. |
| `ui.screenshot` | `{path?}` | PNG of the window (needs a presented frame). |
| `ui.render` | `{path?, width?, height?, fit?}` | Headless render. `fit` (default true) frames the whole drawing; `false` uses the current view. Replies `{pngBase64, width, height, bytes, path?}`. |
| `ui.draw2d` | `{on?: bool}` | Where the 2D canvas spends its time. Replies `{on, adapter, renderer, regen, frame, memory}`: `regen` is the last regeneration (`objects` in the space, `considered` and `drawn` by the build, `buildMs` wall clock, `cpuMs` and `parts` — CPU time and objects per kind: curves, text, hatch, dimensions, blocks, other —, primitives and points, `meshMs`/`uploadMs` and the vertex counts and bytes sent to the GPU, `simplified`: `dotObjects` and `dotPrims` under a pixel drawn as `dots`, one per pixel cell, and `boxes`, small objects drawn as their box, `tiles` the area tiles the GPU data is cut into (0: drawn whole), `chunksRebuilt`/`chunksKept` the model-space chunks built again and kept at another zoom band out of view); `frame` is the last frame (`primsSent`, `gpuVertices` and `tilesDrawn` of the tiles in view — a tiled list's pieces, its dots and boxes counted as one each —, `primsInView` and `cullMs` to count them, `canvasMs`, `appMs`, `intervalMs` between frames, `uploadMs`); `memory` has `gpuBytes` and `rssMb`. `on` starts or stops counting (the `--debug` overlay counts while shown, and lists the same numbers); `on: true` rebuilds the list once so it is counted. |
| `app.open` / `app.save` / `app.quit` | `{path}` (open) · `{path?, force?, version?, binary?}` (save; `force: true` overwrites a file changed on disk; `version`/`binary` choose the DWG/DXF version and binary DXF of a save with a `path`) · `{save?, discard?}` (quit) | File operations. `app.quit {save: true}` saves every modified drawing first. |
| `app.closePrompt` | | The drawing an open "Save changes to …?" question is about (`{title}` or `{title: null}`). |
| `app.answerClose` | `{choice: save\|discard\|cancel}` | Answer that question as the user would. |
| `control.methods` | | Every method this server answers: `{method, params, description}`. Headless (`cadaddy-cli mcp`) lists only the methods it serves. |
| `ping` | `{version?}` | Replies `"pong"`. A cheap health check. With `version: true` an object: `version`, `pid`, `title` (the window title) and `agentPortHeldElsewhere`. |
| `control.cancel` | | Asks the running render to stop. Answered by the connection itself, ahead of the queue, so it works while a render holds the window. |

To run a command listed by `engine.commands`, put its id in `params.command` and its arguments
in the nested `params.params` object, using `engine.execute` as the top-level method. This
includes `open` and `document.bytes`, and the UI commands in the desktop app's catalog.
`drawing.inspect` is also an engine command, but has an explicit top-level method; a dotted
command id alone does not make it a protocol method.

For example, inspect the drawing and list commands directly, then open a drawing and get its
DXF bytes through `engine.execute` (one request per line):

```json
{"id":2,"method":"drawing.inspect","params":{}}
{"id":3,"method":"engine.commands","params":{}}
{"id":4,"method":"engine.execute","params":{"command":"open","params":{"path":"examples/apartment.dxf"}}}
{"id":5,"method":"engine.execute","params":{"command":"document.bytes","params":{}}}
```

The `open` example assumes the app was started from the repository root; otherwise use a path
to an existing drawing accessible to the app. `document.bytes` defaults to DXF and returns
base64-encoded bytes in the result's `data` field. The `command` alias can be used identically:

```json
{"id":6,"method":"command","params":{"command":"document.bytes","params":{}}}
```

Sending `open` or `document.bytes` as the top-level `method` returns an `unknown method` error:
the protocol dispatches methods explicitly and does not fall through to the command registry.
`app.open` is a top-level convenience method for opening a drawing with `{path}`.

The MCP server (`cadaddy-cli mcp --connect 127.0.0.1:PORT`) wraps this protocol; headless
(`cadaddy-cli mcp`) it serves the same methods from an in-process session.
MCP tool names are another interface: `execute` maps to `engine.execute`, `list_commands` to
`engine.commands`, and the MCP `open` tool to `app.open`. See [mcp.md](mcp.md).

`ui.key` queues real egui key events; its reply acknowledges the queue. Poll `ui.inspect` or
`ui.elements` for the resulting focus or state before sending the next action. Use Tab and
Shift-Tab to traverse controls and Enter/Space to activate them. The observed registry is not
the operating system's accessibility tree and does not establish physical input or screen-reader
acceptance. Unregistered controls still report their actual focus ID, with a null label/role.

The native host restores layout choices from `workspace.json` and saves changes atomically.
It stores palette/toolset visibility, selected toolset, collapsed groups, command-line history
height and related chrome choices. It does not store drawings, command buffers, dialogs or the
current Start tab. The default directory is `~/Library/Application Support/CADaddy` on macOS,
`%APPDATA%/CADaddy` on Windows, and `$XDG_CONFIG_HOME/cadaddy` or `~/.config/cadaddy` elsewhere.
Set `CADADDY_CONFIG_DIR` to a private directory for an isolated profile; an explicitly empty
value disables workspace reads and writes. An invalid, oversized or newer-version file is
reported and left untouched, with persistence disabled for that launch. Repair or move that
file before restarting to resume saving workspace choices.

## Panel docking

Tool Sets, Layers, and Properties can be regrouped, split, floated within the app window, closed, and reopened. The drawing canvas stays visible and cannot be closed or turned into a tab. The document/session view is protected. Layouts, active tabs, panel visibility, and floating rectangles are saved with the app's existing UI preferences. These operations do not edit document contents.

Panel IDs: `toolSets`, `layers`, `properties`, `externalReferences`. The protected center is `canvas`.

`ui.dock` accepts `operation`; basic per-panel operations also require `panel`. The advanced `resizeSplit` operation below uses a split `path` instead of a panel. Basic operations are `open`, `close`, `activate`, `float` (with finite positive `rect: [x, y, width, height]`), or `move` (with `target` and `zone: center|left|right|top|bottom`). Center groups with the target; side zones split beside it. `ui.dock.reset` restores the default arrangement: the drawing alone, every palette closed on the palette rail. Invalid moves return an error without changing the layout.

The palette rail (the strip of icon buttons at the window's left edge, the right in a right-to-left interface) uses two more operations. `toggle` is a rail button: a palette that shows closes; one that doesn't opens where it was last (beside the rail the first time) and every other palette that isn't pinned closes; one behind another tab comes to the front. `pin` (with `pinned: true|false`, or no `pinned` to flip it) keeps a palette docked when another opens. `open` (and the commands that open a palette, such as PROPERTIES) opens the rail's way too. The response's `docking.pinned` lists the pinned palettes; open, closed and pinned states are saved with the workspace.

The QuickCalc palette (`quickCalc`) is not part of the default arrangement: QUICKCALC (`ui.panel.quickcalc`, Cmd+8) opens it, floating the first time.

Invoke these UI commands through `engine.execute`, for example `{"command":"ui.dock","params":{"operation":"float","panel":"layers","rect":[100,100,320,440]}}`.

Advanced `ui.dock` operations use the same validated transaction as pointer gestures:
`moveFloating` updates `rect`, `resizeSplit` accepts a boolean child `path` and
`size` (`{"Ratio":0.5}`, `{"FixedFirst":280}`, or `{"FixedSecond":280}`),
`setStackOpen` takes `open`, and `resizeStack` takes a point `height` or null.
A center `move` can include `before` (panel ID or null to append) for tab order.
The equivalent `{"action": ...}` form accepts a serialized shared docking action;
this is also the form emitted by the renderer. Protected-canvas and app-specific panel
rules apply equally to both forms.

## Command-line replies

The app and the headless session reply with the same fields.

`cmdline.state`, `cmdline.key` and `cmdline.input` return the command-line state:

| Field | Value |
|---|---|
| `prompt` | The prompt text (`"Command:"` when idle). |
| `running` | The id of the running command, or `null`. |
| `keywords` | The current prompt's options. |
| `accept` | The kinds of input the current prompt accepts, or `null` when idle. |
| `buffer` | Text typed in the command line but not yet submitted (always `""` headless). |
| `history` | The last 20 history lines. |
| `historyExpanded` | Whether the history is expanded (always `false` headless). |

`cmdline.input` adds:

- `output`: the history lines the input added. This includes the error message when the line was refused.
- `error`: the error message, only when the line was refused (unknown command, invalid input…).

A refused line still replies `"ok": true`, because the text was typed. Check `error`.

`app.open` without a string `path` fails with `"missing path"` before any command runs.

## Long commands (jobs, builds, takeoffs)

Commands that can run for seconds to minutes (`engine.commands` lists them with `"long": true`: `job.start`, `job.next`, `job.answer`, `job.set_mode`, `model.build`, `bim.from_pdf`, `automation.takeoff`, `validate`…) never run on the window's thread. The window stays live and shows the command with the job's stage, progress and a Cancel. The drawings are read-only until it ends.

- `engine.execute` of a long command replies when the command ends, with its own answer. A run longer than the server's reply timeout (60 s) gets `"error": "timeout", "state": "may-have-run"`; the command keeps running. Follow it with `cmdline.state` or `job.status`.
- `cmdline.input` of a long command (as `job.start {...}`) replies at once; `busy` is `true` and `running` names it.
- While it runs, these answer: `ping`, `cmdline.state` (`busy: true`, `running`), `engine.execute` of `job.status` (`busy`, `running`, `elapsed_ms`, and for a job `current_stage`, `progress`, `line`), `control.cancel` and `cmdline.key` Escape (a job stops at its next sheet or stage), `control.methods`, `engine.commands`, `ui.inspect`, `ui.elements`, `ui.menu.list` and `ui.screenshot`.
- Every other request is refused: `"ok": false`, `"error": "busy: …"`, `"state": "not-run"`, and `busy` holds the same status as `job.status`. Send it again when `cmdline.state` says `busy: false`.

## Interface language

Select a language with `engine.execute` and the UI command `ui.language`:

```json
{"id":1,"method":"engine.execute","params":{"command":"ui.language","params":{"lang":"uk"}}}
```

Supported values are `auto`, `en`, `uk`, `pt-BR`, `de`, `es`, `cs`, `ru`, `fr`, `zh`, `it`, `ko`, `sv` and `ar`.
Chinese needs an installed CJK font, Arabic an installed Arabic font; Korean needs a font covering the Korean interface from the
optional craft-fonts input or the operating system. Without a suitable font, the saved choice is
retained and the result's `shown` is `en`. `ui.set` also accepts
`{"interfaceLanguage":"uk"}`; `ui.inspect` reports the saved choice in its UI state.
Invalid choices leave the current language unchanged. Menus, command labels and prompt text
returned by the control channel retain their English source text. See [localization.md](localization.md).
