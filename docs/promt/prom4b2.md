# Wave 4B-2 — Strict 1:1 ytm-rs Sidebar, Zero-Overlap Preset Grid, Exact 8 Layout-Distinct Classic Presets (+ Spicy) & Remove ThemeRipple

## Scope & Branch

- **Repo / Worktree**: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Branch**: Continue directly on `feat/wave4a-preset-engine-fonts` (do NOT create a new worktree, do NOT merge to `main` yet).
- **Progress Tracking**: Update `docs/progress/progress_prom4b2.md` in place. **NEVER** create extra progress/handoff files inside `docs/promt/`.
- **Execution Strategy**:
  - Read the actual current code in `src/ui/settings_view.rs`, `src/ui/shell.rs`, `src/ui/player_bar.rs`, `src/ui/preset.rs`, and `src/ui/overlays.rs` BEFORE editing so root causes are fixed cleanly in one pass.
  - Use batched MCP tools (`agy-fast`) for multi-file search, outline, and edits.
- **STRICT SCOPE**: UI presets, sidebar, player bar, settings preset grid, and Now Playing cover controls ONLY. Do NOT touch Core Audio (`cpal`, `symphonia`, `AutoMix`), SoundCloud API networking, or SQLite schema. Keep `target/` warm (never run `cargo clean`).

---

## Requirements

### 1. Delete `ThemeRipple` Completely (`src/ui/shell.rs`, `src/ui/settings_view.rs`, `src/app.rs`)
- Remove the `ThemeRipple` struct, state fields, click-origin capture, overlay painting, and its unit test completely (no leftover dead code or ripple circle on theme switch).

### 2. Fix Sidebar to Match `ytm-rs` 1:1 (`src/ui/shell.rs`)
- **Geometry & Spacing**:
  - Replace oversized full-pill (`999px`) nav buttons with `ytm-rs` rounded rectangles: default **`nav_radius = 10.0 px`** (`6.0 px` on `Apple Music Refine` & `Better-YTM`, `4.0 px` on `Fluent`).
  - Tighten nav item height to **`40.0 px`** and vertical spacing between items to **`3.0 px`**.
  - Soften active pill fill in `NavStyle::Pill` to subtle **`white(0.09)`** in Dark mode (`black(0.07)` in Light) — never bright opaque gray.
- **Bottom `Cài đặt` Item**:
  - **Remove the horizontal divider line** above `Cài đặt`.
  - Add bottom clearance equal to the floating Player Bar height + margin (`theme.page_bottom_spacer()`) when `player_bar_floating == true` so `Cài đặt` is never overlapped or clipped by the floating Player Bar.
- **All 3 `NavStyle` Modes**:
  - `NavStyle::Pill`: subtle `white(0.09)` rounded rect (`nav_radius`).
  - `NavStyle::Inverse` (used by `Better-YTM`): solid primary ink fill (`Color32::WHITE` in Dark / `Color32::BLACK` in Light) with inverted text & icon (`Color32::BLACK` in Dark / `Color32::WHITE` in Light), `nav_radius = 6.0`.
  - `NavStyle::LeftBar` (used by `Fluent`): subtle hover/active fill + crisp `3px` vertical accent bar on the left edge, `nav_radius = 4.0`.

### 3. Permanent Root-Cause Fix for Preset Card Grid Overlap (`src/ui/settings_view.rs`)
- Inspect why cards still overlapped in Wave 4B before editing.
- Render the 8 preset cards using deterministic row chunks (`presets.chunks(cols)`) with `gap = 16.0`, `cols = ((avail + gap) / (210.0 + gap)).floor().max(1.0) as usize`, `card_w = ((avail - gap * (cols - 1) as f32) / cols as f32).floor().max(180.0)`, `card_h = 168.0`.
- For each card, allocate **one single rect** via `let (card_rect, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());` and paint **100% of the card** (background fill, `StrokeKind::Inside` border, procedural mini-preview, title, and clipped/wrapped description text) directly via `ui.painter_at(card_rect)` — **DO NOT** spawn child `Ui`/`Frame` layouts that can expand past `card_w` and collide with adjacent cards.

