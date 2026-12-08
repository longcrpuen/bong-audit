# Progress — Wave 3C Classic Deep Polish (`prom3c`)

- **Branch**: `feat/wave3-ui-rewrite`
- **Status**: COMPLETED
- **Last Updated**: 2026-12-09

## Execution Plan
- [x] Pre-Step — Activate `superpowers` & `impeccable`; Read-Only Audit of `overlays.rs`, `track_row.rs`, `player_bar.rs`, `shell.rs`, `theme.rs`, `arrive.rs`, `search_view.rs`
- [x] Phase 3C.1 — Now Playing (delete concentric circles, smooth dark gradient wash, layer behind Player Bar) + `ease_out_cubic` for Now Playing & Queue Drawer
- [x] Phase 3C.2 — Track Row non-overlapping pill rects + `10–12px` cover-to-text gap + `ScrollStyle::floating()` neutral translucent white vertical scrollbar
- [x] Phase 3C.3 — Player Bar `20–24px` edge padding, capped title width, refined borderless monochrome white icons (remove orange Play/Queue blobs)
- [x] Phase 3C.4 — Top Bar soft gradient fade band + uniform `arrive::page`/`arrive::item` float-in across all 6 tabs
- [x] Phase 3C.5 — Search `Nghệ sĩ` dark tonal vector fallback for `default_avatar` + fix bottom clipping
- [x] Phase 3C.6 — Unit tests, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, live `PrivateWS` & `0%` idle CPU probe

## Read-Only Audit Findings
- **Skill notes**: Activated `superpowers` (`using-superpowers`) and `impeccable` (`craft-floor.md`). Because `bong` is a native `egui` desktop app (not a web surface), `impeccable`'s web `context`/`shot` launcher was skipped. All edits are applied sequentially in-session because multiple phases share `src/app.rs` and `src/ui/theme.rs`.
1. **Now Playing concentric circles (`src/ui/overlays.rs`)**: `render_now_playing_overlay` drew 6 accent circles + 2 `theme.primary` circles behind the art (`CornerRadius::same(22)`, no drop shadow). The overlay was already on `Order::Middle` and clipped above `player_bar_h`, keeping it behind the Bottom Player Bar.
2. **Linear animations**: Five sites called raw `ctx.animate_bool_with_time` directly (`overlays.rs` queue drawer & now playing, `player_bar.rs` seek hover, `shell.rs` notch button hover, `icons.rs` EQ settle).
3. **Track rows (`src/ui/track_row.rs`)**: `render_track_row_core` painted the hover/active background onto the full `row_rect` without vertical inset, and left `item_spacing.x` inherited instead of explicitly setting `12px` between artwork and text.
4. **Vertical scrollbar root cause (`src/ui/theme.rs` + `egui-0.31.1`)**: `ScrollStyle::floating()` had `foreground_color = false`, causing `egui`'s `ScrollArea` to paint the scrollbar handle using `widgets.*.bg_fill` (`surface_container_high` `#2B2621` brown / `primary_container` `#54290E` dark orange) instead of `fg_stroke.color` (`on_surface` `#F3ECE6` soft white).
5. **Bottom Player Bar (`src/ui/player_bar.rs`)**: Used `16px` horizontal padding, uncapped left title/artist width, solid `theme.primary` Play/Pause rounded square (`play_morph_t`), `52x30` filled Queue pill, and `primary_container` / `secondary_container` filled icon backgrounds.
6. **Top Bar (`src/ui/shell.rs`, `src/app.rs`)**: `TopBottomPanel::top` cut off cleanly above `CentralPanel`'s `(20, 14)` margin with no vertical gradient fade band.
7. **Uniform `arrive.rs` float-in (`src/ui/arrive.rs`, `src/app.rs`, views)**: `FADE = 0.56`, `STEP = 0.045`, mixed `12.0`/`14.0`/`16.0` rises; `arrive::page()` cleared `groups` without clearing `settled` (so revisited tabs never replayed); `ViewKey` lacked `search_gen`; Search Section 1 and Artist Page header lacked `arrive::group` + `arrive::item`.
8. **Search `Nghệ sĩ` & `default_avatar` (`src/ui/search_view.rs`, `src/ui/artwork.rs`)**: No `default_avatar` URL detection; `render_artists_shelf` used `124x168` cards where content clipped near the bottom.

