# Asset attribution

Every non-code asset in this repository (images, icons, fonts, example drawings, presets) is listed
here with its author, source and licence. `cargo xtask assets` (part of `cargo xtask ci`) fails if
an asset file is missing from this table.

**Policy (mandatory):** CADCraft contains **no Autodesk, Adobe or Avid iconography, images,
artwork, fonts, hatch patterns, linetypes, templates or presets.** Every asset is original work by
CADCraft contributors or third-party material under an open licence (OSI open source, public domain
/ CC0, or Creative Commons that allows redistribution). Screenshots of Autodesk software are never
committed. Font files are not added here: shared fonts live in
[storytold/craft-fonts](https://github.com/storytold/craft-fonts), an optional build input. Spelling dictionaries beyond American English live in the optional
[spell-dicts](https://github.com/AICodeForgedev/spell-dicts) download, listed in the table below.

Generated-in-code assets are original and have no file to list:
- the UI icon set (`crates/ui-egui/src/icons.rs`);
- the "CADCraft Stroke" single-stroke drafting font (`crates/fonts/src/stroke.rs`);
- the standard linetype and hatch-pattern libraries (`crates/doc/src/library.rs`; industry-common
  names, our own dash/spacing values);
- the colour index palette, generated from its structure (`crates/color/src/lib.rs`);
- the sample drawings (`crates/engine/src/sample.rs`);
- the 3D furniture and fixture library (`crates/doc/src/library/models3d.rs`; built in code from
  boxes, prisms and cylinders at common real sizes, no outside models).

| Asset | Author | Source | Licence | Notes |
|---|---|---|---|---|
| `spell-dicts` (optional download, nothing in this repository) | the dictionaries' authors (SCOWL: Kevin Atkinson; Spanish: Santiago Bosio et al.; French: Olivier R. / Grammalecte; German: Björn Jacke; Portuguese: Univ. do Minho and R. S. Moura) | the spell-dicts download repo (https://github.com/AICodeForgedev/spell-dicts), one row per list in its README | SCOWL notice (ens, enz); MPL-1.1 (es, pt); MPL-2.0 (fr, ptb); GPL-2.0 or GPL-3.0 (de) | Word lists for `docs/spelling.md`; a separate download, like craft-fonts, never committed here |
| `assets/public-cost-data/` | CADaddy contributors (2026-10) | seed placeholders written for CADaddy to give the public MEP cost pack its shape (every row's source says "seed placeholder — not from …"; status `seed`), and `baseline/` generated from them by `cargo xtask fetch-pubcost` | LicenseRef-MITNC-1.0 | Public cost pack; rows are replaced by fetched public data, each then citing its own source, licence and fetch date. No electrical labor. |
| `assets/costbook/pricebook.csv`, `assets/costbook/pricebook_map.csv` | CADaddy contributors (2026-11-02) | prices read from public distributor and retail web pages (each row names its vendor, page URL and the date it was read); the map is CADaddy's own | LicenseRef-MITNC-1.0 | Material price book: public list/web prices, facts with their sources; updated by `pricebook.import` / `pricebook.set` on each machine. |
| `assets/costbook/starter.csv` | CADaddy contributors (2026-10-26, rows added through 2026-11-18) | written for CADaddy: generic placeholder material prices and labor hours per unit, not quotes (every row's source reads "starter — replace with your own"); the electrical pieces and sizes are named from CADaddy's own rules data (`crates/engine/src/cmd/mepatoms.json`, `verules.json`, the router's fill-table sizes); five rows (aluminum XHHW-2 #4 and #2/0, aluminum SER, 12/2 NM-B twice) take their material price from the public web quotes in `assets/costbook/pricebook.csv`, which names each vendor, page URL and date; the liquidtight (LFMC) rows (added 2026-11-18) are the FMC rows of the same size scaled by the liquidtight-to-flex ratio of public web quotes from one distributor (Elliott Electric, elliottelectric.com, 2026-11-18): about 1.05 for the conduit (steel liquidtight 1/2 in coil about $1.28/ft against steel flex about $1.21/ft) and 3 for the fittings (die-cast liquidtight connector about $4.1-5.0 against a die-cast flex squeeze connector about $1.4-1.5), labor hours as the FMC rows | LicenseRef-MITNC-1.0 | Starter cost book: the fallback that prices an estimate when no company cost table or price-book row matches, so it is never $0; no private quotes or job data; replaced by a company's own costs. |
| `assets/costbook/labor_book.csv` | CADaddy contributors (2026-11-11) | written for CADaddy: placeholder labor hours per unit by trade practice, each family row with its basis | LicenseRef-MITNC-1.0 | Labor book: the hours every estimate route gives a takeoff line no company table covers; marked as placeholders to be replaced by a company's own labor units. |
| `assets/app-icon/cadaddy-icon.svg` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark from a concept sketch made with Grok Imagine, redrawn by hand) | MIT OR Apache-2.0 | Icon source |
| `assets/app-icon/cadaddy-icon-small.svg` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark from a concept sketch made with Grok Imagine, redrawn by hand) | MIT OR Apache-2.0 | Icon source, 32 px and below |
| `assets/app-icon/cadaddy-icon-macos.svg` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark from a concept sketch made with Grok Imagine, redrawn by hand) | MIT OR Apache-2.0 | Icon source, macOS grid |
| `assets/app-icon/hicolor/128x128/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/16x16/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/24x24/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/256x256/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/32x32/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/48x48/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/512x512/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/hicolor/64x64/apps/dev.aicodeforge.cadaddy.png` | CADaddy contributors (hexagon icon, 2026-10-17) | rendered from `assets/app-icon/cadaddy-icon*.svg` (packaging/icons.sh) | MIT OR Apache-2.0 | Linux hicolor icon |
| `assets/app-icon/cadaddy.icns` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (packaging/icons.sh) | MIT OR Apache-2.0 | macOS icon |
| `assets/app-icon/cadaddy.ico` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (packaging/icons.sh) | MIT OR Apache-2.0 | Windows icon |
| `assets/app-icon/cadaddy-64.png` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (packaging/icons.sh) | MIT OR Apache-2.0 | |
| `assets/app-icon/cadaddy-256.png` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (packaging/icons.sh) | MIT OR Apache-2.0 | |
| `assets/app-icon/cadaddy-1024.png` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (packaging/icons.sh) | MIT OR Apache-2.0 | |
| `assets/app-icon/cadaddy-macos-512.png` | CADaddy contributors (hexagon icon, 2026-10-17) | generated (macOS margin variant) | MIT OR Apache-2.0 | |
| `assets/spell/en_US.txt` | Kevin Atkinson (English Speller Database / SCOWL), from public-domain 12dicts and ENABLE2K word lists (Alan Beale and others) | generated at https://app.aspell.net/create (size 60, US spelling, variant level 1, roman numerals, diacritics stripped), 2026-10-18; ESDB revision 1e5b7d3 | ESDB/SCOWL licence (permissive: use, copy, modify, distribute and sell, with the copyright and permission notice kept, which is the file's header) | English word list for SPELL |
| `packaging/macos/dmg/background.svg` | @XusBadia | original work for this repository (2026-10-08; CADaddy title and icon layout 2026-10-17), "CADaddy macOS DMG window background"; derived from the CADCraft app icon (`assets/app-icon/`, referenced via `<image>`, not copied); text is outlined Inter / JetBrains Mono glyph paths (OFL fonts the project already uses); no third-party material modified | MIT OR Apache-2.0 (same as the code: `LICENSE-MIT`, `LICENSE-APACHE`) | Finder window background of the macOS DMG; `packaging/macos/dmg/generate.py` renders it to `background.tiff` (see `packaging/macos/dmg/README.md`) |
| `packaging/macos/dmg/background.tiff` | @XusBadia | Rendered from `packaging/macos/dmg/background.svg` by `packaging/macos/dmg/generate.py` | MIT OR Apache-2.0 (same as the code: `LICENSE-MIT`, `LICENSE-APACHE`) | 1x + 2x HiDPI TIFF for the macOS DMG window; includes the app icon (see its row) and LittleCMS's built-in sRGB profile ("No copyright, use freely") |
| `examples/apartment.dxf` | CADCraft contributors | sample drawing made with cadcraft-cli commands | MIT OR Apache-2.0 | Original |
| `examples/plugins/hello-plugin/` | CADaddy contributors (2026-10) | example WASM plug-in written for CADaddy; `prebuilt/hello_plugin.wasm` is compiled from this folder's `src/lib.rs` (no dependencies) | LicenseRef-MITNC-1.0 | Original |
| `examples/rhai/` | CADaddy contributors (2026-10) | example Rhai scripts written for CADaddy's scripting engine | LicenseRef-MITNC-1.0 | Original |
| `crates/io/src/cdy/v1_sample.cdy` | CADaddy contributors | test drawing (three objects) written by the first .cdy writer from test code (`write_v1_sample`) | LicenseRef-MITNC-1.0 | Original |
| `crates/dwg/tests/regress/ac18-section-size.dwg` | CADaddy contributors | fuzzer mutation of a DWG CADaddy wrote from its own every-object test drawing (`cargo xtask fuzz dwg`); a regression input | LicenseRef-MITNC-1.0 | Original |
| `crates/engine/src/cmd/symlib.json` | CADaddy contributors (2026-11) | original drawings of the common electrical plan symbols (receptacles, floor box, data outlet, junction box, smoke detector, thermostat, switch letters) as strokes in paper inches, drawn from trade drafting practice; no vendor or Autodesk symbol art | LicenseRef-MITNC-1.0 | Shared symbol library |
| `assets/materials/library.json` | CADaddy contributors | original material recipes (colours, patterns, sizes); CADaddy generates their textures in code (`crates/render/src/materials.rs`), no images | CC0-1.0 | Material library |
| `docs/brand/cadaddy-logo-dark.png` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark from a concept sketch made with Grok Imagine, redrawn by hand) plus the CADaddy wordmark set in Inter Bold (Rasmus Andersson, SIL OFL 1.1) and converted to outlines | MIT OR Apache-2.0 | README logo, dark theme |
| `docs/brand/cadaddy-logo-light.png` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark from a concept sketch made with Grok Imagine, redrawn by hand) plus the CADaddy wordmark set in Inter Bold (Rasmus Andersson, SIL OFL 1.1) and converted to outlines | MIT OR Apache-2.0 | README logo, light theme |
| `docs/brand/cadaddy-mark.svg` | CADaddy contributors (2026-10-17) | original vector drawing (hexagon mark, source for the logo) | MIT OR Apache-2.0 | Vector source |
| `docs/images/ui-apartment.png` | CADCraft contributors | screenshot of CADCraft itself (examples/apartment.dxf) | MIT OR Apache-2.0 | Original; no Autodesk UI |
| `docs/images/ui-layout.png` | CADCraft contributors | screenshot of CADCraft itself (a layout of examples/apartment.dxf) | MIT OR Apache-2.0 | Original; no Autodesk UI |
| `docs/images/ui-bracket.png` | CADCraft contributors | screenshot of CADCraft itself (sample drawing generated in code) | MIT OR Apache-2.0 | Original; no Autodesk UI |