### 4. Prune to Exactly 8 Layout-Distinct Classic Presets (+ `Spicy`, NO M3E, NO Redundant Clones) (`src/ui/preset.rs`, `src/ui/player_bar.rs`, `src/ui/overlays.rs`, `src/ui/home_explore.rs`)
- **Remove the 5 redundant/color-only presets**: `AppleTify`, `Darky`, `Apple Music` (docked), `Lucid`, and `Classic`.
- Preserve backward-compatible `#[serde(alias = ...)]` deserialization in `PresetId` so saved configs referencing removed IDs map cleanly (`apple-tify` / `apple-music` / `darky` -> `AppleMusicRefine`; `classic` / `lucid` -> `YtmRs`).
- **Exactly 8 presets in `PresetId::ALL`**, each faithfully matching `ytm-rs` JSON tokens and visibly changing layout/chrome:

1. **`ytm-rs` (`ytm-rs` — Default)**:
   - Docked `86px`, `Standard` bar layout (track left, transport center, volume/queue right), `TopEdge` `3px` progress, `SidebarStyle::Glass`, `NavStyle::Pill` (`radius = 10px`), `accent = Cover`, `cover_radius = 12`, `font = Inter`.
2. **`apple-music-refine` (`Apple Music Refine` — 1:1 `apple-music-v3.json`)**:
   - Floating pill `height = 60`, `bar_radius = 50`, `bar_max_px = Some(1200.0)`, `bar_margin = [20, 14]`, **`bar_color = #1E1E1E` with opaque frosted `bar_alpha = 0.88` (text scrolling behind MUST NOT bleed through!)**.
   - `SongMiddle` layout: transport on left (`play_button = Bare`), **clean borderless track artwork + title/artist centered in middle (REMOVE any gray box around the track title!)**, time + volume + queue on right.
   - `progress_at = BottomEdge` (`3px`, **`progress_color = White`**, `progress_inset = 60.0`, track `white(0.15)`).
   - `SidebarStyle::Glass`, `NavStyle::Pill` (`radius = 6px`), `cover_radius = 20`, Now Playing glass title card, `font = Inter`.
3. **`better-ytm` (`Better-YTM` — 1:1 `wolfthee-theme-bytm.json`)**:
   - Floating box `height = 90`, `bar_radius = 6`, `bar_margin = [16, 8]`, `bar_color = #050505` (`bar_alpha = 0.86` on pages, `0.35` in Now Playing).
   - `SongLeft` layout: large `60px` square-ish artwork (`thumb_radius = 6`) + title/artist + heart on left; **center stack**: `0:30 / 2:54` timestamp centered on top (`time_at = AboveProgress`) -> **short centered white progress bar (`width = 20%` of bar width, `min 140px`, `max 260px`, `progress_px = 5`, rounded pill)** -> transport buttons row directly below; volume + queue on right.
   - `SidebarStyle::Solid`, **`NavStyle::Inverse`** (`radius = 6px`, white active pill with black text/icon), `solid_dark = #030303`, `accent = White`, `cover_radius = 6`, `font = Inter`.
4. **`clarity` (`Clarity` — 1:1 `clarity-theme.json`)**:
   - Floating glass `height = 92`, `bar_radius = 20`, `bar_margin = [16, 8]`, `bar_color = #0E0E12` (`bar_alpha = 0.86`).
   - **Monochrome white + dark glass chrome (DO NOT tint progress bar, buttons, or sliders green!)**: `progress_at = BottomEdge` (`4px`, **`progress_color = White`**, track `white(0.14)`), `play_button = Bare`, `time_at = UnderTransport`.
   - **Mini spinning vinyl disc peeking out from the right edge of the Player Bar thumbnail (`disc_secs = 10.0`)** — rotates smoothly at `<= 30 FPS` ONLY when playing & window visible, stops immediately when paused/minimized (`0%` idle CPU).
   - `SidebarStyle::Glass`, `NavStyle::Pill` (`radius = 10px`), `cover_radius = 20`, `font = Plus Jakarta Sans`.
