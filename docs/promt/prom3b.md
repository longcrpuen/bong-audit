# Wave 3B — Classic Theme 1:1 `ytm-rs` Polish & Root-Cause Fixes (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/**`, `src/app.rs`, `src/main.rs` (UI/viewport layer only; do NOT modify Wave 2.5 audio DSP, D3D11 backend invariants, or SQLite schema).
- Theme Focus: Deliver **100% polished `Classic` (`ytm-rs` 1:1 parity)** first. Remove broken/placeholder `Linux Rice` path-paste and half-baked color-swap theme cards from Settings (separate `M3E Strict` and `Linux Rice` themes will be built in dedicated future waves with their own layouts).
- Mascot Slots: Preserve both empty `MascotSlots` anchors (`top_left_rect` `32–36px` and `above_player_rect` `36–44px`) for the upcoming Living Cloud Mascot mini-wave; do NOT implement `src/ui/mascot/` yet.
- Tooling & Execution:
  - Read `docs/progress/progress_prom3.md` first for full Wave 3 context.
  - Use batched MCP tools (`agy-fast`) for multi-file inspection and edits.
  - Use parallel standard sub-agents for independent UI modules (Shell/Notch/Scrollbar, Player Bar, Track Rows/EQ/Heart, Home/Explore/Library/Artist Page).
  - Strictly forbid creating any extra progress/handoff files inside `docs/promt/`; update `docs/progress/progress_prom3b.md` in place only.

## 2. Requirements
1. **Top-Right Notch (`src/ui/shell.rs`) — Exact 1:1 `ytm-rs/src/ui/titlebar.rs`**:
   - Fix inverted notch color: paint notch fill with `Color32::from_black_alpha(107)` (`BLACK` at `0.42` alpha — strictly darker than the background behind it so it reads as a seamless recessed dark cutout, NEVER a lighter gray tab).
   - Match exact `titlebar.rs` geometry: `NOTCH_H = 32.0`, `NOTCH_BUTTON = vec2(30.0, 24.0)`, `NOTCH_TOP = 3.0`, `NOTCH_GAP = 2.0`, `NOTCH_PAD_EDGE = 3.0`, `NOTCH_PAD_IN = 8.0`, `NOTCH_FLARE = 8.0`, `CornerRadius { sw: 14, .. }`, 12-segment AA concave top-left fillet mesh, `7.0` hover pill radius, `#E81123` Close hover.

2. **Bottom Player Bar (`src/ui/player_bar.rs`, `src/app.rs`, `src/main.rs`) — Exact 1:1 `ytm-rs` Single-Row Layout**:
   - Root-cause fix right-edge clipping when maximized: ensure `TopBottomPanel::bottom` renders BEFORE `SidePanel` / `CentralPanel` and spans 100% of `ctx.screen_rect().width()` edge-to-edge at all window sizes and DPI scales (zero dead black gap on bottom-right).
   - Rebuild as a single clean horizontal row (`~72px` tall) with **all 3 zones centered on one shared horizontal axis** (eliminate the 2-tier layout where Play/Next floats above a bottom seekbar):
     - **Full-width slim seekbar flush along the very top edge of the Player Bar** (`3px` idle -> `5px` on hover with grab knob, interactive scrubbing across 100% viewport width, matching `ytm-rs`).
     - Left: `44x44` cover (`6px` radius) + Title + **clickable Artist name** + borderless vector Heart (`♡`/`♥` with 600ms Hold-to-Unlike).
     - Center: Shuffle / Prev / Play-Pause / Next / Repeat (`Off`, `All`, `One`) centered on the exact same vertical midline.
     - Right: `H:MM:SS` readout + single Volume slider + Queue drawer toggle + Now Playing overlay toggle anchored cleanly to the right edge (`16px` padding).
   - Keep `MascotSlots::above_player_rect` (`36–44px` height band directly above the Player Bar, empty/transparent).

3. **Currently Playing Track Row + Animated 3-Bar Equalizer + Borderless Heart with 600ms Hold-to-Unlike (`src/ui/track_row.rs`, `src/ui/icons.rs`, `src/app.rs`)**:
   - **Active / Currently Playing Row (`ytm-rs/src/ui/widgets.rs` parity)**:
     - Replace the solid-blue rectangle and static Play triangle with a clean **pill-shaped rounded row highlight** (subtle translucent warm/neutral glass fill, NOT opaque blue) + accent-tinted title text with readable contrast.
     - Paint a dark scrim over the cover thumbnail + **3 animated white equalizer bars** (`bar_w = (rect.width() * 0.22).max(2.0)`, `gap = bar_w * 0.75`, dual-sine waves `[(4.1, 2.3, 0.0), (3.3, 5.2, 1.9), (4.7, 2.9, 3.7)]`, fractional unrounded height via `RectShape::filled(...).with_round_to_pixels(false)`).
     - Blend amplitude smoothly with `anim_bool(..., playing, 0.35)` so bars settle gently to rest heights `[0.35, 0.6, 0.45]` when paused and emit zero repaints once `on == 0.0`.
   - **Borderless Vector Heart + 600ms Hold-to-Unlike (`ytm-rs/src/ui/ratings.rs` parity)**:
     - Remove the circular/squircle border around the heart on both Player Bar and track rows; draw only a crisp borderless vector heart (`♡` outline / `♥` filled).
     - Implement `UnlikeHold` (`DEFAULT_UNLIKE_MS = 600.0`, phases `Pressed(start)` / `Returning { since, from }` / `Accepted(now)`): clicking an unliked heart likes immediately; quick-clicking a liked heart does NOT unlike and shows a floating tooltip pill on `Order::Tooltip` (`3.0s`) reading `"Giữ để bỏ thích"`; holding primary pointer down `>= 600ms` smoothly drains heart fill (`fill * (1.0 - progress)`) toward dim gray and unlikes with Toast `"Đã bỏ khỏi bài hát đã thích"` + `"Hoàn tác"` Undo.
     - Request `16ms` repaints ONLY while pressing, returning, or displaying the hint (`0 Hz` idle).
   - Virtualize long track lists (`visible_rows` skipping offscreen rows outside `ui.clip_rect()`).