## Modified Files
- `src/ui/theme.rs` — Added `ease_out_cubic` + `anim_bool_timed`; fixed `ScrollStyle::floating()` (`foreground_color = true`, `bar_width = 8.0`, `floating_width = 2.5`, `handle_min_length = 36.0`, margins `4.0`, opacities `0.0/0.35/0.65`) + unit tests.
- `src/ui/overlays.rs` — Replaced concentric circles with `now_playing_wash_mesh` (`<= 18%` tint alpha), added `12px` rounded art with drop shadow, switched Queue Drawer & Now Playing slides to `anim_bool_timed`, and added wash tint unit test.
- `src/ui/icons.rs` — Switched EQ settle animation to `anim_bool_timed` and added `paint_user_silhouette_icon` for circular avatar fallbacks.
- `src/ui/shell.rs` — Switched notch window button hover animation to `anim_bool_timed`; added `TOP_FADE_BAND_H` (`18.0`) + `top_fade_band_mesh` and unit test.
- `src/ui/player_bar.rs` — Added `24px` edge padding, `280px` max left text width, `anim_bool_timed` seek hover, and borderless monochrome white transport/queue/NP icons with `Color32::from_white_alpha(24)` hover circles (removing `play_morph_t`, orange Play square, and Queue pill).
- `src/ui/track_row.rs` — Added `row_pill_rect` (`1.5px` vertical inset) preventing adjacent hover/active overlap, set explicit `12px` artwork-to-text spacing, standardized `arrive::RISE`, and added `adjacent_row_pills_never_overlap` unit test.
- `src/ui/arrive.rs` — Set `FADE = 0.48`, `STEP = 0.04`, `RISE = 14.0`, cleared `settled` in `page()` for clean per-tab replay, and added `page_reset_replays_settled_groups_on_tab_switch` unit test.
- `src/ui/artwork.rs` — Added `is_default_avatar_url`, `paint_avatar` (dark tonal circle + `paint_user_silhouette_icon` fallback), and `default_avatar_urls_are_detected` unit test.
- `src/ui/home_explore.rs` — Standardized `arrive::RISE`, wrapped Artist Page header in `arrive::group` + `arrive::item`, and switched Artist Page avatar to `paint_avatar`.
- `src/ui/views.rs` — Standardized `arrive::RISE` across Library highlight cards and history rows.
- `src/ui/settings_view.rs` — Standardized `arrive::RISE` across all Settings cards.
- `src/ui/search_view.rs` — Wrapped Section 1 (`Kết quả hàng đầu` + `Bài hát nổi bật`) in `arrive::group` + `arrive::item`, standardized `arrive::RISE`, switched `Nghệ sĩ` shelf to `paint_avatar`, and increased artist card height from `168px` to `184px` (`12px` vertical inner padding).
- `src/app.rs` — Removed `play_morph_t` / `play_morph_active` / `last_frame_at`, added `search_gen` to `ViewKey`, and painted `top_fade_band_mesh` at the top of `CentralPanel`.

## Verification Log
- **Static audits**:
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - `egui::Slider` in `src/`: **0** matches
  - Rendered Unicode icon/tofu glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches
- **`cargo test --quiet`**: **PASS** (**114 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 53 passed)
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings)
- **`cargo build --release`**: **PASS** (exit 0 in `35.82s`, `target\release\bong.exe` = `9,976,320` bytes / `9.51 MiB`)
- **Live Windows 11 Release Smoke Probe (`target\release\bong.exe`, clean temp `LOCALAPPDATA`, `RUST_LOG=bong=info`)**:
  - `NV_DLL_COUNT=0`, `D3DCOMPILER_COUNT=0`
  - At 4s: `PrivateWS=30.51 MiB`, `WS=70.59 MiB`, `Commit=55.29 MiB`
  - At 6s: `PrivateWS=30.51 MiB`, `WS=70.59 MiB`, `Commit=55.29 MiB`, **`CpuDelta_4_6s=0s`** (`0%` CPU)
  - At 9s: `PrivateWS=30.51 MiB`, `WS=70.59 MiB`, `Commit=55.29 MiB`, `CpuDelta_6_9s=0.0312s`
- **Commit hash**: `d146c0f` (implementation on `feat/wave3-ui-rewrite`)

## Notes
- `deepen-on-scroll` for the top fade band was skipped (`shortcut:` comment in `src/app.rs` because views do not expose scroll offsets).
- `impeccable`'s web launcher (`context`/`shot`) was skipped because `bong` is a native `egui` desktop app.
- All edits were made sequentially in-session rather than via parallel subagents to avoid write collisions on shared `src/app.rs` and `src/ui/theme.rs`.
- A stale `bong.exe` process (`PID 14608`) holding the release binary file lock was stopped before running `cargo build --release`.
