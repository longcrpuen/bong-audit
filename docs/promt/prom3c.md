# Wave 3C — Classic Deep Polish & 1:1 `ytm-rs` Motion/Visual Parity (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/**`, `src/app.rs`, `src/main.rs` (UI/motion layer only; do NOT modify audio DSP, D3D11 backend invariants, or SQLite schema).
- Mandatory Local Skills & Pre-Edit Audit:
  - Activate local skills **`superpowers`** and **`impeccable`** immediately.
  - Perform a **Read-Only Audit** of `src/ui/overlays.rs`, `src/ui/track_row.rs`, `src/ui/player_bar.rs`, `src/ui/shell.rs`, `src/ui/theme.rs`, `src/ui/arrive.rs`, and `src/ui/search_view.rs` BEFORE editing any code (zero guessing).
  - Read `docs/progress/progress_prom3b.md` first for context.
  - Use batched MCP tools (`agy-fast`) for multi-file inspection/edits and parallel standard sub-agents for independent UI modules.
  - Strictly forbid creating any extra progress/handoff files inside `docs/promt/`; update `docs/progress/progress_prom3c.md` in place only.

## 2. Requirements
1. **Now Playing & Queue Drawer — Remove Concentric Circles + True `ease_out` Slide (`src/ui/overlays.rs`, `src/ui/theme.rs`, `src/app.rs`)**:
   - **Delete all concentric circles** behind the album cover in Now Playing. Replace with a refined full-bleed smooth vertical/diagonal dark gradient wash subtly tinted by the track's dominant cover accent (`<= 18%` tint alpha over deep dark base; crisp shadow under the square album art; zero crude geometric rings).
   - **Eliminate linear PowerPoint sliding**: wrap ALL `ctx.animate_bool_with_time(...)` transitions (Now Playing open/close, Queue Drawer open/close, hover fades) with cubic ease-out (`ease_out_cubic(t) = 1.0 - (1.0 - t).powi(3)`, matching `ytm-rs/src/theme.rs` `anim_bool` / `anim_bool_timed`).
   - Layer Now Playing on `Order::Middle` sliding up smoothly **behind** the Bottom Player Bar (keep the Player Bar on a higher layer above Now Playing, matching `ytm-rs/src/ui/nowplaying.rs`).

2. **Fix Overlapping Hover/Active Track Rows & Text Spacing (`src/ui/track_row.rs`, `src/ui/search_view.rs`)**:
   - Paint track row hover and active pill backgrounds strictly INSIDE `rect.shrink2(vec2(0.0, 1.5))` and enforce vertical `item_spacing.y >= 2.0` so two adjacent rows (e.g., active row + hovered row) NEVER collide or show a double-alpha overlap seam.
   - Ensure a clean `10–12px` horizontal gap between the cover thumbnail and the title/artist text column across every list, including Search `Bài hát nổi bật`.

3. **Fix Vertical Scrollbar — True `ytm-rs` Neutral Translucent Pill (`src/ui/theme.rs`)**:
   - Root-cause fix why the vertical scrollbar rendered as a thin dark orange/brown line: configure `ScrollStyle::floating()` with **`foreground_color = true`** (using clean neutral soft-white handle color, NEVER orange/brown), `bar_width = 8.0`, `floating_width = 2.5`, `floating_allocated_width = 0.0`, `handle_min_length = 36.0`, `bar_inner_margin = 4.0`, `bar_outer_margin = 4.0`, `dormant_handle_opacity = 0.0`, `active_handle_opacity = 0.35`, `interact_handle_opacity = 0.65`, all background opacities `0.0` so it smoothly expands from thin `2.5px` to a sleek `8px` translucent white pill on hover/scroll and fades out cleanly when idle.

