# Tuxcriba

A cross-platform, distraction-free manuscript editor written in Rust.

The writing view is a continuous flow of prose — no pages, no layout controls, no
rulers. Themes, fonts, backups and the project library exist to serve writing,
not typesetting.

## Status

**Milestone M6 complete** — a **recent files library**, **focus mode** with
non-active-line dimming, and **packaging/docs/icon assets** for Windows, Linux
and macOS. The app also carries M5's in-app theme editor/font importing/General
settings, plus M4's binder, inspector, project search and Scrivenings.
Persistence is crash-safe. Tuxcriba is still in **pre-1.0 active development**.

It is usable for real drafting, and the storage format is designed to be safe
and forward-compatible. Because it is pre-1.0, expect rough edges and the
occasional breaking change while the core workflow settles.

## Decisions

- **Stack:** Rust, `iced` 0.14 (`cosmic-text`), `rfd` 0.15 native file dialogs
  (XDG portals on Linux, no GTK3 required), TOML config/themes
- **Platforms:** Windows, Linux (Wayland/X11), macOS
- **Paragraph indent:** literal first-line indent characters inserted
  automatically on `Enter` after a non-blank line; optional stripping in the
  plain-text twin
- **Smart punctuation:** full set (`--` → `—`, curly quotes, `…`, `«»`, etc.),
  toggleable and undoable as single edits
- **Structure:** Scrivener-style binder (chapters/scenes) with continuous
  "scrivenings" writing across scenes
- **Files:** every save writes both an authoritative `.tux` project and a clean,
  auto-generated `.txt` twin

## Workspace layout

| Crate | Responsibility |
|---|---|
| `tuxcriba-core` | Model, binder tree ops, search, scrivening composition/reconciliation, smart typography, errors, paths, `AppConfig`, atomic file writes |
| `tuxcriba-theme` | Theme schema, built-in themes, user theme registry |
| `tuxcriba-storage` | `.tux`/`.txt` codec, journaled saves, autosave, backups, recovery, recent files |
| `tuxcriba-ui` | Desktop editor window, binder, metadata inspector, search, scrivenings view (M4); theme editor, font pickers/import, general settings dialog (M5) |
| `tuxcriba-cli` | `tuxcriba` binary: launches the GUI by default, plus headless config/theme/project tools |

## Running the editor (GUI)

Run `tuxcriba` with **no subcommand** to launch the GUI (with a subcommand, the
same binary runs headless tools):

```sh
# Launch the editor — reopens the most recent manuscript, or creates
# <config dir>/Untitled.tux on first launch
cargo run -p tuxcriba-cli

# Open a specific .tux manuscript
cargo run -p tuxcriba-cli -- path/to/novel.tux

# Or build the standalone binary (`target/release/tuxcriba` / `tuxcriba.exe`)
cargo build --release -p tuxcriba-cli
```

The toolbar provides **New**, **Library**, **Open…**, **Save As…**,
**Save**, **Undo**, **Redo**, view toggles (**Scene** / **Scrivenings**), and
panel toggles (**Binder**, **Find**, **Info**, **Focus**, **Settings**). The
window title shows `Tuxcriba — {project title}`. The status bar shows word
count, character count, live save state, the active scene (or
`Scrivenings · <scene>` context), the active theme, and a Focus indicator when
focus mode is active. Open/New/Save As also record entries in the recent-files
list, and autosave flushes pending edits whenever you switch manuscripts.

