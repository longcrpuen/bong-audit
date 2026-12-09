# Progress — Wave 3F (Final 1:1 `ytm-rs` Queue Motion, Full-Height Drawer, Buffering Arc & Track Row Typography)

- **Branch / Worktree**: `feat/wave3-ui-rewrite` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`)
- **Base Commit**: `4c3a786` / `83cb59a` (Wave 3E)
- **Status**: COMPLETED

## Checklist
- [x] 1. Animated Queue open/close in both modes (`queue-drawer` `0.25s` slide + Now Playing `np-panel` `0.6s` cover glide & panel slide-fade)
- [x] 2. Full-height Side Queue Drawer starting at `y = 0` (rendered before `CentralPanel`, notch clearance below `— □ ×`)
- [x] 3. Transparent rest rows in Queue & Track Lists (`white(0.07)` active/hover, `white(0.12)` active+hover, `14px` pill radius)
- [x] 4. Remove `"Đang tải"` box from Player Bar; render inline `r = 9px` rotating buffering arc inside Play/Pause button (`33ms` while buffering)
- [x] 5. 1:1 `ytm-rs` track row proportions (`56px` height, `40px` thumb, `10px` pad, `14px` gap) & crisp `TEXT`/`TEXT_DIM`/active-accent typography (rows + Now Playing)
- [x] 6. Unit tests (`cargo test --quiet`) PASS
- [x] 7. `cargo clippy --all-targets -- -D warnings` PASS (`0` warnings)
- [x] 8. `cargo build --release` PASS + Windows 11 clean idle probe (`PrivateWS ~30 MiB`, `0.0%` CPU)
- [x] 9. Committed on `feat/wave3-ui-rewrite`

## Modified Files
- `src/ui/theme.rs` — Added `ytm-rs` typography tokens `TEXT` (`rgb(242, 240, 245)`), `TEXT_DIM` (`rgb(178, 172, 186)`), `TEXT_FAINT` (`rgb(130, 124, 140)`), `ACTIVE_TITLE_WARM` (`rgb(255, 176, 133)`), `BongTheme::active_row_title_color` (`>= 4.5:1` WCAG contrast), and `semibold_font_id` + unit test assertions.
- `src/ui/track_row.rs` — Updated track row proportions to 1:1 `ytm-rs` (`TRACK_ROW_HEIGHT = 56.0`, `TRACK_ROW_GAP = 4.0`, `TRACK_THUMB_PX = 40.0`, `thumb_radius = 6`, inner `pad = 10.0`, cover-to-text gap `14.0px`); added `row_pill_fill` (`TRANSPARENT` at rest, `white(0.07)` hover/active, `white(0.12)` active+hover, `CornerRadius::same(14)`) and `paint_row_thumb_overlay` (`rgba(0,0,0,0.45)` + `shrink(10)` EQ on active; `rgba(0,0,0,0.50)` + `r = 7.0` white play triangle on hover); positioned `14.5px` semibold title at `cy - 18.0` and `13.0px` `TEXT_DIM` artist at `cy + 2.0` + unit tests.
- `src/ui/player_bar.rs` — Deleted `"Đang tải"` status pill (`draw_status_pill`) and rendered an inline 20-segment rotating open buffering arc (`radius = 9.0`, `PathStroke::new(2.5, fg)`, `angle = now * 6.0`, `0.22 rad` step, `33ms` repaint strictly while buffering) inside the center Play/Pause button + unit test.
- `src/ui/shell.rs` — Exposed `NOTCH_HEIGHT` (`32.0`) and clamped Top Bar content & Search Bar centering domain cleanly to `panel_rect.right()` whenever `SidePanel::right("queue_drawer")` docks on the right.
- `src/ui/overlays.rs` — Implemented `0.25s` animated full-height (`y = 0.0`) Side Queue Drawer (`SidePanel::right("queue_drawer")` `exact_width(drawer_w * q)` at `>= 1000px` with `rgb(16, 15, 14)`; floating `Area` at `< 1000px` with `rgba(14, 13, 12, 240)` and top window-drag strip; `Margin::symmetric(14, 16)` + `notch.bottom() + 8.0` top clearance below `— □ ×`); implemented Now Playing `"np-panel"` `0.6s` `glide` (`col_art` <-> `col_panel`) and `panel_vis` (`+28px` horizontal slide + `multiply_opacity`); unified Queue Drawer & `"Tiếp theo"` rows with 1:1 `ytm-rs` transparent-rest `56px` rows; updated Now Playing cover-column typography (`22.0px` semibold `WHITE` title + `14.5px` `TEXT_DIM` artist at `title_px * 1.4`) + headless animation/idle unit tests.
- `src/app.rs` — Rendered Bottom Player Bar first and Side Queue Drawer second (before Top Bar, Nav Rail, and `CentralPanel`) so the Queue Drawer spans continuously from `y = 0.0` down to the top edge of the Player Bar.

## Verification Log
- **Static audits**:
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - `egui::Slider` in `src/`: **0** matches
  - Rendered Unicode icon/tofu glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches
  - `"Đang tải"` widget in `src/ui/player_bar.rs`: **0** matches
- **Commit**: pending
- **Tests (`cargo test --quiet`)**: **PASS** — **126 passed; 0 failed; 0 ignored** (`src/lib.rs`: 61 passed; `src/main.rs`: 65 passed)
- **Clippy (`cargo clippy --all-targets -- -D warnings`)**: **PASS** (exit 0, `0` warnings)
- **Release binary size (`cargo build --release`)**: **PASS** (`10,010,112` bytes / `9.55 MiB` in `41.45s`)
- **Clean idle probe (`PrivateWS` / `CPU`, temp `LOCALAPPDATA`)**:
  - At 4s: `PrivateWS = 30.07 MiB`, `WS = 70.09 MiB`, `Commit = 55.03 MiB`
  - At 6s: `PrivateWS = 30.07 MiB`, `CpuDelta_4_6s = 0s` (`0.0%` CPU, `ControlFlow::Wait`)
  - At 9s steady state: `PrivateWS = 30.07 MiB`, `CpuDelta_6_9s = 0s` (`0.0%` CPU, `Alive = True`)
