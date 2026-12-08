# Wave 3 — Phase UI Clean Rewrite (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Branch: `feat/wave3-ui-rewrite` in a new Git worktree branched from `main` (post-Wave 2.5 merge).
- Strict Scope: `src/ui/**`, theme/font assets, and minimal UI state wiring in `src/app.rs` / `src/main.rs`. Do NOT modify Wave 2.5 audio DSP (`src/audio/*`), D3D11 renderer invariants, or SQLite schema.
- Explicitly Out of Scope (Deferred): Do NOT implement the Living Cloud Mascot Engine (`src/ui/mascot/`). Only reserve the 2 empty Mascot Slot anchors below for the next mini-wave.
- Tooling & Execution:
  - Scan and activate applicable local skills (`superpowers`, `impeccable`, `ui-ux-pro-max`).
  - Use batched MCP tools (`agy-fast`) for multi-file search/outline/edits.
  - Use parallel standard sub-agents for independent UI modules (e.g., Shell/Nav, Home/Explore/Search views, Player Bar/Queue/Now Playing, Settings/Themes/Fonts).
  - Read `docs/progress/progress_prom2.md` first, then write a concise feature-by-feature plan into `docs/progress/progress_prom3.md` before editing code.
  - Strictly forbid creating any extra progress/handoff files inside `docs/promt/`; update `docs/progress/progress_prom3.md` in place only.

## 2. Requirements
1. **Chrome, Hamburger Fix & Top-Left Mascot Slot (`src/ui/shell.rs`, Navigation Rail)**
   - Preserve exact 1:1 `ytm-rs` window notch (`NOTCH_H=32`, `30x24` buttons, `7px` hover pills, `#E81123` Close, `2px` rounded Maximize, 12-segment AA concave fillet `NOTCH_FLARE=8`), `src/ui/arrive.rs` staggered cascade, and `src/ui/wheel.rs` smooth scroll.
   - Remove the RAM badge completely from the UI chrome.
   - Fix the hamburger button (`≡`): render crisp vector strokes via `egui::Painter` with animated `menu` <-> `menu_open` state (zero Unicode tofu glyphs or clipping).
   - Remove the old orange dot at top-left beside the sidebar and replace it with **Mascot Slot #1 (`top_left_rect`, `32x32` to `36x36` reserved anchor)**.
   - Expose a clean `MascotSlots` struct (`top_left_rect: Option<egui::Rect>`, `above_player_rect: Option<egui::Rect>`) updated each frame; render both slots empty/transparent in Wave 3.
   - Navigation Rail (collapsible Wide Navigation Rail): remove the redundant `Tìm kiếm` tab and replace it with `Khám phá` (Explore) browsing `EXPLORE_VIBES` (`Remix & Vinahouse`, `Rap & Hip-Hop`, `Chill & Lofi`, `Ballad Việt`, `EDM & House`, `Đêm khuya`) wired to `fetch_vibe_tracks`.

2. **Bottom Player Bar Rewrite & Above-Player Mascot Slot**
   - Remove SoundCloud waveform bars, remove the `[Next Ready]` debug badge, and remove `Auto-Mix` / `CrossfadeStyle` controls from the Player Bar.
   - Implement clean **M3E Wavy Progress** seekbar (`4px` stroke, `3px` wave amplitude, `40px` wavelength, `4px` gap + stop dot; smoothly flatten wave to straight line when paused or at `<=10%` / `>=95%` progress; zero repaints when paused).
   - Enforce clean 3-zone layout:
     - Left: Cover art + Title/Artist + Heart (`♥`) M3E icon-button toggle (round outline -> `12px` squircle filled when active).
     - Center: Shuffle / Prev / Play-Pause / Next / Repeat (`Off`, `All`, `One`).
     - Right: `H:MM:SS` time readout + single Volume slider + Queue drawer toggle + Now Playing overlay toggle.
   - Reserve **Mascot Slot #2 (`above_player_rect`, `36–44px` height band directly above the Player Bar)** in `MascotSlots` (empty in Wave 3).

