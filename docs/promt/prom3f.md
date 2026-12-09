# Wave 3F — Final 1:1 `ytm-rs` Queue Motion, Full-Height Drawer, Buffering Arc & Track Row Typography (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/**`, `src/app.rs` (UI/layout/motion/typography only; do NOT touch `src/audio/`, D3D11 backend invariants, or SQLite schema).
- Execution Mode: Single-agent surgical pass using batched MCP tools (`agy-fast`). Read `docs/progress/progress_prom3e.md` first and update `docs/progress/progress_prom3f.md` in place only (do NOT create extra files under `docs/promt/`).

## 2. Exact `ytm-rs` Parity Requirements
All numbers below come directly from `grapedjuice/ytm-rs` (`src/ui/mod.rs`, `src/ui/shell.rs`, `src/ui/nowplaying.rs`, `src/ui/widgets.rs`, `src/theme.rs`, `src/preset.rs`).

1. **Animated Queue Open/Close — Both Modes (`src/app.rs`, `src/ui/overlays.rs`, `src/ui/shell.rs`)**:
   - **Outside Now Playing (Side Queue Drawer — `ytm-rs/src/ui/mod.rs` L2406–2435)**:
     - Animate openness with `q = anim_bool_timed(ctx, "queue-drawer", self.queue_drawer_open && !self.now_playing_open, 0.25).clamp(0.0, 1.0)` (ease-out cubic; request repaint only while `0.0 < q < 1.0`, settling to `0 Hz` idle).
     - When `q > 0.01` and `screen.width() >= 1000.0`: dock as `egui::SidePanel::right("queue_drawer")` with `.resizable(false).exact_size(drawer_w * q)` and `.show_separator_line(false)`.
     - When `q > 0.01` and `screen.width() < 1000.0`: render as a floating `egui::Area` sliding from `x = screen.right() - drawer_w * q`, `y = screen.top()`, `height = screen.height() - player_bar_h`, dark fill `panel(0.94)`, with a top window-drag strip (`titlebar::HEIGHT`).
   - **Inside Now Playing (Integrated `"Tiếp theo"` Column — `ytm-rs/src/ui/nowplaying.rs` L603–616, L738–762)**:
     - Animate openness with `p = ctx.animate_bool_with_time(Id::new("np-panel"), self.np_queue_open, 0.6)` (request repaint only while `0.0 < p < 1.0`, settling to `0 Hz` idle).
     - Compute `glide = ease_out_cubic(p)`. Smoothly interpolate the left cover+title column rect between centered `col_art` (`p = 0`) and left-aligned `col_panel` (`p = 1`): `col_art.min.lerp(col_panel.min, glide)` and `col_art.max.lerp(col_panel.max, glide)`.
     - Compute `panel_vis`: when opening (`self.np_queue_open`), `ease_out_cubic(((p - 0.3) / 0.7).clamp(0.0, 1.0))`; when closing, `1.0 - ease_out_cubic(((1.0 - p) / 0.45).clamp(0.0, 1.0))`.
     - While `panel_vis > 0.001`: translate the right `"Tiếp theo"` rect horizontally by `vec2(28.0 * (1.0 - panel_vis), 0.0)` and apply `rui.multiply_opacity(panel_vis)`.

2. **Full-Height Unified Side Queue Drawer Starting at `y = 0` (`src/app.rs`, `src/ui/overlays.rs`, `src/ui/shell.rs` — `ytm-rs/src/ui/mod.rs` L2411–2435, `shell.rs` L2726–2780)**:
   - Render the Side Queue Drawer **BEFORE `CentralPanel`** (which contains the Top Bar / Search Bar) so the Queue Drawer spans continuously from `y = 0.0` (`screen.top()`) down to the top edge of the Bottom Player Bar — forming one unified vertical surface overlapping the right side of the top bar, never cut off underneath the search bar.
   - Keep the top-right window control notch (`— □ ×`) at `Order::Foreground` so it sits cleanly above the drawer's top-right corner.
   - Inside the drawer header (`shell.rs` L2729–2732): reserve top clearance below the window control notch (`notch.bottom() + 8.0`) whenever the notch overlaps the drawer's right edge, so `"Hàng đợi"`, `Auto-Vibe`, `Xóa`, and Close `×` never collide with `— □ ×`.
   - Use dark unified drawer surface (`Color32::from_rgba_unmultiplied(14, 13, 12, 240)` when floating, or `Color32::from_rgb(16, 15, 14)` when docked) with `Margin::symmetric(14, 16)`.

3. **Transparent Rest Rows in Queue & Track Lists — Eliminate "Every Row Looks Hovered" (`src/ui/track_row.rs`, `src/ui/overlays.rs` — `ytm-rs/src/ui/widgets.rs` L1702–1714)**:
   - Remove the permanent dark/grey card fill currently painted behind every non-active, non-hovered row in Queue Drawer, Now Playing `"Tiếp theo"`, and track lists.
   - Paint a row background pill **ONLY when `hover_t > 0.0 || is_current`**:
     - Non-active hover: `Color32::from_white_alpha((0.07 * hover_t * 255.0) as u8)`.
     - Active playing row: `Color32::from_white_alpha(((0.07 + 0.05 * hover_t) * 255.0) as u8)`.
     - Rest (inactive & unhovered): **100% `Color32::TRANSPARENT`**.
   - Use smooth `14.0px` pill corner radius (`CornerRadius::same(14)`) for both active and hovered row pills (matching the approved `ytm-rs` reference).

