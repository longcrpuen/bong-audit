# Wave 3I — Full-Window Ambient Color Sync (Player Bar, Main Page, Sidebar) & Explore Row Hover Alpha (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/app.rs`, `src/ui/overlays.rs`, `src/ui/player_bar.rs`, `src/ui/shell.rs`, `src/ui/track_row.rs` (UI backdrop/layering/alpha only; do NOT touch `src/audio/`, D3D11 backend, or SQLite).
- Execution Mode: Single-agent surgical pass using batched MCP tools (`agy-fast`). Read `docs/progress/progress_prom3h.md` first and update `docs/progress/progress_prom3i.md` in place only (do NOT create extra files under `docs/promt/`).

## 2. Exact `ytm-rs` Parity Requirements

1. **Seamless Now Playing Backdrop Extending Under Translucent Bottom Player Bar (`src/app.rs`, `src/ui/overlays.rs`, `src/ui/player_bar.rs` — `ytm-rs/src/ui/mod.rs` L2303–2352, `shell.rs` L205–213)**:
   - Extend Now Playing's `now_playing_wash_mesh` (with its existing `0.45s` `ease_in_out` crossfade) all the way from `screen.top()` (`y = 0.0`) down to **`screen.bottom()`**, covering the area behind the Bottom Player Bar as one continuous gradient sheet.
   - Keep the Bottom Player Bar painted on a dedicated sublayer strictly **above** Now Playing (`ctx.set_sublayer(now_playing_layer, player_bar_layer)` or higher `Order::Middle` sublayer) so Now Playing slides up behind the Player Bar and never covers it.
   - Replace the Player Bar's opaque flat dark grey fill with translucent dark shading (`theme::shade`):
     - When Now Playing is open (`now_playing_open` or animating): `Color32::from_black_alpha(115)` (`~0.45` opacity) so the rich Now Playing gradient seamlessly tints the Player Bar and crossfades in lockstep on track switches.
     - Keep a crisp `1.0px` subtle top divider/seek-track edge (`white(0.08)`).

2. **Global Ambient Track-Color Sync on Main Pages & Sidebar (`src/app.rs`, `src/ui/shell.rs` — `ytm-rs/src/ui/mod.rs` L2296, L2371; `preset.rs` L1909)**:
   - Paint a subtle full-window ambient background layer (`Order::Background`) covering `screen` whenever a track is loaded/playing, reusing the same `0.45s` `ease_in_out` crossfaded cover accent color over base `#0F0E0D` (soft low-intensity tint `<= 0.14` wash so dark-mode readability and contrast stay crisp; falls back to flat `#0F0E0D` when idle with no active track).
   - Update panel fills so the ambient cover color subtly bleeds through all surfaces in unison (matching `ytm-rs`):
     - `CentralPanel`: `Color32::TRANSPARENT` (no opaque dark fill blocking the ambient background).
     - Left Sidebar (`SidePanel::left`): translucent `Color32::from_black_alpha(71)` (`0.28` opacity, matching `sidebar_alpha: 0.28`).
     - Bottom Player Bar (when Now Playing is closed): translucent `Color32::from_black_alpha(140)` (`0.55` opacity) so the bottom bar stays subtly synced with the page tint without losing contrast.
     - Scroll-driven top fade band at `panel_rect.top()` uses translucent dark gradient (`Color32::from_black_alpha(200) -> TRANSPARENT`) so scrolled content fades cleanly into the tinted top bar without a mismatched flat grey strip.

3. **Fix Milky Hover Pill in `track_row.rs` (`Khám phá`, `Trang chủ`, `Tìm kiếm`, `Thư viện` — `ytm-rs/src/ui/widgets.rs` L1702–1706)**:
   - Audit every hover/active row pill fill in `src/ui/track_row.rs` (and any shared row renderer used by `home_explore.rs`, `search_view.rs`, `views.rs`).
   - Eliminate the bright milky grey hover fill currently visible on `Khám phá` track rows (`~0.25–0.30` opacity).
   - Lock `track_row.rs` strictly to `ytm-rs`:
     - Inactive unhovered row: `Color32::TRANSPARENT`.
     - Inactive hovered row: `Color32::from_white_alpha((0.07 * hover_t * 255.0) as u8)` (max `17–18/255`).
     - Active playing row: `Color32::from_white_alpha(((0.07 + 0.05 * hover_t) * 255.0) as u8)` (max `30/255`).

## 3. Verification Gates (Windows PowerShell 5.1 — NO `&&`, NO `cargo clean`)
Run in `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`:
1. Add headless `egui::Context` unit tests verifying:
   - Now Playing wash backdrop rect reaches `screen.bottom()` (extends behind Player Bar) and Player Bar fill alpha is translucent (`<= 145`, `~115` when Now Playing is open).
   - Sidebar fill uses `0.28` black alpha (`71/255`) and `CentralPanel` is transparent over the ambient wash.
   - `track_row.rs` hover pill alpha is strictly `<= 18/255` (`white(0.07)`), never opaque/milky grey.
2. Execute:
   ```powershell
   Stop-Process -Name bong -Force -ErrorAction SilentlyContinue
   cargo test --quiet
   cargo clippy --all-targets -- -D warnings
   cargo build --release
   ```
3. Commit cleanly on `feat/wave3-ui-rewrite` (including `docs/promt/prom3i.md` and `docs/progress/progress_prom3i.md`), and report commit hash, test count, clippy status, and fresh `target\release\bong.exe` size.