| Action | Shortcut (Windows/Linux / macOS) |
|---|---|
| Undo (typing group, smart replacement, paste, etc.) | `Ctrl+Z` / `Cmd+Z` |
| Redo | `Ctrl+Y` or `Ctrl+Shift+Z` / `Cmd+Shift+Z` (or `Cmd+Y`) |
| Save now (`.tux` + `.txt`) | `Ctrl+S` / `Cmd+S` (works in prose and the Synopsis box; toolbar **Save** works anywhere) |
| Open `.tux` project | `Ctrl+O` / `Cmd+O` |
| New `.tux` project | `Ctrl+N` / `Cmd+N` |
| Open project search | `Ctrl+F` / `Cmd+F` (works in prose and metadata fields; not Shift+F) |
| Toggle focus mode | `Ctrl+Shift+F` / `Cmd+Shift+F` (or toolbar **Focus**) |
| Open recent files library | `Ctrl+L` / `Cmd+L` (or toolbar **Library**) |
| Next match (search box focused) | `Enter` |
| Next / previous match (anywhere while search is open) | `F3` / `Shift+F3` |
| Open settings & theme editor | `Ctrl+,` / `Cmd+,` (or toolbar **Settings**) |
| Close / step out | `Esc` closes Settings, then Library, then Find, then exits Focus mode |
| Library filter / selection | type to filter; `Up`/`Down` select; `Enter` opens selected; **Remove** forgets entry (file kept) |

Standard editing and motion keys (arrows, word/line jumps, selection, `Ctrl+A`,
`Ctrl+C`/`Ctrl+X`/`Ctrl+V`) use the native editor widget bindings. `Save As…` is
currently available from the toolbar button.

### Binder

The left **Binder** panel lists folders (chapters) with `▾`/`▸` disclosure
toggles and scenes indented beneath them in manuscript order.

- **+ Scene** and **+ Chapter** create a scene (`Scene N`) or folder
  (`Chapter N`, lowest unused number) relative to the anchor item (the selected
  binder node, or the active scene if none is selected):
  - Anchor is a **folder**: appended inside that folder, which is expanded.
  - Anchor is a **scene**: inserted immediately after it in its sibling list
    (inside the same chapter if the anchor scene is nested).
  - No valid anchor: appended at the root of the binder.
- **+ Scene** opens the new scene in **Scene** mode with the caret at the start
  and focuses the prose editor. **+ Chapter** selects the new folder and, when
  the inspector is open, focuses its **Title** field so you can rename it right
  away.
- Click a scene to open it in Scene mode (or move the caret to it in Scrivenings
  mode). Click a folder row to select it for metadata/scope operations.
- The binder action row (**`↑` `↓` `←` `→` `Del`**) acts on the selected node:
  - `↑` / `↓`: move among its current siblings.
  - `→` (Indent): nest at the end of the immediately preceding sibling folder
    (expanding it). Disabled as a no-op if first among siblings or preceded by
    a scene.
  - `←` (Outdent): move out of its parent folder to sit immediately after that
    folder in the grandparent (or root) list. No-op at root.
  - `Del`: opens an inline confirmation banner (`Delete '<title>'?` with
    **Delete** / **Cancel**) — nothing is removed until confirmed.
- Deleting a node removes its whole subtree. Deletion is guarded by **two full
  journaled saves**: a `"before-delete"` save (if this fails, deletion is
  cancelled and the notice explains why) and an `"after-delete"` save, so
  verified backups exist both before and after the change. If no scenes would
  remain, a fresh `"Scene 1"` is created automatically so a project is never
  scene-less.

### Scene metadata (inspector)

The right **Info** panel shows metadata for the selected node (falling back to
the active scene, or first scene):

- For a **scene**: **Title**, **Synopsis** (multi-line notes box), **Status**
  (free text, e.g. `Draft`), **Label** (optional free text, e.g. `POV` or a color
  tag name), and the scene's word count.
- For a **folder**: **Title**, scene count in its subtree, **Expand/Collapse
  folder**, and **View in Scrivenings** (opens that folder's scenes in
  Scrivenings mode).

Metadata fields never modify prose text or touch the prose editor's cursor or
undo history. They sync into the project model immediately and flow through the
same debounced autosave, manual save (toolbar **Save**, or `Ctrl+S` while prose
or the Synopsis box is focused), and close-time flush as prose.

### Search

- **`Ctrl+F` / `Cmd+F`** (or toolbar **Find**) opens the search bar and focuses
  its input. `Ctrl+F` works even while typing in prose, synopsis, or metadata
  inputs. Pressing `Ctrl+F` again is safe (does not reset your query or place).
