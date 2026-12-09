# Progress — Wave 3E Final 10% Classic Perfection (`prom3e`)

- **Branch**: `feat/wave3-ui-rewrite`
- **Status**: COMPLETED
- **Last Updated**: 2026-12-09

## Execution Plan
- [x] Fix #1 & #2 — Full-bleed Now Playing up to `y = 0` (top-left `v` close + top-right notch) + `0.45s` `ease_in_out` crossfade for background wash color & album cover
- [x] Fix #3 & #4 — Strict 2-mode Queue (`queue_open && !now_playing_open`, borderless integrated `"Tiếp theo"` with `Auto-Vibe` + right scrollbar padding + toggle centering) + auto-close Now Playing on `Ctrl+K` / Search / Artist / Tab switch
- [x] Fix #5, #6, #7, #8 — Larger `18–19px` Hearts, dead-center capped Toast, fix Shuffle hover stray diagonal lines, crisp neutral white `9px` scrollbar handle
- [x] Verify — Unit tests, `cargo test --quiet`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, live `0%` idle CPU probe, commit

## Modified Files
- `src/ui/shell.rs` — Promoted the top-right `— □ ×` window control notch (`0.42` black `NOTCH_FILL` + concave top-left fillet) to `Order::Foreground` (`layer_painter` + hit-test `Area`) so it floats and blends seamlessly over full-bleed Now Playing at `y = 0.0`; exposed `NOTCH_TOTAL_W`, `lerp_color`, and `handle_drag_response`.
- `src/ui/overlays.rs` — Made `render_now_playing_overlay` full-bleed up to `screen.top()` (`y = 0.0`) with top-left translucent `v` close pill and top empty window-drag strip; added `NowPlayingTransition` (`prev_track_id`, `prev_accent`, `prev_cover_url`, `art_changed_time`) for `0.45s` `ease_in_out` background wash + album cover crossfade settling to `0 Hz` once `blend >= 1.0`; redesigned integrated `"Tiếp theo"` column without heavy card box, added header `Auto-Vibe` toggle, `14px` right `ScrollArea` padding, and horizontal centering when `np_queue_open == false`; increased Now Playing Heart to `18.0px`; anchored `render_toast` strictly dead-center on `screen.center().x` at `y = screen.bottom() - player_bar_h - 16.0` (`Align2::CENTER_BOTTOM`) capped to `(screen.width() * 0.55).clamp(280.0, 520.0)` with single-line ellipsis truncation + unit tests.
- `src/app.rs` — Added `np_queue_open` (default `true`) and `np_transition`; enforced strict 2-mode Queue (`queue_drawer_open && !now_playing_open`, routing Player Bar Queue toggle between side `Hàng đợi` and integrated `"Tiếp theo"`); dismissed active row menus and unfocused Search when opening Now Playing; auto-closed Now Playing immediately on `Ctrl+K` (while focusing Search), search submit, artist navigation, and tab switches + unit test.
- `src/ui/icons.rs` — Upgraded `paint_heart_icon` to smooth `C1` cubic-Bézier dual-convex-half filled & `~1.8px`-stroked outline silhouette preserving `600ms` `UnlikeHold`; switched circular `icon_only_button` hovers to `circle_filled` (eliminating fractional-DPI rounded-rect corner-fold diagonal lines) and rewrote `paint_shuffle_icon` as 4 connected bounded `PathShape::line` polylines + bounding-box & convexity unit tests.
- `src/ui/player_bar.rs` — Increased Bottom Player Bar borderless Heart icon size to `19.0px` (`30x30` slot).
- `src/ui/track_row.rs` — Increased track row borderless Heart icon size to `18.0px` and added `close_active_row_menu`.
- `src/ui/search_view.rs` — Increased Search `Kết quả hàng đầu` borderless Heart icon size to `18.0px`.
- `src/ui/theme.rs` — Switched floating vertical scrollbar handle to crisp neutral white `Color32::from_rgb(245, 245, 245)` across all widget states with `bar_width = 9.0`, `floating_width = 2.5`, `active_handle_opacity = 0.40`, `interact_handle_opacity = 0.72`, `dormant_handle_opacity = 0.0` + updated theme unit test.

## Verification Log
- **Static audits**:
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - `egui::Slider` in `src/`: **0** matches
  - Rendered Unicode icon/tofu glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches
- **`cargo test --quiet`**: **PASS** (**122 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 61 passed)
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings)
- **`cargo build --release`**: **PASS** (exit 0 in `45.81s`, `target\release\bong.exe` = `10,004,992` bytes / `9.54 MiB`)
- **Live Windows 11 Release Smoke Probe (`target\release\bong.exe`, clean temp `LOCALAPPDATA`)**:
  - At 4s: `PrivateWS = 29.91 MiB`, `WS = 76.21 MiB`, `Commit = 54.81 MiB`
  - At 6s: `PrivateWS = 29.91 MiB`, `CpuDelta_4_6s = 0.0156s` (`0.0%` idle CPU, `ControlFlow::Wait`)
  - At 9s steady state: `PrivateWS = 29.91 MiB`, `CpuDelta_6_9s = 0.0156s` (`0.0%` idle CPU, `Alive = True`)
- **Commit hash**: `4c3a786` (implementation on `feat/wave3-ui-rewrite`)
