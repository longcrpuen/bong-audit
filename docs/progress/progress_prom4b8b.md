# Progress — Wave 4B-8b (Panel-Rect GPU Blur, Zero-Jank Drift, 1:1 Light Mode, Full Hovers & Now Playing `⋯` Related Pill)

- **Status:** `COMPLETED`
- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Worktree:** `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Base Commit:** `b8df2b9` (Wave 4B-8 `COMPLETED`)
- **Code Commit:** `eb471f2`

## Checklist

- [x] **R1 — Panel-Rect GPU Blur & Zero-Jank Background Drift:**
  - [x] Panel-rect-only `CopySubresourceRegion` + halo clamp (`GlassSubrect` + `compute_glass_subrect`) in `src/renderer/d3d11.rs`, removed `texture_scene_bump` to isolate cached glass from thumbnail uploads & `12 Hz` equalizer ticks, throttled skeleton shimmer repaints (`SKELETON_REPAINT_INTERVAL = 66ms`) in `src/ui/classic/widgets.rs`.
  - [x] Monotonic `bg_time: f64` via `advance_bg_time` in `src/ui/classic/backdrop.rs`, `chrome.rs`, and `mod.rs` with zero `% TAU` wrap jump (`bg_time_advances_monotonically_without_wrap_jump`, `drift_lobe_center_is_continuous_across_tau_boundaries_and_long_durations`).
- [x] **R2 — Full 1:1 Light Mode Parity Across All 5 Presets:**
  - [x] Bypassed dark `bar_color`/`menu_color` & dark frosted glass on `top_bar`/`player_bar` when `is_light == true`.
  - [x] `solid_light` (`#F3F3F3` on `Fluent`) / `derived_light(dark)` (`243 + c*9/255`), `#16141A` / `#56525E` / `#7C7684` inks, inverted `"white"` controls & WCAG `>= 3.0` `deepen_for_light` accents; Now Playing Fullscreen kept dark over cover art via `dark_for_now_playing()`.
- [x] **R3 — Frameless Outer Queue & Larger Balanced `Trash` / `×` Icons:**
  - [x] Removed docked (`width >= 1000px`) Outer Queue box background and left divider in `src/ui/classic/queue.rs` (`queue_drawer_surface(theme, false)` returns transparent fill & `Stroke::NONE`).
  - [x] Upsized `Trash` (`18.5px`) & `×` (`19.0px`) icons in `32x32px` hitboxes centered with `20px Bold` `"Hàng đợi"` (`header_h = 34.0`).
- [x] **R4 — Fix Square Card Hover Bug & Comprehensive 5-Preset Hover Overhaul:**
  - [x] Locked title + artist strictly below `art_slot` in `render_square_track_card_ex` via `ui.new_child` over fixed `meta_rect` (zero vertical jump on hover, fixed lavender `CardPlayStyle` colors).
  - [x] Hover elevation/scaling across all 5 presets (`Better-YTM` `1.02x` inset row scale + `5px` horizontal inset + thumb zoom + `1px` rim; `Apple Music Refine`, `Spicy`, `Clarity`, `Fluent` hover polish & `CircleWhiteBlack` Light Mode inversion).
- [x] **R5 — Now Playing Top-Right Collapsible `⋯` Pill (`Tiếp theo` | `Liên quan` | Fullscreen):**
  - [x] Rest state shows compact `⋯` left of `- □ ×`; pointer near `⋯` (or keyboard focus) slides out `Tiếp theo | Liên quan | Fullscreen` (`0.2s`), styled per preset.
  - [x] `Liên quan` panel renders `"Có thể bạn cũng thích"` (reusing `fetch_related_tracks` + FIFO-16 `np_related_cache` deduplicated/excluding seed track) and `"Thêm từ [Nghệ sĩ]"` from local in-memory tracks, sharing `render_np_track_list_rows`.
- [x] **Verification & Review:**
  - [x] `cargo test --quiet` — PASS (`62` lib + `92` bin, `0` failed)
  - [x] `cargo clippy --all-targets -- -D warnings` — `0` warnings
  - [x] `cargo build --release` — `target\release\bong.exe` = `11.25 MiB` (`11793920` bytes <= `12 MiB`)
  - [x] `/ponytail-review` clean & committed on `feat/wave4a-preset-engine-fonts`

## Verification Log

- **Commands run after final code edit (`eb471f2`):**
  - `cargo test --quiet` -> exit `0` (`62 passed; 0 failed` lib tests, `92 passed; 0 failed` bin tests)
  - `cargo clippy --all-targets -- -D warnings` -> exit `0` (`0` warnings)
  - `cargo build --release` -> exit `0`; `target\release\bong.exe` = `11,793,920` bytes (`11.25 MiB` <= `12 MiB`)
- **`/ponytail-review` summary:**
  - Zero `src/audio/` edits; zero `Color32::from_white_alpha` or new `Color32::from_rgba_unmultiplied` calls introduced; all new `.expect(...)` calls confined to `#[cfg(test)]`.
  - Fixed Light Mode queued-row contrast test (`drawer_bg` uses `theme.surface` in Light Mode for frameless queue), `Color32::PLACEHOLDER` galley tint + left-to-right chip order (`Tiếp theo | Liên quan | Fullscreen`) in `render_np_top_right_pill`, shared `render_np_track_list_rows` helper in `render_related_panel`, and seed-exclusion/dedup in `insert_np_related_cache`.
  - **Not checked interactively:** Live Windows 11 GUI/D3D11 visual verification (verified headlessly via `egui` unit tests, `d3d11` unit tests, clippy, and release build; automated test suites pass on all targets).
