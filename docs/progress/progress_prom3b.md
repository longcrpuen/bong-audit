# Progress — Wave 3B Classic 1:1 `ytm-rs` Polish (`prom3b`)

- **Branch**: `feat/wave3-ui-rewrite`
- **Status**: COMPLETED
- **Last Updated**: 2026-12-09

## Execution Plan
- [x] Phase 3B.1 — Notch `BLACK` 0.42 fill, 3-bar symmetric Hamburger, `ScrollStyle::floating()` vertical scrollbar, centered Search Bar (`search_box_layout`)
- [x] Phase 3B.2 — Bottom Player Bar 1-row `~72px` edge-to-edge full-width rewrite + top-edge full-width slim seekbar + preserved `MascotSlots::above_player_rect`
- [x] Phase 3B.3 — Active/Playing Track Row pill highlight + 3-bar animated Equalizer (`paint_equalizer_bars`) + borderless Heart with `600ms` Hold-to-Unlike (`UnlikeHold`) + `visible_rows_range` virtualization
- [x] Phase 3B.4 — Square card bottom-padding & whole-card viewport clamping (`whole_card_shelf_viewport`), per-tab `ScrollArea` isolation + scroll reset on tab switch, `arrive` fade fix
- [x] Phase 3B.5 — Clickable Artist Name -> dedicated Artist Page (`NavDestination::Artist` + `fetch_user_tracks`), `Khám phá` & `Thư viện` square-card highlights on top, clean `Classic`-focused Settings
- [x] Phase 3B.6 — Unit tests, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, live `PrivateWS` & `0%` idle CPU verification

## Modified Files
- `src/ui/mod.rs` — Added `NavDestination::Artist` and `NavDestination::scroll_id_salt` for strict per-tab vertical scroll isolation.
- `src/ui/theme.rs` — Applied `ytm-rs` `ScrollStyle::floating()` thin overlay vertical scrollbar (`bar_width=6`, `floating_width=4`, `floating_allocated_width=0`, `handle_min_length=32`, opacities `0.0/0.28/0.50`, `0.0` backgrounds, `foreground_color=false`) + unit test assertions.
- `src/ui/icons.rs` — Replaced crooked arrow-morph hamburger with 3 pixel-snapped symmetric horizontal rounded bars (`18x1.8px`, `5px` spacing); added `paint_equalizer_bars` (3-bar white dual-sine EQ with `0.35s` pause settle to rest heights `[0.35, 0.6, 0.45]` & `0 Hz` idle); replaced bordered `m3e_heart_button` with borderless vector `borderless_heart_button` + `UnlikeHold` (`600ms` drain-to-unlike, `<600ms` floating `"Giữ để bỏ thích"` tooltip pill on `Order::Tooltip` for `3.0s`, `0 Hz` idle) + unit tests.
- `src/ui/shell.rs` — Fixed inverted top-right notch fill to `NOTCH_FILL = Color32::from_black_alpha(107)` (`BLACK` at `0.42` alpha) for body + 12-segment AA fillet with exact `ytm-rs/src/ui/titlebar.rs` geometry; added `search_box_layout` centering the `360..=520 x 40` search pill on `screen.center().x` clamped between Nav Rail and notch flare; preserved `MascotSlots::top_left_rect` (`34x34`); added `notch_uses_black_42_alpha_cutout_fill_and_centers_search_at_1920px` test.
- `src/ui/player_bar.rs` — Rebuilt `render_player_bar` as a `72px` edge-to-edge full-width single-row bar spanning 100% of `ctx.screen_rect().width()` (eliminating maximized bottom-right clipping); added `step_top_edge_seek_bar` (`3px -> 5px` hover with grab knob + timestamp tooltip across 100% width); aligned Left (`44x44` `6px` cover + Title + clickable Artist + borderless `UnlikeHold` Heart), Center (Shuffle/Prev/Play-Pause/Next/Repeat), and Right (`H:MM:SS` + Volume + Queue + Now Playing) on one shared vertical midline; preserved `MascotSlots::above_player_rect` (`40px`); added `player_bar_spans_full_screen_width_edge_to_edge_at_1920px_with_single_row` test.
- `src/ui/track_row.rs` — Replaced opaque blue active row with pill-shaped translucent neutral/warm glass highlight + accent title + dark scrim & animated 3-bar white EQ on active cover; switched rows to borderless `UnlikeHold` Heart; added `clickable_artist_label`; added `visible_rows_range` virtualization skipping offscreen rows outside `ui.clip_rect()` + unit test.
- `src/ui/skeleton.rs` — Added `whole_card_shelf_viewport` & `render_card_shelf` so horizontal card shelves only show whole cards (never slicing the rightmost card in half) + `whole_card_shelf_viewport_never_slices_rightmost_card` test.
- `src/ui/arrive.rs` — Tracked `settled` groups and immediately settled groups scrolled above `ui.clip_rect().top()` so scrolling back up or returning to `Trang chủ` never fades `Nghe gần đây` back to invisible.
- `src/ui/home_explore.rs` — Increased square card dimensions (`156x216`, `144x144` art, `3px` text spacing) so artist names never clip bottom edges; applied whole-card `render_card_shelf` and clickable artist names; added top square-cover highlight card shelf on `Khám phá` above virtualized track rows; added dedicated `ArtistPageState` + `render_artist_view`; wired per-tab `ScrollArea` salts & `reset_scroll`.
- `src/ui/views.rs` — Added top square-cover highlight card shelves on `Thư viện` (both `Lịch sử` and `Đã thích`) above virtualized track rows with clickable artist names and per-tab scroll isolation.
- `src/ui/search_view.rs`, `src/ui/overlays.rs` — Switched hearts to borderless `UnlikeHold`, added clickable artist names (Top Result hero & Now Playing overlay), applied whole-card shelves on `Nghệ sĩ` (`124x168`) and `Album & Playlist` (`142x212`), and removed obsolete inline `SearchDetailView::Artist` in favor of the dedicated Artist Page.
- `src/ui/settings_view.rs` — Removed broken `Linux Rice` manual path input and color-swap theme switcher cards; kept clean 2-column `Classic` Settings (`Auto-Mix`, `CrossfadeStyle`, Volume + `Auto-Vibe`, `Giao diện Classic`, and `Hệ thống & Font` telemetry).
- `src/app.rs` — Defaulted startup to `Classic` (`ThemePreset::BongWarm`); wired `NavDestination::Artist` (`open_artist_page_by_summary` / `open_artist_page_by_name` via `search_users` + `fetch_user_tracks` with `resolve_url` fallback), `pending_scroll_reset` on tab switches, `"Đã bỏ khỏi bài hát đã thích"` Undo toast, `render_unlike_hold_hint`, and `per_tab_scroll_isolation_resets_home_to_top_on_tab_switch` unit test.