4. **Bottom Player Bar — Generous Edge Margins & Refined Monochrome Icons (`src/ui/player_bar.rs`)**:
   - Add generous `20–24px` horizontal left and right edge padding so cover art and right-side icons never sit flush against the window rim.
   - Cap the Left track title/artist width cleanly (`~260–300px` max with ellipsis) so long track titles never crowd the center transport buttons.
   - Replace the loud solid-orange Play/Pause square and solid-orange Queue pill (`≡ 18`) with `ytm-rs`'s clean **borderless monochrome white/soft-white vector icons** (`Shuffle / Prev / Play-Pause / Next / Repeat / Queue / Now Playing`) with subtle translucent hover circles (`from_white_alpha(24)`), keeping the Queue count as a tiny subtle muted label rather than an oversized orange pill.
   - Preserve `MascotSlots::above_player_rect` (`40px`, empty/transparent).

5. **Top Title/Search Bar — Smooth Vertical Gradient Fade Band (`src/ui/shell.rs`, `src/app.rs`)**:
   - Replace the flat hard-edged dark bar cutoff with a refined **top-to-bottom gradient shade band** (`ytm-rs/src/ui/shell.rs` parity: opaque/semi-opaque dark at top fading smoothly to transparent over `TOP_BAR_HEIGHT + 18px`, deepening gently when the active page is scrolled) so page content glides smoothly underneath the Search Bar header.
   - Preserve `NOTCH_FILL = Color32::from_black_alpha(107)`, 3-bar symmetric hamburger, centered search pill, and `MascotSlots::top_left_rect` (`34x34`, empty/transparent).

6. **Uniform `arrive.rs` Float-In Across All Tabs (`src/ui/arrive.rs`, `src/app.rs`, `src/ui/home_explore.rs`, `src/ui/views.rs`, `src/ui/search_view.rs`, `src/ui/settings_view.rs`)**:
   - Trigger `arrive::page(ctx, page_changed_time)` consistently on every `NavDestination` change (and on vibe/search/artist content arrival).
   - Wrap top-level shelves/sections uniformly with `arrive::group` + `arrive::item` across `Trang chủ`, `Khám phá`, `Thư viện`, `Tìm kiếm`, `Tác giả`, and `Cài đặt` (`ease_out_quint`, `+14px -> 0`, `FADE = 0.48s`, `STEP = 0.04s`) so every tab animates smoothly and identically — settling permanently once complete so scrolling up/down never re-fades.

7. **Search `Nghệ sĩ` Layout & Default Avatar Fallback (`src/ui/search_view.rs`, `src/ui/artwork.rs`, `src/ui/home_explore.rs`)**:
   - Detect SoundCloud default placeholder avatar URLs (e.g., containing `default_avatar`) and render a clean **dark tonal circle + crisp minimal vector user silhouette** instead of blinding white circles.
   - Fix vertical height and bottom padding on the `Nghệ sĩ` circular-avatar shelf so avatars and artist names never clip at the bottom edge.

## 3. Constraints (No Regressions)
- Zero idle overhead: keep `ControlFlow::Wait` (`0 Hz` idle, `0%` CPU when paused/idle or minimized).
- Preserve memory & binary discipline: clean idle `PrivateWS` ~`30–35 MiB`, `0` NVIDIA DLLs, `0` `d3dcompiler_47.dll`, bounded `128x128` `ArtworkCache`.
- Zero compiler warnings, `0` `cargo clippy --all-targets -- -D warnings` warnings, `0` non-test `.unwrap()`, `0` `egui::Slider`, `0` Unicode tofu glyphs.
- Windows PowerShell 5.1 only: NEVER chain commands with `&&`; use separate lines or `;`.
- Keep `target/` warm; do NOT run `cargo clean`.

## 4. Acceptance Criteria
- `cargo test` passes 100% (all 108+ existing tests + new unit tests verifying `ease_out_cubic` animation curve, non-overlapping track row rects, `ScrollStyle::floating()` neutral white `foreground_color = true`, `default_avatar` detection, and uniform `arrive::page` reset across tabs).
- `cargo clippy --all-targets -- -D warnings` exits with 0 warnings.
- `cargo build --release` succeeds cleanly.
- Live Windows 11 smoke probe of `target\release\bong.exe`: confirm `0%` idle CPU, ~`30–35 MiB` clean idle `PrivateWS`, and zero regressions.
- Commit on `feat/wave3-ui-rewrite` and update `docs/progress/progress_prom3c.md` in place with modified files, test/clippy/build results, idle `PrivateWS`, and commit hash.