3. **Home Page (`Trang chủ`) Rebuild (`ytm-rs` Parity)**
   - Delete the debug `TỔNG QUAN` card.
   - Build large square-cover `Nghe gần đây` horizontal shelf (from deduped `play_history`) + borderless 3-column `Gợi ý theo vibe` grid (from `fetch_home_recommendations`).

4. **Unified Search Page (`search_all`)**
   - Keep a single search bar in the top header with live `search_suggestions` (`/search/queries`) dropdown.
   - Render `UnifiedSearchResults` in 4 structured sections:
     - Top row: `Kết quả hàng đầu` (left hero card) + Top 4 `Bài hát nổi bật` (right compact list).
     - `Nghệ sĩ` circular-avatar horizontal shelf (`fetch_user_tracks` on click).
     - `Album & Playlist` horizontal shelf (`fetch_playlist_tracks` on click).
     - `Thêm bài hát` full track list.

5. **Row Hover, Toast Undo, Queue Drawer & Now Playing Overlay**
   - Hovering any track row reveals: Play overlay on cover + Heart (`♥`) toggle (with bottom Toast/Snackbar offering `Hoàn tác` undo) + `⋮` context menu (Play next, Add to queue, Copy URL).
   - Smooth `250 ms` animated slide-in/out **Queue Drawer** (`anim_bool("queue-drawer", open, 0.25)`).
   - Slide-up **Now Playing** overlay with album-art ambient tonal glow (pure `egui::Painter`, no blur shaders, no background timer threads).

6. **2-Column `Cài đặt` (Settings), 3-Font Bundle & 3 Theme Presets**
   - 2-column M3E Grouped Settings Cards (`2px` gap, `20px` outer / `4px` inner corner radius).
   - Move `Auto-Mix` duration slider (`0..=8000ms`) and `CrossfadeStyle` selector (`Linear`, `Smooth`, `BassSwap`) strictly into `Cài đặt`.
   - Implement 3 Theme presets:
     - `Bông Warm`
     - `M3E Tonal` (pure tonal surface hierarchy `surface` -> `surface_container_highest`, zero hard gray card borders)
     - `Linux Rice` (pre-baked `1280x720` wallpaper + Matugen HCT color roles)
   - Wire the real 3-font bundle (`Bricolage Grotesque` Display / `Be Vietnam Pro` Body / `JetBrains Mono` Data Mono) with full Vietnamese glyph coverage and zero tofu characters, preserving low-RAM font loading.

## 3. Constraints (No Regressions)
- Zero idle overhead: preserve `ControlFlow::Wait` (`0 Hz` idle); strictly forbid calling `request_repaint()` when paused/idle or window is hidden/minimized.
- Preserve Wave 2.5 binary & RAM discipline: keep `ArtworkCache` bounded (`128x128`, max 120 textures), zero NVIDIA DLLs, zero `d3dcompiler_47.dll`, clean idle `PrivateWS` within low-30 MiB budget.
- Zero compiler warnings, zero `cargo clippy --all-targets -- -D warnings` issues, zero non-test `.unwrap()`, zero Unicode tofu glyphs.
- Windows PowerShell 5.1 only: NEVER use `&&` to chain commands; put commands on separate lines or use `;`.
- Keep `target/` warm; do NOT run `cargo clean`.

## 4. Acceptance Criteria
- `cargo test` passes 100% (all 75+ existing tests + new unit tests covering `MascotSlots`, theme presets, navigation state, and toast undo/queue logic).
- `cargo clippy --all-targets -- -D warnings` exits with 0 warnings.
- `cargo build --release` succeeds cleanly.
- Live verification of `target\release\bong.exe`: confirm RAM badge removed, hamburger `≡` crisp vector, `Khám phá` vibes load, Home/Search/Player Bar/Queue Drawer/Now Playing/2-column Settings work smoothly, and idle CPU = `0%` with idle `PrivateWS` recorded.
- Update `docs/progress/progress_prom3.md` in place with final file list, test/clippy/build results, `PrivateWS` measurement, and commit hash on `feat/wave3-ui-rewrite`.