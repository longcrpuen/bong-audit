# Progress — Wave 4B-6 (`prom4b6.md`)

- **Status:** `COMPLETED`
- **Branch:** `feat/wave4a-preset-engine-fonts` (worktree `execute_prompt_prom4a`, not merged to `main`)
- **Base Commit:** `f96a9e9` (after Wave 4B-5 `5895ebb`)

## Checklist

- [x] **1. Prune to 5 Focused Classic Presets:** Removed `ytm-rs` default, `Spinning Record`, and `Minimal`; kept `Apple Music Refine`, `Better-YTM` (default fallback), `Spicy`, `Clarity`, `Fluent`; migrated saved legacy preset IDs cleanly; zero dead-code warnings.
- [x] **2. Global Typography & `all_bold`:** Wired `all_bold` across `regular`/`semibold`/`medium`/`light`/`Body`/`Small`/byline/timestamps (`Apple Music Refine` 100% bold); `Fluent` maps to Windows 11 `Segoe UI Variable` with `Inter` fallback; swept all raw `Proportional` / inconsistent labels across `src/ui/classic/*`.
- [x] **3. Play / Pause & Global Icon Sizing:** Fixed Player Bar Play/Pause glyph sizes (`pause_bars` `8.0 * play_scale`, `play_triangle` `8.5 * play_scale` inside `46.0 * play_scale` circle — never tiny on `Bare` or `Disc`); crisp large hollow Lucide `PLAY`/`PAUSE` on Now Playing cover hover; sibling sweep across all 5 presets.
- [x] **4. Thick Grabbable Floating Scrollbar:** Configured `ScrollStyle::floating()` (`bar_width = 10.0`, `floating_width = 4.0`, `floating_allocated_width = 0.0`, `bar_inner_margin = 4.0`, `bar_outer_margin = 2.0`, `handle_min_length = 28.0`; `egui 0.31.1` has no `fade` field) across all views including `Fluent`.
- [x] **5. Single-Row Top-Aligned Queue Header:** Moved `Auto-Vibe` to compact toggle row below header (like `ytm-rs` `Autoplay similar songs`); aligned `Hàng đợi` + trash/close icons on the same top horizontal band as `- □ ×` via `titlebar_right_gap` with zero wasted top strip.

## Verification Log

- `cargo test --quiet`: PASS (`62` lib + `77` bin = `139 passed; 0 failed; 0 ignored`)
- `cargo clippy --all-targets -- -D warnings`: PASS (0 warnings, exit 0)
- `cargo build --release`: PASS (`target\release\bong.exe` = `11,990,016` bytes / `11.43 MiB`, budget `<= 12 MiB` / `12,582,912` bytes; stopped locked worktree `bong.exe` PID before rebuild)
- `/ponytail-review`: PASS — mapped `BongTheme::display` to `"display"` (`Inter-ExtraBold`) across page headers while preserving `display_font_id` test compatibility, prioritized Windows Segoe Semibold in `SegoeUi` medium fallback chain, styled error banner `"Đóng"` button in `widgets.rs`, and added `260px` `classic_titlebar = true` assertions in `queue.rs`
- Final Commit Hash: `6d12506` (`feat(ui): Wave 4B-6 shared Classic foundation lock`)
