# Progress — Wave 4B-5 (`prom4b5.md`)

- **Status:** `COMPLETED`
- **Branch:** `feat/wave4a-preset-engine-fonts` (worktree `execute_prompt_prom4a`, not merged to `main`)
- **Base Commit:** `d49ae08` (after Wave 4B-4 `143a223`)
- **Code Commit:** `5895ebb` (`feat(ui): Wave 4B-5 1:1 ytm-rs Classic visual & UX parity lock`)

## Checklist

- [x] **1. `lucide.ttf` Icon Font & Player Bar Proportions:** Verified `assets/fonts/lucide.ttf` (`21,976` bytes) + `LICENSE-lucide.txt`, `FontFamily::Name("icons")` in `src/ui/fonts.rs`, Lucide codepoints + SVG `IconKey::Reload` in `src/ui/classic/vector.rs`, and exact `ytm-rs` Player Bar proportions (`46px` play circle, `22px` prev/next, `18px` shuffle/repeat/heart/`⋮`/right controls in `34px` hitboxes).
- [x] **2. 5-Weight Vietnamese `Inter` Fonts:** Verified `Inter-Light`, `Inter-Regular`, `Inter-Medium`, `Inter-SemiBold`, `Inter-ExtraBold` + `LICENSE-inter.txt` (`Inter-Bold.ttf` deleted); registered `"regular"` alongside `"light"`, `"medium"`, `"semibold"`, `"bold"`, `"display"`, `"extrabold"` with `inter_*` Vietnamese fallback chains in `src/ui/fonts.rs`.
- [x] **3. Queue History & `index` Preservation:** Full `state.queue` retained in Queue Drawer and Now Playing `Tiếp theo`; clicking unselected rows dispatches `play_queue_index` without slicing earlier tracks; clicking active row toggles Play/Pause; `Better-YTM` `4px` left bar & `Apple Music Refine` accent title apply at any index; `should_autoscroll_queue` triggers only on `(queue_index, current_track_id)` changes; regression tests added in `src/ui/classic/queue.rs` and `src/app.rs`.
- [x] **4. Queue Bottom Clearance (Docked + Floating `Refine` Fade):** Docked presets reserve `bar_height()` cleanly above bottom bar; floating pill presets (`Apple Music Refine`, `Better-YTM`, `Clarity`) extend smoothly to bottom with 8-stop `smooth_vgradient` bottom fade (`bar_height() + 20.0`) + `bar_height() + 18.0` scroll padding while keeping the centered pill unclipped on top.
- [x] **5. Titlebar (`- □ ×`) Alignment & Top Bar `< >` Cleanup:** Classic caption buttons normalized to `32px` height (`CLASSIC_BTN_H`) matching `NOTCH_H`; Queue header offsets below `buttons_rect.bottom() + 8.0` only when overlapping; removed `< >` Back/Forward buttons and wired `34px` Reload (`↻`) button via `ViewsActions::reload_page` across all views.
- [x] **6. `Apple Music Refine` `under_top` Floating Search Capsule & 8-Preset JSON Parity:** `Apple Music Refine` uses `under_top = true`, `page_top_inset = 72.0`, translucent `unorm_black(0.88)` + `1px` `unorm_white(0.08)` search capsule (`capsule_px = 1400`, `radius = 27`, `max_px = 720`, transparent borderless inner input `search_alpha = 0`, `search_radius = 100`), `bar_layout = song_middle`, `bar_height = 60`, `bar_radius = 50`, `bar_margin = [14, 20]`, `bar_color = #1e1e1e`, `bar_alpha = 0.85`, `all_bold = true`; added exact `Better-YTM`, `Spicy`, and `Clarity` JSON fields (`cover_controls`, `cover_progress`, `cover_buttons`, `cover_play_px`, `cover_play_bare`, `top_bar_band`).
- [x] **7. Now Playing Cover Hover Transport:** Hovering cover art smoothly fades in dark scrim + centered Play/Pause (`cover_play_px * 0.49`) + preset-driven `±74px` circular `|<` / `>|` buttons (`Better-YTM`, `Spicy`) + bottom progress strip on `Spicy`; zero buttons below artist name across all 8 presets.
- [x] **8. Horizontal Shelf Full-Width Alignment:** Removed `whole_card_shelf_viewport` clipping in `render_card_shelf` and set `scrollbar_width = 6.0` + `content_margin` right `16px` so shelves extend cleanly to the scrollbar edge.
- [x] **9. Bare Resting `<` `>` Shelf Chevrons:** `stepper_circle_button` renders bare `18px` Lucide chevrons at rest with zero background fill and circular `unorm_ink(is_light, 0.10)` fill on hover only.
- [x] **10. `Spicy` Translucent `top_fade_band` (`[0.35, 64]`) & `162 -> 119` Test Audit:** `Spicy` paints `smooth_vgradient(unorm_black(0.35 * on) -> TRANSPARENT)` over `64px` (no opaque black strip). Audited `dd61119..143a223`: `162 -> 119` resulted from Wave 4B-4 consolidating legacy `ui/{theme,overlays,skeleton,track_row,home_explore,views}.rs` into `ui/classic/*` (68 legacy tests removed, 25 new tests added); restored key behavioral tests across `preset.rs`, `chrome.rs`, `player_bar.rs`, `queue.rs`, `now_playing.rs`, `icons.rs`, `widgets.rs`, `toast.rs`, and `state.rs` plus Wave 4B-5 regression tests (`136` total tests passing).

## Verification Log

- `cargo test --quiet`: **PASS** — `62` lib + `74` bin = **136 passed**, `0` failed, `0` ignored.
- `cargo clippy --all-targets -- -D warnings`: **PASS** — `0` warnings, exit code `0`.
- `cargo build --release`: **PASS** — `target\release\bong.exe` = `11,985,920` bytes (`11.431 MiB`, within `<= 12 MiB` ceiling).
- `/ponytail-review`: Executed on `git diff`; fixed 3 lean/correctness items in `src/ui/classic/chrome.rs` (extracted shared `render_reload_button`, eliminated `drag_left_rect` / `drag_above` overlap in capsule mode, removed single-caller `top_fade_band_mesh` wrapper) and verified zero UNORM (`from_white_alpha`) or forbidden-path edits (`src/audio/`, `src/sc_api/`, `src/db/`, `src/models.rs`, `src/renderer/` untouched).
- Code Commit Hash: `5895ebb`
