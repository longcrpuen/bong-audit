# Wave 3D — Final Classic Surgical Fixes & Auto-Vibe Queue Bug (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/**`, `src/app.rs` (surgical UI layout/UX fixes + Auto-Vibe queue refill fix; do NOT modify audio DSP, D3D11 renderer invariants, or SQLite schema).
- Execution Mode: Single-agent direct edits using batched MCP tools (`agy-fast`) for minimal quota usage; read `docs/progress/progress_prom3c.md` first and update `docs/progress/progress_prom3d.md` in place only (forbid creating extra files inside `docs/promt/`).

## 2. Requirements
1. **Top Fade Band (`src/ui/shell.rs`, `src/app.rs` — Exact `ytm-rs/src/ui/shell.rs` L1124–1154)**:
   - Track the active tab's real vertical scroll offset `page_scrolled: f32` from `ScrollAreaOutput::state.offset.y`.
   - Compute `scrolled = (page_scrolled / 40.0).clamp(0.0, 1.0)` and paint `top_fade_band_mesh` ONLY when `scrolled > 0.0`, scaled by `scrolled` alpha and anchored strictly flush at `panel_rect.top()` (`0.0` gap above it so zero bright pixels can leak above the fade, and at `page_scrolled == 0.0` `"Trang chủ"` / `"Tìm kiếm"` are 100% uncropped).

2. **Remove Overflowing `"Phát ngay"` Button on Search Top Result Card (`src/ui/search_view.rs`)**:
   - Delete the redundant `"Phát ngay"` orange pill button from `Kết quả hàng đầu` (clicking the cover/card already plays it). Keep Cover + Title + Artist + Heart + `⋮` cleanly padded inside the card's rounded bounds.

3. **Vertical Scrollbar Flush to Window Right Edge (`src/app.rs`, `src/ui/home_explore.rs`, `src/ui/views.rs`, `src/ui/search_view.rs`, `src/ui/settings_view.rs`)**:
   - Set `CentralPanel` frame `inner_margin` to `egui::Margin::ZERO`.
   - Move page content padding (`left: 24, right: 24, top: 20, bottom: 20`) INSIDE each tab's `ScrollArea` closure so the floating vertical scrollbar sits flush at the real right edge of the window (`4px` outer margin) and NEVER overlaps `"Phát tất cả"`, `< >` steppers, or track rows.

4. **Fix Artist Page Header Card Height (`src/ui/home_explore.rs`)**:
   - Fix `render_artist_view` header card expanding to fill `available_height()` (~600px empty box). Constrain the Artist Header card cleanly to its compact content height (`~136–148px`: `96x96` avatar on left + `NGHỆ SĨ` / artist name / follower & track count stacked beside it + `Phát tất cả` right-aligned) so the artist's track list appears immediately below.

5. **Clear Visual Gap Between Adjacent Track Rows (`src/ui/track_row.rs`)**:
   - Increase vertical separation between consecutive track rows (`item_spacing.y = 6.0` and `row_pill_rect` vertical inset `3.0px` top/bottom) so adjacent active and hovered rows always have a clean dark gap and never touch.

6. **Now Playing Centered Action Buttons (`src/ui/overlays.rs`)**:
   - Center the Now Playing action row (`Heart`, `Add to queue`, `Copy link`) directly beneath the centered Artist name in the left column.
   - Style them as cohesive, minimal circular translucent icon buttons (`36x36`, `Color32::from_white_alpha(18)` fill with hover highlight and tooltips) matching the Player Bar's clean monochrome aesthetic instead of left-aligned gray text boxes.

7. **Queue Drawer Fixed Duration Column (`src/ui/overlays.rs` — `ytm-rs/src/ui/widgets.rs` L1619)**:
   - On hover in Queue Drawer rows, replace the duration timestamp **in-place** with the `×` remove button inside the exact same right-aligned rect so the duration column NEVER shifts left or right while scrolling past the pointer.

8. **Queue Drawer Easy Dismiss UX (`src/ui/overlays.rs`, `src/app.rs`)**:
   - Add a crisp `×` close button at the top-right of the Queue Drawer header (aligned cleanly below the top-right window notch buttons, matching `ytm-rs/src/ui/shell.rs` L2726–2760).
   - Clicking anywhere outside the Queue Drawer on the main content area OR pressing `egui::Key::Escape` immediately closes the Queue Drawer (`Escape` also closes Now Playing).

9. **Bottom Player Bar Vertical Centering & Tight Heart Placement (`src/ui/player_bar.rs`)**:
   - Vertically center the Left block (`44x44` cover + `[Title / Artist]` stack + borderless Heart) cleanly inside the `72px` bar with balanced top/bottom margin below the top-edge seekbar so the Title NEVER touches the top seekbar.
   - Position the borderless Heart tightly right next to the actual Title/Artist width (not floating far away in empty space), matching `ytm-rs`.

10. **Click Player Bar Empty Space or Cover to Toggle Now Playing (`src/ui/player_bar.rs` — `ytm-rs/src/ui/shell.rs` L1875)**:
    - Register a background click interaction across the Player Bar body (below the top seekbar strip, before child controls so buttons keep their own clicks) plus cover click so clicking any empty space on the Bottom Player Bar toggles **Now Playing** immediately.

11. **CRITICAL LOGIC FIX — `Auto-Vibe` Refill After Clearing Queue (`src/app.rs`)**:
    - When the user clears the queue (`Xóa`) while `auto_vibe == true` and a track is currently playing, immediately trigger `fetch_related_tracks` for the current track so upcoming tracks refill automatically.
    - When the user presses **Next** (or the current track ends) while `auto_vibe == true` and no next track is queued yet, trigger `fetch_related_tracks` on demand and auto-play the first returned track upon arrival.
    - Add a unit test verifying `clear_queue` with `auto_vibe == true` triggers refill and allows advancing to the next track.

## 3. Constraints & Verification
- Windows PowerShell 5.1 only: NEVER chain commands with `&&`; use separate lines or `;`.
- Keep `target/` warm; do NOT run `cargo clean`.
- Zero idle overhead (`0%` CPU, `ControlFlow::Wait`), `0` non-test `.unwrap()`, `0` `egui::Slider`, `0` Unicode tofu glyphs.
- Run:
    cargo test --quiet
    cargo clippy --all-targets -- -D warnings
    cargo build --release
- Run a quick live smoke probe of `target\release\bong.exe` confirming `0%` idle CPU and ~`30–35 MiB` clean idle `PrivateWS`.
- Commit on `feat/wave3-ui-rewrite` and update `docs/progress/progress_prom3d.md` in place.