4. **Square Card Clipping Fix, 3-Bar Hamburger, Floating Scrollbar & Centered Search Bar (`src/ui/home_explore.rs`, `src/ui/icons.rs`, `src/ui/theme.rs`, `src/ui/shell.rs`, `src/ui/search_bar.rs`)**:
   - **Square cards**: increase bottom text area height & padding so artist names never touch or clip the bottom card edge; compute horizontal shelf viewport to fit **only whole cards** (`visible = ((full + gap) / step + 1e-3).floor().max(1.0)`, `viewport = (visible * step - gap).min(full)`) so the rightmost card is never sliced in half.
   - **Hamburger button**: remove the crooked arrow-morph (`<-≡`); paint 3 clean symmetric horizontal rounded bars (`18px` wide, `1.8px` stroke, `5px` vertical spacing, pixel-snapped).
   - **Vertical scrollbar (`ytm-rs/src/theme.rs` parity)**: apply `style.spacing.scroll = egui::style::ScrollStyle::floating()`, `bar_width = 6.0`, `floating_width = 4.0`, `floating_allocated_width = 0.0`, `handle_min_length = 32.0`, `dormant_handle_opacity = 0.0`, `active_handle_opacity = 0.28`, `interact_handle_opacity = 0.50`, all background opacities `0.0`, `foreground_color = false` (eliminate thick opaque white scrollbar).
   - **Maximized Search Bar centering (`ytm-rs` `search_box_layout`)**: center the `360.0..=520.0` x `40.0` pill against the full window center (`screen_rect.center().x`), clamped cleanly between `left_edge` and the right notch at any width.
   - Preserve `MascotSlots::top_left_rect` (`32–36px`, empty/transparent).

5. **Per-Tab Scroll Isolation & Fix Vanishing `Nghe gần đây` (`src/app.rs`, `src/ui/home_explore.rs`, `src/ui/arrive.rs`)**:
   - Assign a distinct `ScrollArea::id_salt` per `NavDestination` (`Home`, `Explore`, `Search`, `Library`, `Settings`, `Artist`) so scrolling in one tab never shifts another tab.
   - Reset vertical scroll offset to `0.0` when navigating back to `Trang chủ` (or switching tabs) so `Trang chủ` always opens at the top showing `Nghe gần đây` immediately.
   - Prevent `arrive` cascade from fading already-loaded items back to near-invisible when scrolling back up.

6. **Clickable Artist Name -> Dedicated Artist Page (`src/ui/track_row.rs`, `src/ui/home_explore.rs`, `src/ui/player_bar.rs`, `src/app.rs`)**:
   - Make artist names clickable (pointing-hand cursor + subtle hover underline/highlight) across track rows, square cards, and the Bottom Player Bar.
   - Clicking an artist opens a dedicated **Artist Page** (`NavDestination::Artist`) with Back button, artist header/avatar, and full track list loaded via `fetch_user_tracks` (showing skeleton rows while loading).

7. **Tab Layout Hierarchy (`Khám phá`, `Thư viện`)**:
   - Place **large square-cover highlight card shelves at the top** of `Khám phá` and `Thư viện` (matching `ytm-rs`), followed by track row lists underneath.

8. **Clean `Cài đặt` (`src/ui/settings_view.rs`)**:
   - Remove the broken `Linux Rice` manual path input and half-baked color-swap theme switcher cards from Settings; keep Settings clean, honest, and focused on `Classic` appearance, `Auto-Mix`, `CrossfadeStyle`, `Auto-Vibe`, and system telemetry.

## 3. Constraints (No Regressions)
- Zero idle overhead: keep `ControlFlow::Wait` (`0 Hz` idle, `0%` CPU when paused/idle or minimized).
- Preserve Wave 2.5/3 memory & binary discipline: clean idle `PrivateWS` ~`30–35 MiB`, `0` NVIDIA DLLs, `0` `d3dcompiler_47.dll`, bounded `128x128` `ArtworkCache`.
- Zero compiler warnings, `0` `cargo clippy --all-targets -- -D warnings` warnings, `0` non-test `.unwrap()`, `0` Unicode tofu glyphs.
- Windows PowerShell 5.1 only: NEVER chain commands with `&&`; use separate lines or `;`.
- Keep `target/` warm; do NOT run `cargo clean`.

## 4. Acceptance Criteria
- `cargo test` passes 100% (all existing tests + new unit tests covering notch `0.42` black fill, full-width Player Bar layout, `UnlikeHold` quick-click hint vs `>= 600ms` unlike, animated EQ pause settle, whole-card shelf viewport, centered search bar at `1920px`, and per-tab scroll reset).
- `cargo clippy --all-targets -- -D warnings` exits with 0 warnings.
- `cargo build --release` succeeds cleanly.
- Live Windows 11 smoke verification of `target\release\bong.exe`: confirm `0%` idle CPU, ~`30–35 MiB` idle `PrivateWS`, and zero regressions.
- Commit on `feat/wave3-ui-rewrite` and update `docs/progress/progress_prom3b.md` in place with modified files, test/clippy/build results, idle `PrivateWS`, and commit hash.