5. **`spicy` (`Spicy` — 1:1 `spicy-for-ytm.json`)**:
   - Docked glass `height = 84`, `bar_alpha = 0.50`, `bar_border = true` (`white(0.10)`), `SidebarStyle::Glass`, `NavStyle::Pill` (`radius = 10px`), `accent = White`, `progress_color = White`.
   - **Now Playing `cover_controls = true`**: render large `33px` Bold title (`23px` artist) and bare high-contrast Play/Prev/Next + inline progress bar directly with the left cover column.
   - **Cards (`home_explore.rs`)**: `card_radius = 10`, subtle dim + centered bare Play glyph on artwork hover.
6. **`fluent` (`Fluent` — WinUI 3)**:
   - Docked `80px`, `bar_border = true`, `SidebarStyle::Transparent`, **`NavStyle::LeftBar`** (`radius = 4px`), `accent = System`, `accent_controls = true`, sharp `4px/8px` radii, `font = Inter`.
7. **`spinning-record` (`Spinning Record`)**:
   - Docked `86px`, `cover_shape = SpinningRecord` (large circular vinyl disc spinning `60s/rev` in Now Playing when playing, stops when paused/minimized), `progress_color = #C4C4C4`, `SidebarStyle::Glass`, `font = Inter`.
8. **`minimal` (`Minimal`)**:
   - Docked `78px`, `bar_alpha = 0.0`, `SidebarStyle::Transparent`, `play_button = Ghost`, `chip_style = Ghost`, `search_border_alpha = 0.12`, `progress_thumb = false`, `accent = White`, `row_radius = 14`, `font = Plus Jakarta Sans`.

---

## Constraints

1. **Zero Idle CPU & Binary Budget**: All animations (`Mesh Drift`, `Spinning Record`, `Clarity` mini vinyl disc, `Queue` ease-out, `smooth_scroll`) must strictly stop requesting repaints when paused, minimized, or settled (`0.0%` idle CPU). Keep `bong.exe <= 12 MiB`.
2. **Windows PowerShell 5.1**: Never use `&&`; use newlines or `;`. Keep `target/` warm.

---

## Acceptance Criteria

1. **Tests**:
   - Update/add unit & headless `egui::Context` tests verifying:
     - `PresetId::ALL.len() == 8` with exact IDs (`ytm-rs`, `apple-music-refine`, `better-ytm`, `clarity`, `spicy`, `fluent`, `spinning-record`, `minimal`), zero M3E, and backward-compatible serde aliases for removed IDs.
     - `ThemeRipple` is completely removed.
     - Sidebar nav item radius `<= 10.0` (never pill `999px`), zero divider above `Cài đặt`, and `NavStyle::Inverse` produces inverted high-contrast ink for `Better-YTM`.
     - Preset grid (`4 × 2`) renders 8 strictly disjoint `Rect`s with `>= 15.0 px` horizontal and vertical gaps (zero overlap).
     - `Apple Music Refine` bar alpha `>= 0.85` and `progress_color == White`; `Clarity` `progress_color == White` (not green); `Better-YTM` progress width `~20%` centered above transport with time above progress.
     - `Clarity` mini vinyl disc power guard stops rotating when paused or minimized.
2. **Lint & Release Build**:
   - `cargo test --quiet` — 100% PASS.
   - `cargo clippy --all-targets -- -D warnings` — 0 warnings.
   - `cargo build --release` — PASS, report exact `target\release\bong.exe` byte size (`<= 12 MiB`).
3. **Git & Progress**:
   - Commit cleanly on `feat/wave4a-preset-engine-fonts` (do NOT merge to `main` yet).
   - Update `docs/progress/progress_prom4b2.md` in place.
