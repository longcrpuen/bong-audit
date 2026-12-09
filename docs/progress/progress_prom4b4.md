# Progress — Wave 4B-4 (`prom4b4.md`)

- **Branch**: `feat/wave4a-preset-engine-fonts`
- **Worktree**: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Status**: `COMPLETED`

## Checklist

- [x] 1. Complete `ThemeFamily::Classic` isolation under `src/ui/classic/` (`UiShell` boundary, `BongApp` decoupled)
- [x] 2. Global UNORM premultiplied alpha fix (`unorm_white`/`unorm_black`/`unorm_tint`), eradicate unwanted card/row/bar/search borders, fix `Better-YTM` main-page `bar_alpha = 0.94` & Light-mode Queue row fill
- [x] 3. Fix Bug 1: Search Bar never disappears on track switch / settle frame (`sheet_visible` decoupled from `blend < 1.0`, feedback loop removed)
- [x] 4. Fix Bug 2: Top horizontal shelf (`Nghe gần đây` / `Nổi bật gần đây`) never disappears on tab return (`arrive` Y-only check, `wheel_glide.clear()`, full `ScrollArea` + shelf reset)
- [x] 5. Dual-texture `32×32` backdrop crossfade (first track + track switch + preset switch), `Apple Music Refine` near-black main page, exact `ytm-rs` default colors (zero `#F28B50`/`#886A58` fallbacks)
- [x] 6. Per-preset `RowLook` (`Better-YTM` `4px` left bar, `Refine` accent playing title) & `QueueLook` + drag-resizable persisted Queue Drawer (`260..=520px`)
- [x] 7. Remove 3 redundant circular buttons in Now Playing across all 8 presets, add Player Bar `⋮` menu, fix `volume <= 0.005` mute icon threshold
- [x] 8. Collapsed Sidebar hamburger & nav icons strictly centered on `rail_rect.center().x`
- [x] 9. Zero-dependency SVG vector icon engine (`classic/vector.rs`) replacing rough hand-drawn icons (proper Gear for `Cài đặt`, Speaker Mute/Low/High, Heart, `⋮`, per-preset Queue icons)
- [x] 10. 4-weight typography fix (`display_font_id = 700 Bold`, fallback chains, replace silent `400` `.strong()` / `Proportional` labels)
- [x] 11. `/ponytail-review`, `cargo test --quiet`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release` (`<= 12 MiB`) & commit on `feat/wave4a-preset-engine-fonts`

## Execution Log

- **Implementation commit**: `143a223` on branch `feat/wave4a-preset-engine-fonts` (`38 files changed, 11692 insertions(+), 12753 deletions(-)`).
- **Tests (`cargo test --quiet`)**: `119 passed, 0 failed, 0 ignored` (`62` lib unit tests + `57` bin tests, run cleanly after final code edit).
- **Clippy (`cargo clippy --all-targets -- -D warnings`)**: PASS with `0 warnings`.
- **Release build (`cargo build --release`)**: PASS (`34.53s`), `target\release\bong.exe` = `12,024,320` bytes (`11.47 MiB` <= `12 MiB` budget). Note: stopped stale orphan worktree process PID `17568` (`target\release\bong.exe`) that was holding an OS file lock before relinking release binary.
- **`/ponytail-review` fixes applied prior to commit**:
  - Separated `ctx.data`, `ctx.load_texture`, and `ctx.data_mut` in `src/ui/classic/vector.rs::paint_icon` to prevent re-entrant `egui::Context` RwLock deadlock.
  - Added `.order(Order::Tooltip).fade_in(false).default_size(...)` to the Player Bar `⋮` popup `Area` so items paint immediately on open without Frame-0 fade-in invisibility.
  - Zeroed `egui::InputState::{smooth_scroll_delta, raw_scroll_delta}` inside `reset_vertical_scroll_state` alongside `State::default()` to stop residual wheel momentum (`~2.88px`) leaking into newly returned tabs.
  - Changed Queue Drawer left-edge resize to write config (`width_changed = true`) only on `drag_stopped()` instead of saving 60x/s while dragging.
  - Validated `open_external_url` with `reqwest::Url::parse` (requiring `http`/`https` scheme and `host_str().is_some()`).
