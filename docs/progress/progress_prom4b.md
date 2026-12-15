# Progress — Wave 4B (`prom4b.md`)

- **Branch / Worktree**: `feat/wave4a-preset-engine-fonts` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`)
- **Status**: `DONE`
- **Last Updated**: `2026-12-09`

## Checklist

- [x] **1. Full-Bleed Topbar & 1:1 `ytm-rs` Sidebar**
  - [x] Remove opaque black Topbar strip; extend Sidebar + Main Content to `y = 0` (`render_nav_rail`, `render_floating_search_header`, `render_window_controls`, top scroll-fade scrim only when vertical scroll `> 8.0 px`)
  - [x] Pin `Cài đặt` to bottom of Sidebar; neutral active pill; honor `Glass` / `Transparent` / `Solid`
- [x] **2. Fix Active Playing Card Contrast (`home_explore.rs`, `search_view.rs`)**
  - [x] Remove opaque accent fill on playing card; keep crisp `>= 7:1` title contrast + subtle `1px` border & EQ badge
- [x] **3. Fix Floating Player Bar Double-Frame (`player_bar.rs`, `app.rs`)**
  - [x] Eliminate docked bottom panel when `player_bar_floating == true`; add scroll bottom spacer (`bar_height + bar_margin_y + 12.0`)
- [x] **4. Fix Preset Card Grid Overlap (`settings_view.rs`)**
  - [x] Row-chunked grid (`gap = 16px`, `min 210px`), inset focus/selected ring (`StrokeKind::Inside`), zero card overlap, upgraded mini-previews
- [x] **5. 12 Layout-Distinct Classic Presets (no M3E)**
  - [x] Floating (4): `Apple Music Refine`, `AppleTify`, `Better-YTM`, `Clarity`
  - [x] Docked (8): `ytm-rs`, `Classic`, `Apple Music`, `Fluent`, `Spinning Record`, `Minimal`, `Darky`, `Lucid`
  - [x] Real layout switching: `Standard` / `SongMiddle` / `SongLeft`, `TopEdge` / `BottomEdge` / `AboveTransport`, `Filled` / `Ghost` / `Bare` play button, `Glass` / `Transparent` / `Solid` sidebar
- [x] **6. Background Sync Scope (`sync_page_bg`, default `false`) & Smooth First-Play Crossfade (`0.55s`)**
- [x] **7. Theme-Synced Queue Drawer + `ease_out_cubic` (`0.30s`) Deceleration Animation**
- [x] **8. Way B — Lightweight Pure-`egui` Radial Theme Transition Ripple (`0.42s`, 0 MB RAM, 0% idle CPU)**
- [x] **9. Verification & Release Build**
  - [x] `cargo test --quiet` (`61 lib + 89 bin = 150 passed, 0 failed`)
  - [x] `cargo clippy --all-targets -- -D warnings` (`PASS, 0 warnings`)
  - [x] `cargo build --release` (`11,938,304` bytes / `11.39 MiB <= 12 MiB`, `target/` kept warm)
  - [x] Clean commit on `feat/wave4a-preset-engine-fonts`

## Execution Log

- **Implementation Commit**: `bd2241e` (`feat/wave4a-preset-engine-fonts`)
- **Tests**: `cargo test --quiet` — `61 + 89 = 150 passed, 0 failed` (0 compiler warnings).
- **Clippy**: `cargo clippy --all-targets -- -D warnings` — `PASS (0 warnings)`.
- **Release binary**: `target\release\bong.exe` = `11,938,304` bytes (`11.39 MiB`, limit `<= 12 MiB`). Existing running `bong.exe` (PID `10132`) was preserved by renaming to `target\release\bong.prev.exe` prior to linking.
- **Target directory**: Kept warm (`cargo clean` not run).
- **Changed Files**: `src/app.rs`, `src/ui/home_explore.rs`, `src/ui/mod.rs`, `src/ui/overlays.rs`, `src/ui/player_bar.rs`, `src/ui/preset.rs`, `src/ui/search_bar.rs`, `src/ui/search_view.rs`, `src/ui/settings_view.rs`, `src/ui/shell.rs`, `src/ui/theme.rs`, `src/ui/views.rs`, `docs/progress/progress_prom4b.md`.
