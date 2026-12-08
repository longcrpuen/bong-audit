# Progress — Wave 3D Final Classic Surgical Fixes (`prom3d`)

- **Branch**: `feat/wave3-ui-rewrite`
- **Status**: COMPLETED
- **Last Updated**: 2026-12-09

## Execution Plan
- [x] Fix #1 & #3 — `CentralPanel` `Margin::ZERO` + inner `ScrollArea` padding (`24px`) for flush right scrollbar + real `page_scrolled` top fade band (no `"Trang chủ"` crop, no 2px top leak)
- [x] Fix #2, #4, #5 — Remove Search `"Phát ngay"` overflow button; lock Artist Page header height (`~140px`); increase Track Row gap (`6px` / `3px` inset)
- [x] Fix #6, #7, #8 — Center minimal circular Now Playing action buttons; Queue Drawer in-place `×` over duration slot; Queue Drawer header `×` + click-outside + `Esc` dismiss
- [x] Fix #9, #10 — Player Bar vertical centering below seekbar + tight Heart beside text + click empty bar space / cover to toggle Now Playing
- [x] Fix #11 — `Auto-Vibe` refill on `clear_queue` and on-demand `Next` advance + unit test
- [x] Verify — `cargo test --quiet`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, live `0%` idle CPU probe, commit

## Modified Files
- `src/ui/mod.rs` — Added `PAGE_CONTENT_MARGIN` (`Margin::symmetric(24, 20)`) for uniform inner `ScrollArea` content padding across all tabs.
- `src/ui/shell.rs` — Added `top_fade_alpha(page_scrolled)` (`(page_scrolled / 40.0).clamp(0.0, 1.0)`) and extended `top_fade_band_fades_opaque_to_transparent` unit test.
- `src/ui/track_row.rs` — Increased `TRACK_ROW_GAP` to `6.0` and `row_pill_rect` vertical inset to `3.0px` (`12px` pill-to-pill separation), gated unused `render_track_list` to `#[cfg(test)]`, and updated `adjacent_row_pills_never_overlap`.
- `src/ui/home_explore.rs` — Moved `PAGE_CONTENT_MARGIN` inside `Home`, `Explore`, and `Artist` `ScrollArea`s returning `(ViewsActions, page_scrolled)`; locked `render_artist_view` header card to `140px` (`96x96` avatar + centered metadata stack + right-aligned `Phát tất cả`) with compact-height unit test.
- `src/ui/search_view.rs` — Moved `PAGE_CONTENT_MARGIN` inside `Search` and `Playlist` detail `ScrollArea`s returning `(ViewsActions, page_scrolled)`; deleted redundant overflowing `"Phát ngay"` button from `Kết quả hàng đầu` (`224px` card cleanly padding Cover + Title + Artist + Heart + `⋮`); locked Playlist detail header row height.
- `src/ui/views.rs` — Moved `PAGE_CONTENT_MARGIN` inside `Library` `ScrollArea` returning `(ViewsActions, page_scrolled)`, and unified History virtualized row spacing with `TRACK_ROW_GAP` (`6.0`).
- `src/ui/settings_view.rs` — Moved `PAGE_CONTENT_MARGIN` inside `Settings` `ScrollArea` returning `(ViewsActions, page_scrolled)`.
- `src/ui/overlays.rs` — Centered Now Playing `36x36` circular translucent action buttons (`Heart`, `Add to queue`, `Copy link`, `Color32::from_white_alpha(18)` resting / `34` hover); replaced Queue Drawer row duration timestamp in-place with `×` on hover inside a fixed `48x26` right slot; added Queue Drawer header `×` close button and main-content outside-click dismiss backdrop + unit test.
- `src/ui/player_bar.rs` — Vertically centered Left block (`44x44` cover + `[Title / Artist]` galley stack + tight `6px`-adjacent borderless Heart) safely below `SEEK_HIT_HEIGHT`; registered body background click target (before child controls) + cover click to toggle Now Playing + unit test.
- `src/app.rs` — Switched `CentralPanel` to `Margin::ZERO` and scroll-driven `top_fade_band_mesh` flush at `panel_rect.top()` only when `scrolled > 0.0`; prioritized topmost Queue Drawer on `Escape` and wired `queue_close`; implemented `Auto-Vibe` refill on `clear_queue`, on-demand `Next`, and natural track end + `clear_queue_with_auto_vibe_triggers_refill_and_advances_to_next_track` unit test.

## Verification Log
- **Static audits**:
  - Non-test `.unwrap()` in `src/ui/`, `src/app.rs`, `src/main.rs`: **0** matches
  - `egui::Slider` in `src/`: **0** matches
  - Rendered Unicode icon/tofu glyphs (`[▶♥♡♪≡⋮]`) in `src/ui/`: **0** matches
- **`cargo test --quiet`**: **PASS** (**117 passed; 0 failed; 0 ignored** — `src/lib.rs`: 61 passed; `src/main.rs`: 56 passed)
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings)
- **`cargo build --release`**: **PASS** (exit 0 in `36.45s`, `target\release\bong.exe` = `9,994,752` bytes / `9.53 MiB`)
- **Live Windows 11 Release Smoke Probe (`target\release\bong.exe`, clean temp `LOCALAPPDATA`)**:
  - At 4s: `PrivateWS = 29.99 MiB`, `WS = 70.11 MiB`, `Commit = 54.73 MiB`
  - At 6s: `PrivateWS = 29.99 MiB`, `CpuDelta_4_6s = 0.0156s` (`0.0%` idle CPU, `ControlFlow::Wait`)
  - At 9s–13s steady state: `PrivateWS = 30.33 MiB`
- **Commit hash**: `5e88a47` (implementation on `feat/wave3-ui-rewrite`)
