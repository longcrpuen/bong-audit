# Wave 3E — Final 10% Classic Perfection (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/**`, `src/app.rs` (UI/motion/UX only; do NOT modify audio DSP, D3D11 backend invariants, or SQLite schema).
- Execution Mode: Single-agent direct surgical edits using batched MCP tools (`agy-fast`); read `docs/progress/progress_prom3d.md` first and update `docs/progress/progress_prom3e.md` in place only (forbid creating extra files inside `docs/promt/`).

## 2. Requirements
1. **Full-Bleed Now Playing Up to `y = 0` (`src/ui/overlays.rs`, `src/app.rs`, `src/ui/shell.rs` — `ytm-rs/src/ui/nowplaying.rs` L41–47)**:
   - Make Now Playing slide up all the way to `screen.top()` (`y = 0.0`), covering the Top Bar completely so no black bar cuts across the top of the tinted Now Playing backdrop.
   - Keep ONLY:
     - Top-right window control notch (`— □ ×`, `Order::Foreground`, `0.42` black fill blending naturally over the Now Playing gradient).
     - Top-left compact `v` close button (in a subtle dark translucent pill/notch at `top-left`, matching `ytm-rs`).
     - Bottom Player Bar remaining visible on top at the bottom edge.
   - Allow dragging the empty top strip of Now Playing to drag the window.

2. **Smooth `0.45s` Crossfade for Now Playing Background & Album Cover (`src/ui/overlays.rs`, `src/app.rs` — `ytm-rs/src/ui/nowplaying.rs` L162, L205–210, L804–816)**:
   - Store previous track transition state (`prev_track_id`, `prev_accent`, `prev_cover_url`, `art_changed_time`) whenever the playing track ID changes.
   - Over `0.45s` using `ease_in_out(t)` (`t * t * (3.0 - 2.0 * t)`):
     - Smoothly interpolate `now_playing_wash_mesh` accent color via `lerp_color(prev_accent, current_accent, blend)`.
     - Crossfade album cover art by painting the previous cover underneath and the new cover on top with `Color32::WHITE.gamma_multiply(blend)`.
     - Request repaints strictly while `blend < 1.0`, stopping immediately once `blend >= 1.0` (`0 Hz` idle).

3. **2 Distinct Queue Modes & Clean Integrated Now Playing Queue (`src/ui/overlays.rs`, `src/app.rs` — `ytm-rs/src/ui/shell.rs` L483)**:
   - **Never show two queues at once**: gate Side Queue Drawer strictly on `queue_open && !now_playing_open`.
   - **Outside Now Playing (`!now_playing_open`)**: Player Bar Queue button toggles the right-side Queue Drawer (`Hàng đợi`).
   - **Inside Now Playing (`now_playing_open`)**: Player Bar Queue button toggles the integrated right-side `"Tiếp theo"` column (`np_queue_open`, default `true`). Remove the heavy dark card box around `"Tiếp theo"`, place the `Auto-Vibe` toggle cleanly at the top of the column, add `14px` right inner padding inside its `ScrollArea` so the vertical scrollbar NEVER overlaps track durations, and horizontally center the album art + title + actions when `np_queue_open == false`.

4. **Auto-Close Now Playing on `Ctrl+K` / Search / Navigation (`src/app.rs`)**:
   - Pressing `Ctrl+K` while Now Playing is open immediately closes Now Playing (`now_playing_open = false`) and focuses the Search input.
   - Clicking an artist name inside Now Playing, submitting a search, or triggering any tab switch immediately sets `now_playing_open = false`.

5. **Larger, Crisp Heart Icons (`src/ui/icons.rs`, `src/ui/player_bar.rs`, `src/ui/track_row.rs`, `src/ui/overlays.rs`)**:
   - Increase borderless vector Heart icon size to `19.0px` on the Bottom Player Bar and `18.0px` on track rows & Now Playing (`~1.8px` stroke width, balanced proportions matching `ytm-rs`) while preserving exact `600ms` `UnlikeHold` behavior.

6. **Dead-Center Toast / Notification Positioning (`src/ui/overlays.rs`)**:
   - Anchor the bottom Toast strictly centered horizontally on the window (`screen.center().x`, `y = screen.bottom() - player_bar_h - 16.0`, `Align2::CENTER_BOTTOM`).
   - Cap Toast width to `(screen.width() * 0.55).clamp(280.0, 520.0)` with single-line ellipsis truncation on long track titles so it NEVER drifts off-center or collides with the right `"Tiếp theo"` list.

7. **Fix Stray Diagonal White Lines Inside Shuffle Button Hover (`src/ui/icons.rs`, `src/ui/player_bar.rs`)**:
   - Root-cause inspect `paint_shuffle_icon` and the Shuffle button hover circle in `player_bar.rs` to eliminate the 2 stray diagonal white lines (`\` top-right, `/` bottom-right) appearing when hovering Shuffle.
   - Add a unit test verifying all `paint_shuffle_icon` stroke points stay strictly within the icon's padded inner bounding box.

8. **Crisp Neutral Vertical Scrollbar Handle (`src/ui/theme.rs`)**:
   - Use neutral crisp white handle color (`Color32::from_rgb(245, 245, 245)`) instead of warm brownish tint, with `bar_width = 9.0`, `floating_width = 2.5`, `active_handle_opacity = 0.40`, `interact_handle_opacity = 0.72`, `dormant_handle_opacity = 0.0` so hover contrast matches `ytm-rs`.

## 3. Constraints & Verification
- Windows PowerShell 5.1 only: NEVER chain commands with `&&`; use separate lines or `;`.
- Keep `target/` warm; do NOT run `cargo clean`.
- Zero idle overhead (`0%` CPU, `ControlFlow::Wait`), `0` non-test `.unwrap()`, `0` `egui::Slider`, `0` Unicode tofu glyphs.
- Run:
    cargo test --quiet
    cargo clippy --all-targets -- -D warnings
    cargo build --release
- Run a quick live smoke probe of `target\release\bong.exe` confirming `0%` idle CPU and ~`30–35 MiB` clean idle `PrivateWS`.
- Commit on `feat/wave3-ui-rewrite` and update `docs/progress/progress_prom3e.md` in place.