## Verification Log
- **Static audits**:
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - `egui::Slider` in `src/`: **0** matches
  - Rendered Unicode icon/tofu glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches (only 1 doc comment mention)
- **`cargo test`**: **PASS** (**108 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 47 passed)
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings)
- **`cargo build --release`**: **PASS** (exit 0 in `35.25s`, `target\release\bong.exe` = `9,971,200` bytes / `9.51 MiB`)
- **Live Windows 11 Release Smoke Probe (`target\release\bong.exe`, clean temp `LOCALAPPDATA`, `RUST_LOG=bong=info`)**:
  - GPU Adapter: `Intel(R) UHD Graphics` (`vendor=0x8086, device=0x468B, DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`)
  - Loaded 3-role fonts: `assets\fonts\BeVietnamPro-Regular.ttf`, `assets\fonts\BricolageGrotesque-SemiBold.ttf`, `assets\fonts\JetBrainsMono-Regular.ttf`
  - `NV_DLL_COUNT=0`, `D3DCOMPILER_COUNT=0`
  - Checkpoints: A `PrivateWS=1.1 MB`, B `PrivateWS=1.7 MB`, C `PrivateWS=22.8 MB` (`font+SMTC delta=+2.1 MB`)
  - **Idle `PrivateWS` (4s–6s clean idle)**: **`29.87–30.18 MiB`**, `WS=69.97–70.26 MiB`, `Commit=54.90 MiB`, **`CpuDelta_4_6s=0s` (`0%` CPU)**
- **Commit hash**: `7a36ff2` (implementation on `feat/wave3-ui-rewrite`)