- Typing in **Search manuscript…** searches every scene in the project (search
  runs across the whole manuscript even when a chapter scrivenings scope is
  active) and immediately selects the first match in prose.
- **`Enter`** (in the search box) or **Next** advances to the next match and
  wraps around; **Prev** goes back. **`F3`** / **`Shift+F3`** step next/previous
  anywhere while search is open (including when prose has focus), without ever
  inserting a newline into prose. `Enter` is never handled globally, so pressing
  it in prose still inserts a paragraph break as usual.
- **`Aa`** toggles case sensitivity and re-runs the search.
- **All matches are highlighted** in prose; the **current match** uses a bold,
  high-contrast highlight color that keeps WCAG AA (≥ 4.5:1) contrast against
  the theme's editor background on both light and dark themes.
- Below the bar, a clickable **results list** (up to 200 rows shown) displays
  `Title — snippet` for each hit; clicking a row jumps straight to that match.
  The bar shows `k of n` progress (or `No matches`).
- Jumping to a match expands collapsed ancestor folders, selects the match in
  the editor, and — in Scrivenings mode — selects the exact span within the
  composed text (temporarily widening scope to `Manuscript` if the hit's scene
  is outside the current folder scope).
- **`Esc`** (works even when another widget captured the key), the **`×`**
  button, or **Find** closes search and returns focus to prose, keeping the
  query and last match position for next time. Closing search removes match
  highlights.

### Scrivenings (continuous multi-scene view)

Toggle **Scrivenings** in the toolbar to edit multiple scenes in one continuous
prose buffer separated by a fixed scene-break marker (`\n\n***\n\n`). Toggle
**Scene** to return to editing just the active scene.

- **Scopes:** the scope bar above the editor offers **Manuscript** (all scenes
  in binder order) plus one button per non-empty folder/chapter. You can also
  open a specific chapter's scope directly from its inspector via **View in
  Scrivenings**.