4. **Remove `"Đang tải"` Box from Player Bar → Inline Play-Button Buffering Arc (`src/ui/player_bar.rs` — `ytm-rs/src/ui/shell.rs` L2479–2495)**:
   - Completely delete the `"Đang tải"` status pill/badge next to the timestamp/volume controls in `player_bar.rs`.
   - When `buffering` is true, replace the Play/Pause glyph **inside the center Play/Pause button** with a crisp rotating 20-segment open arc (`radius = 9.0`, `stroke = 2.5`, `angle = now as f32 * 6.0`, step `0.22 rad`, `PathStroke::new(2.5, glyph_color)`), requesting `ctx.request_repaint_after(Duration::from_millis(33))` strictly while buffering and immediately restoring the Play/Pause icon (and `0 Hz` idle when paused) once playback starts.

5. **1:1 `ytm-rs` Track Row & Title/Artist Typography (`src/ui/track_row.rs`, `src/ui/overlays.rs`, `src/ui/theme.rs` — `ytm-rs/src/preset.rs` L1778, `widgets.rs` L1730–1817, `theme.rs` L11–13)**:
   - **Color Tokens (`theme.rs`)**:
     - Primary text (`TEXT`): `Color32::from_rgb(242, 240, 245)` (crisp soft white, replacing muddy grey).
     - Secondary/artist text (`TEXT_DIM`): `Color32::from_rgb(178, 172, 186)` (clean readable silver-grey).
     - Faint/duration text (`TEXT_FAINT`): `Color32::from_rgb(130, 124, 140)`.
     - Active row title color: high-contrast light warm accent (`Color32::from_rgb(255, 176, 133)` or dynamically lightened cover accent guaranteeing >= 4.5:1 contrast on `white(0.07)` over `#0F0E0D`) — never dark muted orange on opaque grey.
   - **Row Proportions (`track_row.rs` & queue rows)**:
     - `row_height = 56.0`, `thumb_px = 40.0` (`8.0px` vertical breathing room top & bottom; `thumb_radius = 6.0`), horizontal inner `pad = 10.0`, cover-to-text gap `14.0px`, row vertical spacing `4.0px`.
     - Title: `semibold` (or `BricolageGrotesque-SemiBold` / `BeVietnamPro` bold-weight fallback) at `14.5px`, positioned at `cy - 18.0`, single-line ellipsis truncation.
     - Artist/byline: `BeVietnamPro-Regular` at `13.0px`, `TEXT_DIM`, positioned at `cy + 2.0`, single-line ellipsis truncation.
     - Active thumbnail overlay: `rgba(0, 0, 0, 0.45)` dim + 3-bar white equalizer (`img.shrink(10.0)`); hovered inactive thumbnail overlay: `rgba(0, 0, 0, 0.50)` dim + centered white play triangle (`r = 7.0`).
   - **Now Playing Cover Column Title & Artist (`overlays.rs` — `ytm-rs/src/ui/nowplaying.rs` L1458–1470)**:
     - Match `ytm-rs` typography hierarchy under the album cover: crisp `Color32::WHITE` title (`22.0px` semibold, clean centered alignment constrained to cover/column width with balanced line-height) and `TEXT_DIM` (`rgb(178, 172, 186)`) artist at `14.5px` regular spaced `title_px * 1.4` below title top, removing any stretched/washed-out look.

## 3. Verification Gates (Windows PowerShell 5.1 — NO `&&`, NO `cargo clean`)
Run in `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`:
1. Add/update headless `egui::Context` unit tests verifying:
   - Side Queue Drawer `q` animates smoothly `0 -> 1 -> 0` and stops repainting at idle (`q == 0.0` or `q == 1.0`).
   - Now Playing `np-panel` `glide` and `panel_vis` animate smoothly and settle cleanly.
   - Rest (inactive, unhovered) track/queue rows produce `TRANSPARENT` background fill; active/hovered rows use `white(0.07)` / `white(0.12)` with `14.0px` radius.
   - No `"Đang tải"` text widget exists in `player_bar.rs`; buffering renders inline arc inside Play/Pause button.
2. Execute:
   ```powershell
   cargo test --quiet
   cargo clippy --all-targets -- -D warnings
   cargo build --release
   ```
3. Live idle smoke probe on `target\release\bong.exe` (clean `LOCALAPPDATA`): verify `PrivateWS ~30 MiB` and `0.0%` steady-state idle CPU (`ControlFlow::Wait`), `0` non-test `.unwrap()`, `0` `egui::Slider`, `0` tofu glyphs.
4. Commit all changes cleanly on `feat/wave3-ui-rewrite`, update `docs/progress/progress_prom3f.md` in place, and report commit hash, test counts, clippy status, binary size, and idle probe numbers.