## Interface translations

| Asset | Author | Source | Licence | Notes |
|---|---|---|---|---|
| `crates/ui-egui/src/i18n/uk.tsv` | @dmatviichuk | Original Ukrainian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/de.tsv` | the CADCraft contributors | Original German translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/es.tsv` | @PedroGuille | Original Spanish translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/pt_br.tsv` | @WladmirJunior | Original Brazilian Portuguese translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/cs.tsv` | @Losminek (AI-assisted) | Original Czech translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/ru.tsv` | @pechnikov2026-star | Original Russian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/fr.tsv` | @pechnikov2026-star | Original French translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/zh.tsv` | @mayloglog | Original Simplified Chinese translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/sv.tsv` | Erik Holmbom (@holmbom) with Claude Code (AI-assisted) | Original Swedish translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; terminology and the running app reviewed by a native speaker |
| `crates/ui-egui/src/i18n/it.tsv` | Emanuele Bottelli (AI-assisted); terminology corrections: Andrea Brandi (@starise) with OpenAI Codex (AI-assisted) | Original Italian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; targeted Chamfer terminology review by a native speaker |
| `crates/ui-egui/src/i18n/ko.tsv` | @huk082 (AI-assisted) | Original Korean translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; no font assets added |
| `crates/ui-egui/src/i18n/ja.tsv` | AICodeForge (AI-assisted) | Original Japanese translations of the English interface strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; no font assets added |
| `crates/ui-egui/src/i18n/ar.tsv` | @hasan-sdaif | Original Arabic translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/el.tsv` | @Camthalion77 with ChatGPT (AI-assisted) | Original Greek translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; independent native proofreading pending |
| `crates/ui-egui/tests/designcenter/` | CADaddy contributors | hand-written two-line DXF files (`0`/`EOF`) with made-up names, the folder DesignCenter shows in `ui_shots.rs` | MIT OR Apache-2.0 | Original; test fixture |
| `crates/ui-egui/tests/golden/` | CADaddy contributors (generated) | renders of CADaddy's own interface by `crates/ui-egui/tests/ui_shots.rs` (half size, grey) | MIT OR Apache-2.0 | UI screenshot regression goldens; our own renders only, never screenshots of other software |
| `crates/engine/tests/golden/bimlook/` | CADaddy contributors (generated) | renders of a made-up building by CADaddy's own BIM view, `crates/engine/tests/bimlook.rs` | MIT OR Apache-2.0 | BIM view regression goldens; our own renders only, never images of other software |