- **Protected `***` separators:** edits are reconciled against scene spans. Any
  edit wholly inside one scene (typing, smart punctuation, paste, `Enter` with
  first-line indent — even right at a scene's end — and undo/redo) updates only
  that scene's body. Any edit that modifies a `***` separator or spans across a
  scene break is **rejected and rolled back automatically**, leaving text,
  cursor, and undo/redo stacks untouched, and shows:
  `Scene separators are protected — click inside a scene to edit it`.
  The notice clears as soon as you make a clean edit inside a scene.
- **Clicking a scene** in the binder while in Scrivenings mode keeps you in
  Scrivenings and moves the caret to that scene; the status bar context shows
  `Scrivenings · <scene title>` for the scene containing the caret.
- Switching modes or scopes syncs pending edits into the project before
  rebuilding the view; word/character counts and open search results stay
  current.

### Theme editor, fonts and settings

Open **Settings** from the toolbar or with `Ctrl+,` (`Cmd+,` on macOS). It opens
as a modal dialog over the editor with a live preview: color, font, size and
indent changes update the writing view immediately while the dialog stays open,
without touching your manuscript's text, cursor or undo history. While the
dialog is open, background manuscript/search editing shortcuts are suspended so
typing only affects settings fields. Press `Esc` or **Close (Esc)** to close
settings (if Find was open behind it, `Esc` closes settings first and a second
`Esc` closes Find).

- **Theme tab**
  - Pick any built-in theme (**Ink**, **Paper**, **Sepia**, **Solarized Light**,
    **Solarized Dark**, **High Contrast**) or user theme in the left list — it
    previews immediately and is remembered in `config.toml`.
  - Rename in the **Name** box (shown with `*` in the list while unsaved edits
    exist), switch **Dark**/**Light** mode, and edit **Colors** (all 17 theme
    colors as hex `#RRGGBB`/`#RRGGBBAA`, with live preview on complete values and
    `#RGB` shorthand normalized on `Enter`, plus a live WCAG contrast ratio for
    prose text on the editor background) or **Layout** (prose/UI font size, line
    height, column width, padding, corner radius, literal first-line indent with
    `Tab` / `2 spaces` / `4 spaces` / `None` presets, and status-bar visibility),
    plus **Start this theme with focus mode enabled** and **Focus mode non-active
    line opacity** (0% = fully dimmed, 100% = no dimming).
  - **Save** writes `<config dir>/themes/<Name>.toml` and makes it the active
    theme. Bundled theme files are never modified — saving under a built-in
    name (like `Paper`) creates a user override in `<config dir>/themes/`.
  - **Save a copy** always creates a new non-overwriting copy (`Name Copy`,
    `Name Copy 2`, …). **Revert** reloads the saved version of the active theme,
    discarding unsaved previews. **Delete** removes a user theme's TOML (pure
    built-ins cannot be deleted; deleting a built-in's user override restores
    the built-in, and deleting a custom theme falls back to Ink).
  - Note on honest labels: the `caret` color is stored in theme TOML, but `iced`
    currently draws the text caret using the theme's **Text** color.
- **Fonts tab**
  - Choose whether picks apply to the **Prose font** or **UI font**, type a
    family directly, use the generic **serif** / **sans-serif** / **monospace**
    buttons, or filter the family list (generic families, then custom `fonts/`
    families, then installed system families, deduplicated).
  - **Import font file…** opens a native file dialog (`.ttf`, `.otf`, `.ttc`,
    `.otc`), validates the font *before* copying anything into
    `<config dir>/fonts/`, and loads it into the running editor immediately.
    Identical bytes reuse the existing file; same-name different-byte files get
    a `-2` suffix; invalid files never write anything into `fonts/`.
  - **Reload fonts** rescans `<config dir>/fonts/` and loads any newly dropped
    font files into the running editor (startup also loads all font files in
    `fonts/`).
  - Font changes preview live on the theme draft; click **Save** on the Theme
    tab to persist `font_family` / `ui_font_family` into the theme TOML.
- **General tab**
  - **Autosave interval** (1–3600 s), **backups kept per project** (1–10000) and
    **recent files list limit** (1–5000) validate on every keystroke; valid
    values save to `config.toml` immediately (changing the autosave interval or
    backup retention flushes and restarts the autosave worker; lowering the
    recent limit trims `recent.json`). Invalid input shows a hint and leaves
    `config.toml` untouched.
  - **Strip first-line indent** sets the default (`strip_indent_in_plain_text`
    in `config.toml`) applied to **newly created or imported** projects. Each
    project's own `.txt` twin is still governed by that project's saved
    `settings.plain_text.strip_indent` setting.
  - **Smart typography** checkboxes (smart quotes, smart dashes, smart ellipsis,
    smart guillemets, smart symbols/arrows) and **Quote style** (**Curly “…”** or
    **Spanish «…»**) apply immediately to subsequent typing and persist in
    `config.toml` under `[writing]`.
  - **Start in focus mode by default** persists `focus_mode_by_default` in
    `config.toml` immediately. A theme with `[ui] focus_mode = true` also starts
    the session in focus mode.

### Focus mode

Focus mode is a writing-session toggle (toolbar **Focus** or `Ctrl+Shift+F` /
`Cmd+Shift+F`). It hides the Binder and Info panels while active and keeps the
current prose, cursor, selection and undo history intact. The active caret line
(or selection lines) stays at full contrast; non-active lines are dimmed using
the active theme's `ui.focus_dim` opacity (`0.0` = invisible, `1.0` = same as
normal text). Press `Esc` to exit focus mode when no Settings/Library/Find
surface is open; opening Binder/Info while focused exits focus mode and restores
that panel.

### Recent files library

The Library modal (`Ctrl+L` / `Cmd+L` or toolbar **Library**) lists manuscripts
recorded in `recent.json` (title, path, word count, last-opened UTC). You can
filter by title/path, move with `Up`/`Down`, open with `Enter` or click a row,
or use **Open .tux…** / **New…** from inside the modal. Missing files are
labeled clearly and never recreated; **Remove** only forgets the list entry and
never deletes `.tux`/`.txt` files. Opening another manuscript from the library
flushes pending edits from the current manuscript before switching.

You can still edit TOML files directly if you prefer:

- Active theme: set `theme = "Sepia"` (or `"Paper"`, `"Ink"`, `"Solarized Light"`,
  `"Solarized Dark"`, `"High Contrast"`, or your own theme name) in
  `<config dir>/config.toml`.
- Custom themes and overrides: drop or export a TOML file into
  `<config dir>/themes/` (see below).
- Custom fonts: drop `.ttf`, `.otf`, `.ttc` or `.otc` files into
  `<config dir>/fonts/`; they are loaded on startup (or via **Reload fonts**).
  Set `typography.font_family` (and optionally `ui_font_family`) in your theme
  TOML to the font's family name.

## Packaging

Release/package scripts live under `packaging/` and produce artifacts in `dist/`
(git-ignored). Packaging is unsigned; OS smart-screen/gatekeeper warnings are
expected until releases are signed.

### Windows (portable zip)

```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\build-portable.ps1
```

Output: `dist/tuxcriba-<version>-windows-x86_64/` and
`dist/tuxcriba-<version>-windows-x86_64.zip` (+ `.sha256`). The script stages
`tuxcriba.exe`, `README.md`, and icon assets. Pass `-SkipBuild` to repackage an
existing `target\release\tuxcriba.exe`.

### Linux (portable tarball)

```sh
./packaging/linux/build-tarball.sh
```

Output: `dist/tuxcriba-<version>-linux-<arch>.tar.gz` (+ `.sha256`) containing
the binary, desktop entry, MIME XML, and hicolor icons. For a native `.deb` on
Linux, install `cargo-deb` and run `cargo deb -p tuxcriba-cli` (metadata is in
`crates/tuxcriba-cli/Cargo.toml`).

### macOS (`.app` + zip)

```sh
./packaging/macos/build-app.sh
# or: ./packaging/macos/build-app.sh aarch64-apple-darwin
```

Output: `dist/Tuxcriba.app` and `dist/Tuxcriba-macos-<arch>.zip` (+ `.sha256`).
The bundle includes `assets/icon.icns` and declares the `.tux` document type
(`io.github.ycerafi.tuxcriba.manuscript`).

GitHub Actions workflow: `.github/workflows/release.yml` builds on tags (`v*`)
and manual dispatch, uploads artifacts, and publishes release assets on tag
builds.

## Running the headless tools (CLI)

Passing any subcommand skips the GUI entirely:

```sh
cargo test --workspace
cargo run -p tuxcriba-cli -- paths
cargo run -p tuxcriba-cli -- init
cargo run -p tuxcriba-cli -- config
cargo run -p tuxcriba-cli -- themes list
cargo run -p tuxcriba-cli -- themes export Sepia
cargo run -p tuxcriba-cli -- new ./novel --title "The Lighthouse"
cargo run -p tuxcriba-cli -- verify ./novel.tux
cargo run -p tuxcriba-cli -- export ./novel.tux --strip-indent
cargo run -p tuxcriba-cli -- import ./draft.txt
cargo run -p tuxcriba-cli -- status ./novel.tux
cargo run -p tuxcriba-cli -- backups ./novel.tux
cargo run -p tuxcriba-cli -- backups ./novel.tux --restore <backup-id>
cargo run -p tuxcriba-cli -- repair ./novel.tux
```

Set `TUXCRIBA_CONFIG_DIR` (or pass `--config-dir`) to use an isolated directory
for both GUI and CLI runs:

- Windows: `%APPDATA%\tuxcriba`
- Linux: `~/.config/tuxcriba`
- macOS: `~/Library/Application Support/tuxcriba`

GUI startup also applies the window icon from `assets/icon.rgba` (generated from
`assets/icon.svg` by `packaging/icons/generate_icons.py`).

## Creating a theme

Drop a `.toml` file into `<config dir>/themes/`. Everything is optional and
inherits from the built-in defaults, so a minimal theme is short:

```toml
name = "My Paper"
description = "Warm cream with dark ink"
mode = "light"

[colors]
background = "#faf6ec"
editor_background = "#fffdf7"
text = "#2c2721"
accent = "#8c5a2b"

[typography]
font_family = "serif"
font_size = 19.0
line_height = 1.65
first_line_indent = "\t"
```

Set `theme = "My Paper"` in `<config dir>/config.toml` (or select it in
**Settings → Theme**) to use it. Use `tuxcriba themes export <name>` or the
theme editor's **Save** button to get a full starting copy of any built-in theme
(overriding a built-in name writes `<config dir>/themes/<Name>.toml`, never the
bundled file). Built-in themes: Ink, Paper, Sepia, Solarized Light, Solarized
Dark, High Contrast.

Writing rules live under `[writing]` in `config.toml` (dashes, quotes, quote
style `curly` or `spanish`, ellipsis, guillemets, symbols) and in **Settings →
General**. Literal first-line indent characters come from the theme's
`typography.first_line_indent` (editable in **Settings → Theme → Layout**).
Each `.txt` twin is written using that project's `settings.plain_text`
options (`strip_indent`, `include_folder_titles`, `scene_separator`); the
`strip_indent_in_plain_text` key in `config.toml` (and its checkbox in
**Settings → General**) sets the `strip_indent` default for newly created or
imported projects.

Focus-mode theme settings live under `[ui]` in a theme TOML:

```toml
[ui]
focus_mode = false   # true starts focus mode when this theme is loaded at startup
focus_dim = 0.45     # non-active line opacity in focus mode (0.0..1.0)
```

## Persistence

Each save writes an `InProgress` journal, atomically replaces `.tux` then `.txt`,
creates a verified backup pair (`.tux` + `.txt` under `backups/<project-id>/`),
and clears the journal. Backups retain the newest N (default 20) plus hourly and
daily checkpoints. `repair` (and automatic startup/open recovery) recovers from
the authoritative `.tux` first, then the newest intact backup, then the
plain-text twin; a damaged `.tux` is always quarantined before replacement.

`AutosaveHandle` debounces edits and saves only when dirty, at the interval in
`config.toml` (`autosave_seconds`, default 5 seconds). Prose edits are synced
into the shared project on every keystroke (per-scene reconciled in Scrivenings
mode) and binder/metadata edits update the shared project directly. Closing the
window (`X`, `Alt+F4`, close-request events) disables default immediate exit,
syncs the editor buffer and joins the autosave worker after a synchronous final
save before destroying the window.

Binder deletions additionally force a synchronous journaled save with a
verified backup pair **before** removing the node (`before-delete`) and another
after (`after-delete`), and refuse to delete if the pre-delete save fails.

## Roadmap

- **M3 (done)** — editor widget, auto-indent, smart punctuation, undo/redo,
  toolbar, status bar, autosave twins and crash-safe close flush
- **M4 (done)** — binder tree (chapters/folders + scenes, move/indent/outdent,
  confirmed delete with pre/post-delete backups), scene metadata (title,
  synopsis, status, label) in an inspector, project-wide search with protected
  `Enter` stepping and high-contrast match highlights, and multi-scene
  Scrivenings view with per-chapter/manuscript scopes and protected separators
- **M5 (done)** — in-app theme editor (live preview, 17 hex color controls with
  WCAG contrast readout, layout sliders and indent presets, user TOML
  overrides, non-overwriting Save a copy, Revert, safe Delete), font pickers for
  prose and UI fonts with filterable catalog, runtime custom font importing
  into `fonts/` and manual reload, and General settings for autosave/backups/
  recent limit, new-project plain-text indent default, and smart typography
- **M6 (done)** — recent files library, focus mode, packaging, icons and docs
