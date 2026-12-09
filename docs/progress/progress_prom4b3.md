# Progress — Wave 4B-3 (`prom4b3.md`)

- **Branch**: `feat/wave4a-preset-engine-fonts`
- **Worktree**: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Status**: `DONE`

## Checklist

- [x] 1. Native `page_bg` per preset (`Same`/`Static`/`Solid`) + cached `32×32` blurred cover texture backdrop (`~4 KB` VRAM, `0.0%` CPU, `bg_saturation`)
- [x] 2. Visible `Mesh Drift` audit & polish (`<= 25–30 FPS` when playing & visible, `0.0%` idle CPU when paused/minimized)
- [x] 3. Queue Drawer `Stroke::NONE` + `Better-YTM` `bar_np_no_edge = true` + subtle `white(0.05..=0.06)` borders on floating/glass bars
- [x] 4. `Apple Music Refine` `bar_margin = [14, 20]` (`bottom = 20px`), soft floating drop shadow (`[10, 40, 0.5]`), remove gray title card box in normal Now Playing
- [x] 5. `Spicy` remove duplicate `cover_controls` + `cover_progress` in normal Now Playing & standardize all 8 presets' Now Playing titles (`Spinning Record` `show_title = false`)
- [x] 6. Sidebar nav items & `Cài đặt` full inner width with symmetric `12px` left/right padding
- [x] 7. Core Audio perceptual cubic volume curve `volume_to_gain(v) = v³` (`v <= 0.005 -> 0.0`) + unit test
- [x] 8. `cargo test --quiet`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release` (size `<= 12 MiB`) & commit on `feat/wave4a-preset-engine-fonts`

## Execution Log

- Tests: `cargo test --quiet` 62 lib + 100 bin passed, 0 failed.
- `cargo clippy --all-targets -- -D warnings`: 0 warnings.
- `cargo build --release`: PASS, `bong.exe` = 11,945,472 bytes (<= 12 MiB).
- New: `src/ui/backdrop.rs` (32x32 blur+saturation, cached per cover/saturation key, drift UV); `PageBg`/`TitleAlign` + per-preset page_bg/title/shadow fields; `volume_to_gain` (v^3) in `src/audio/mixer.rs`.
- Mesh Drift root cause: guard required `sync_page_bg` (default off), so it never ran; now follows page_bg/NP, 0.45 rad/s, +-16% glows, repaint 34 ms only when playing+visible.
- Note: backdrop swaps abruptly on track change (no crossfade); not visually verified in a live run.
- Commit: see `git log -1`.

