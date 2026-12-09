# Wave 3H — Final 2 Visual Polish Fixes: `"Tiếp theo"` Row Stride & Top-Left Symmetric Notch (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/overlays.rs`, `src/ui/shell.rs` (only these 2 files + tests; do NOT touch `src/audio/`, D3D11 backend, SQLite, or other views).
- Execution Mode: Single-agent tiny surgical pass using batched MCP tools (`agy-fast`). Read `docs/progress/progress_prom3g.md` first and update `docs/progress/progress_prom3h.md` in place only (do NOT create extra files under `docs/promt/`).

## 2. Exact `ytm-rs` Requirements

1. **Fix Overlapping & Milky Hover Pills in Now Playing `"Tiếp theo"` (`src/ui/overlays.rs` — `ytm-rs/src/ui/widgets.rs` L1630–1714)**:
   - **Root Cause**: Adjacent 40×40 thumbnails in `"Tiếp theo"` currently sit ~4px apart (`~44px` vertical stride) while the hover pill paints taller (~56px) and too bright, causing consecutive hovered pills to physically overlap and blend milky white.
   - **Fix**:
     - Set the actual `"Tiếp theo"` `ScrollArea` row allocation height to **`56.0px`** (matching `show_rows(..., 56.0, ...)` or `ui.allocate_exact_size(vec2(avail_w, 56.0), ...)`), with `ui.spacing_mut().item_spacing.y = 4.0` (`60.0px` vertical stride between consecutive rows, giving ~20px clean vertical gap between 40×40 thumbnails).
     - Paint the hover/active rounded pill (`CornerRadius::same(14)`) **strictly inside `row_rect` (never `expand` vertically outside `row_rect`)**.
     - Lock pill fill alpha strictly to `ytm-rs`:
       - Inactive & unhovered: `Color32::TRANSPARENT` (no fill drawn).
       - Hovered non-active row: `Color32::from_white_alpha((0.07 * hover_t * 255.0).round() as u8)` (max alpha `18/255`).
       - Active playing row: `Color32::from_white_alpha(((0.07 + 0.05 * hover_t) * 255.0).round() as u8)`.
     - Verify by inspecting `"Tiếp theo"`'s actual rendering path in `overlays.rs` (both `ScrollArea::show_rows` / loop stride and pill `Rect`).

2. **Top-Left Now Playing Close Notch Matching Top-Right `— □ ×` Notch (`src/ui/overlays.rs`, `src/ui/shell.rs` — `ytm-rs/src/ui/titlebar.rs` L258–288, L339–373)**:
   - Replace the detached floating dark circle (`v`) at top-left of Now Playing with a **top-left `Side::Start` notch** flush against `(screen.left(), screen.top())` (`0.0, 0.0`), sharing the **exact same `notch_fill()`** (`Color32::from_black_alpha(107)`, `0.42` opacity) and `Order::Foreground` layer as the top-right `— □ ×` notch so both top corners match the Now Playing backdrop tone seamlessly:
     - Notch body rect: `min = (screen.left(), screen.top())`, `height = 32.0` (`NOTCH_H`), `width = 3.0 + 30.0 + 8.0 = 41.0` (`NOTCH_PAD_EDGE + NOTCH_BUTTON.x + NOTCH_PAD_IN`).
     - Rounded inner corner: `CornerRadius { se: 14, ..Default::default() }`.
     - Concave flare mesh on the right edge meeting `y = 0`: `k = body.right_top()`, `c = pos2(body.right() + 8.0, body.top() + 8.0)`, sweeping `-FRAC_PI_2..=-PI` (`NOTCH_FLARE = 8.0`, antialiased `1px` edge, matching `paint_notch` `Side::Start` in `shell.rs`).
     - Button hitbox inside notch: `Rect::from_min_size(pos2(screen.left() + 3.0, screen.top() + 3.0), vec2(30.0, 24.0))` with subtle `CornerRadius::same(7)` hover fill (`white(0.14 * h)`), crisp centered `v` chevron (`16px`), tooltip `"Thu gọn (Esc)"`, and click closes Now Playing.

## 3. Verification Gates (Windows PowerShell 5.1 — NO `&&`, NO `cargo clean`)
Run in `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`:
1. Add headless `egui::Context` unit tests verifying:
   - Rendering 2 consecutive rows of the actual `"Tiếp theo"` row helper produces disjoint pill rects (`row0.bottom() + 4.0 <= row1.top()`) and hover max alpha `<= 18/255`.
   - Top-left Now Playing notch shares `Color32::from_black_alpha(107)` with top-right window notch and aligns flush at `(0.0, 0.0)` with `height = 32.0`, `width = 41.0`.
2. Execute:
   ```powershell
   cargo test --quiet
   cargo clippy --all-targets -- -D warnings
   cargo build --release
   ```
3. Commit cleanly on `feat/wave3-ui-rewrite` (including `docs/promt/prom3h.md` and `docs/progress/progress_prom3h.md`), and report commit hash, test count, clippy status, and release binary size.
