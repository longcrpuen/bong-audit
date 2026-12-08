# Progress — Wave 3 Phase UI Clean Rewrite (`prom3`)

- **Branch**: `feat/wave3-ui-rewrite`
- **Status**: COMPLETED
- **Last Updated**: 2026-12-09

## Execution Plan
- [x] Pre-Step — Read `docs/progress/progress_prom2.md` & `docs/promt/prom3.md`, rename branch to `feat/wave3-ui-rewrite`, bundle 3-font TTF assets (`BeVietnamPro-Regular.ttf`, `BricolageGrotesque-SemiBold.ttf`, `JetBrainsMono-Regular.ttf`)
- [x] Phase 3.1 — Shared UI Foundation (`src/ui/mod.rs`, `src/ui/theme.rs`, `src/ui/icons.rs`, `src/ui/artwork.rs`): `MascotSlots`, 3 theme presets (`Bông Warm`, `M3E Tonal`, `Linux Rice` + pre-baked `WallpaperBackdrop` + Matugen HCT), 3-font bundle loading, crisp vector icons, M3E heart morph button, and artwork accent extraction
- [x] Phase 3.2 — Shell Chrome, Hamburger Vector Icon, Remove RAM Badge, `MascotSlots` #1 & Wide Nav Rail (`Khám phá`) (`src/ui/shell.rs`, `src/ui/search_bar.rs`)
- [x] Phase 3.3 — Bottom Player Bar Rewrite (`M3E Wavy Progress`, 3-Zone Layout, Remove Waveform & Debug Badges, `MascotSlots` #2) (`src/ui/player_bar.rs`)
- [x] Phase 3.4 — Track Row Hover/`⋮` Menu, `Trang chủ` Rebuild (`Nghe gần đây` + `Gợi ý theo vibe`), `Khám phá` Vibes, Unified Search (`search_all`) & Library (`src/ui/track_row.rs`, `src/ui/home_explore.rs`, `src/ui/search_view.rs`, `src/ui/views.rs`)
- [x] Phase 3.5 — Toast Undo (`Hoàn tác`), `250ms` Queue Drawer, Slide-Up Now Playing Overlay (ambient tonal glow) & 2-Column `Cài đặt` (`Auto-Mix`, `CrossfadeStyle`, Themes) (`src/ui/overlays.rs`, `src/ui/settings_view.rs`)
- [x] Phase 3.6 — App & Main Wiring (`src/app.rs`, `src/main.rs`), Unit Tests & Full Verification (`cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, live `PrivateWS` & idle check)

## Modified & Added Files
- `assets/fonts/BeVietnamPro-Regular.ttf`, `assets/fonts/BricolageGrotesque-SemiBold.ttf`, `assets/fonts/JetBrainsMono-Regular.ttf` *(new)* — Static open-source 3-role Vietnamese TTF font bundle loaded via zero-copy Win32 `MapViewOfFile` (`Cow::Borrowed`).
- `src/ui/mod.rs` — Updated `NavDestination` (`Home`, `Explore`, `Search`, `Library`, `Settings`), added `MascotSlots` (`top_left_rect`, `above_player_rect`), and exported new Wave 3 UI submodules.
- `src/ui/theme.rs` — Implemented 3 theme presets (`BongWarm`, `M3eTonal`, `LinuxRice` with Matugen HCT tonal generator + one-time `WallpaperBackdrop` pre-bake/clear), `assets/fonts/` 3-role font resolution, and 3 unit tests.
- `src/ui/icons.rs` — Added crisp `egui::Painter` vector icons (`paint_hamburger_icon`, `paint_explore_icon`, `paint_shuffle_icon`, `paint_repeat_icon`, `paint_more_vert_icon`, `paint_chevron_up_down_icon`), `m3e_heart_button` (round outline -> `12px` filled squircle morph), and 2 unit tests.
- `src/ui/artwork.rs` — Added per-artwork ambient `accent_color` extraction on `insert_image` (O(1) lookup, `128x128` cap 120 textures).
- `src/ui/shell.rs`, `src/ui/search_bar.rs` — Preserved `ytm-rs` top-right notch (`NOTCH_H=32`, `30x24` buttons, `7px` hover pills, `#E81123` Close, `2px` rounded Maximize, 12-segment AA concave fillet `NOTCH_FLARE=8`), removed RAM badge, added animated vector hamburger (`menu` <-> `menu_open`), replaced orange dot with `MascotSlots::top_left_rect` (`34x34`), updated Nav Rail (`Khám phá` replacing `Tìm kiếm`), and removed `egui::Spinner` 0ms repaint spin.
- `src/ui/player_bar.rs` — Removed waveform bars, `[Next Ready]`, and `Auto-Mix`/`CrossfadeStyle` controls; implemented 3-zone Player Bar with Shuffle/Prev/Squircle-Morph Play-Pause/Next/Repeat, M3E Wavy Progress (`4px` stroke, `3px` wave amp, `40px` wavelength, `4px` gap + stop dot, flattening to `0.0` when paused or `<=10%`/`>=95%`), `H:MM:SS` readout, volume slider, Queue/Now Playing toggles, and `MascotSlots::above_player_rect` (`40px` band).
- `src/ui/track_row.rs` *(new)* — Borderless track rows with hover Play overlay on cover, M3E Heart toggle, and `⋮` context menu (`Phát tiếp theo`, `Thêm vào hàng đợi`, `Sao chép liên kết`) + unit tests.
- `src/ui/home_explore.rs` *(new)* — Deleted `TỔNG QUAN` card; rebuilt `Trang chủ` (`Nghe gần đây` horizontal square-cover shelf + borderless 3-column `Gợi ý theo vibe` grid) and `Khám phá` (`EXPLORE_VIBES` chip bar + vibe track list) + unit tests.
- `src/ui/search_view.rs` *(new)* — Unified Search view (`Kết quả hàng đầu` hero + top 4 `Bài hát nổi bật`, `Nghệ sĩ` circular shelf, `Album & Playlist` shelf, `Thêm bài hát`) + inline Artist/Playlist detail drill-downs + unit tests.
- `src/ui/views.rs` — Updated `Thư viện` to shared hover/`⋮` track rows and re-exported Wave 3 view APIs.
- `src/ui/overlays.rs` *(new)* — Floating Toast/Snackbar with `Hoàn tác` undo, `250ms` animated Queue Drawer (`queue-drawer`), and slide-up Now Playing overlay with pure `egui::Painter` ambient tonal glow + unit test.
- `src/ui/settings_view.rs` *(new)* — 2-column M3E Grouped Settings Cards (`2px` gap, `20px` outer / `4px` inner corners), hosting `Auto-Mix` (`0..=8000ms`), `CrossfadeStyle` (`Linear`, `Smooth`, `BassSwap`), 3 Theme Presets + `Linux Rice` wallpaper path input, and GPU/RAM/font telemetry + unit test.
- `src/app.rs`, `src/main.rs` — Wired `MascotSlots`, `ThemePreset` & `wallpaper_path` persistence, Home recommendations (`fetch_home_recommendations` when history has seeds), `Khám phá` vibes, `search_all`, Toast undo, Queue/Now Playing overlays, `build_play_next_queue`, minimized/zero-size window guard, and `!matches!(event, WindowEvent::RedrawRequested)` repaint guard (`0 Hz` idle); added `build_play_next_queue` and `idle_paused_frame_requests_zero_repaints` unit tests.

## Verification Log
- **Static audits**:
  - `egui::Slider` in `src/`: **0** matches
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - Rendered Unicode icon glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches (only 1 doc comment mention)
- **`cargo test`**: **PASS** (**99 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 38 passed)
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings)
- **`cargo build --release`**: **PASS** (exit 0 in `28.04s`, `target\release\bong.exe` = `9,910,272` bytes / `9.45 MiB`)
- **Live Windows 11 Release Probe (`RUST_LOG=bong=info`, clean temp `LOCALAPPDATA`, 4s–5s idle)**:
  - GPU Adapter: `Intel(R) UHD Graphics` (`vendor=0x8086, device=0x468B, DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`)
  - Loaded 3-role fonts: `assets\fonts\BeVietnamPro-Regular.ttf`, `assets\fonts\BricolageGrotesque-SemiBold.ttf`, `assets\fonts\JetBrainsMono-Regular.ttf`
  - `NV_DLL_COUNT=0`, `D3DCOMPILER_COUNT=0`
  - Checkpoints: A `PrivateWS=1.1 MB`, B `PrivateWS=1.8 MB`, C `PrivateWS=22.8 MB` (`font+SMTC delta=+0.2 MB`)
  - **4s–5s Clean Idle**: **`PrivateWS=30.01 MiB`**, `WS=70.05 MiB`, `Commit=54.76 MiB`, **`CPU_4s=0%`, `CPU_5s=0%`, `TotalCpuDelta_4_5=0s`**
- **Commit hash**: `5f97a2f` (implementation on `feat/wave3-ui-rewrite`)

---

## Post-Wave 3 Critical Fix & UI Polish (`Linux Rice` + `ytm-rs` Parity)

### Root-Cause Audit — `Linux Rice` Blank Screen Occlusion
- **Root Cause**: `WallpaperBackdrop::paint` in `src/ui/theme.rs` previously created a custom `egui::LayerId::new(Order::Background, egui::Id::new("bong_wallpaper_bg"))`. Because `egui` panels (`TopBottomPanel`, `SidePanel`, `CentralPanel`) all paint onto `egui::LayerId::background()` (which `egui::Context::begin_pass` registers first in `Order::Background`), registering a second `Order::Background` layer during `BongApp::update` appended `"bong_wallpaper_bg"` *after* `LayerId::background()`. At `end_pass`, its opaque (`alpha = 255`) full-viewport quad composited **on top of** all panels, leaving only the dark aurora gradient visible—and persisting `"theme_preset" = "linux_rice"` in SQLite reproduced the blank screen across restarts.
- **Fix**:
  - Updated `WallpaperBackdrop::paint` (`src/ui/theme.rs`) to draw strictly onto `ctx.layer_painter(egui::LayerId::background())` (`Order::Background`) before any panel runs, followed immediately by `WallpaperBackdrop::SCRIM_COLOR` (`>= 4.5:1` WCAG text contrast even over pure-white custom wallpapers).
  - Tuned `LinuxRice` semi-transparent panel fills (`surface_fill_alpha = 176`, `central_fill_alpha = 146` via `BongTheme::central_panel_fill`) across `TopBottomPanel`, `SidePanel`, `CentralPanel`, and cards (`src/ui/theme.rs`, `src/app.rs`, `src/ui/home_explore.rs`, `src/ui/search_view.rs`, `src/ui/track_row.rs`) so the blurred Matugen HCT backdrop glows cleanly *behind* the UI while `Cài đặt` and all controls remain 100% visible and interactive.
  - Added regression unit tests `linux_rice_backdrop_paints_on_background_layer_underneath_all_panels_with_wcag_contrast` (`src/ui/theme.rs`) and `linux_rice_theme_renders_all_panels_above_backdrop_and_stays_zero_hz_idle` (`src/app.rs`).

### UI Polish Upgrades (`ytm-rs` Parity)
1. **Top Search Header & Pill Proportions (`src/ui/shell.rs`, `src/ui/search_bar.rs`, `src/app.rs`)**:
   - Increased `TOP_BAR_HEIGHT` from `40.0` to `58.0px` (unified single constant imported by `src/app.rs`), vertically centering the `36x36` vector hamburger, `34x34` `MascotSlots::top_left_rect`, and `"Bông"` wordmark, plus a drag strip beneath the `32px` top-right notch.
   - Enlarged search pill to `height: 40.0`, `CornerRadius::same(20)`, `min_width: 360.0`, `max_width: 520.0` with `16x8` internal padding, `18x18` focus-aware vector magnifying glass, `24x24` hover-pill clear button, and guaranteed clearance from both the `200px` left Nav Rail and the right `ytm-rs` window notch (`search_bar_pill_matches_ytm_rs_40px_proportions_inside_58px_header` test).
2. **Horizontal Shelves: Hidden Scrollbars + Drag-to-Scroll + `< >` Steppers (`src/ui/icons.rs`, `src/ui/skeleton.rs`, `src/ui/home_explore.rs`, `src/ui/search_view.rs`)**:
   - Added `paint_chevron_left_right_icon`, `render_shelf_header`, `render_shelf_steppers`, and `render_horizontal_shelf` with `ScrollBarVisibility::AlwaysHidden` and `drag_to_scroll(true)` across `Nghe gần đây`, `Nghệ sĩ`, `Album & Playlist`, and overflowing `Khám phá` vibe chips.
   - Exponential smooth step-scrolling cancels immediately on manual drag/wheel and stops requesting repaints once settled (`0 Hz` idle verified by `horizontal_shelf_steppers_scroll_smoothly_and_settle_to_zero_hz`).
3. **Structured Skeleton Loading Placeholders (`src/ui/skeleton.rs`, `src/ui/home_explore.rs`, `src/ui/search_view.rs`, `src/app.rs`)**:
   - Replaced plain `"Đang tải..."` / `"Đang lấy..."` text states across `Trang chủ` (`Nghe gần đây` square-card shelf, `Gợi ý theo vibe` 1/2/3-column `56px` track grid), `Khám phá` (`54px` track rows), `Tìm kiếm` (`search_all` Top Result hero + featured rows + circular `96x96` `Nghệ sĩ` avatars + square `Album & Playlist` cards), and Artist/Playlist detail views with pure-Painter tonal shimmer skeletons.
   - Shimmer schedules `33ms` repaints strictly while `is_loading == true` and emits zero repaints once loaded (`skeleton_placeholders_pulse_only_while_loading_and_stop_at_zero_hz`).

### Post-Fix Verification Log
- **Static audits**: `0` non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`; `0` rendered Unicode icon/tofu glyphs; `0` plain `"Đang tải..."` view strings.
- **`cargo test`**: **PASS** (**103 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 42 passed).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo build --release`**: **PASS** (exit 0, `target\release\bong.exe` = `9,926,656` bytes / `9.47 MiB`).
- **Live Windows 11 Release Smoke Probe (`target\release\bong.exe`, 4s–5s idle + `PW_RENDERFULLCONTENT` capture)**:
  - `Bông Warm` Default: **`PrivateWS = 29.89 MiB`**, `WS = 69.88 MiB`, `Commit = 54.62 MiB`, **`CpuDelta_4_5s = 0.0000s` (`0%` CPU)**.
  - `Linux Rice` Active (`theme_preset = 'linux_rice'` in SQLite): **`PrivateWS = 31.58 MiB`**, `WS = 71.59 MiB`, `Commit = 56.56 MiB`, **`CpuDelta_4_5s = 0.0000s` (`0%` CPU)**; live D3D11 window capture confirmed aurora backdrop (`206,886` tinted samples) visibly behind translucent panels with crisp foreground glyphs across Header (`551`), Nav Rail (`457`), Central (`1,828`), and Player Bar.
