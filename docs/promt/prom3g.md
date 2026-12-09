# Wave 3G — Final Surgical Fix: Queue Hover Pill Overlap & 1:1 `ytm-rs` Now Playing Proportions (`bong`)

## 1. Scope & Branch
- Repo: `c:\racruoi\linhtinh\rachhh\llll\anti\bong`
- Worktree & Branch: `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite` on `feat/wave3-ui-rewrite` (do NOT create a new worktree).
- Strict Scope: `src/ui/overlays.rs`, `src/ui/track_row.rs` (only these 2 files + tests; do NOT touch `src/audio/`, D3D11 backend, SQLite, or other views).
- Execution Mode: Single-agent tiny surgical pass using batched MCP tools (`agy-fast`). Read `docs/progress/progress_prom3f.md` first and update `docs/progress/progress_prom3g.md` in place only (do NOT create extra files under `docs/promt/`).

## 2. Requirements (Exact `ytm-rs` Parity)

1. **Fix Overlapping & Over-Bright Queue Hover Pills (`src/ui/overlays.rs`, `src/ui/track_row.rs` — `ytm-rs/src/ui/widgets.rs` L1675–1714)**:
   - **Zero Vertical Overlap**: Audit every queue row in Now Playing `"Tiếp theo"` and Side Queue Drawer. Allocate each row at exact height `56.0px` with `ui.spacing_mut().item_spacing.y = 4.0` between rows, and paint the hover/active rounded pill **strictly inside `row_rect` (or `row_rect.shrink2(vec2(0.0, 1.0))`) — NEVER expand vertically outside `row_rect`**. Two adjacent rows must NEVER overlap or touch when moving the mouse quickly between them.
   - **Correct Subtle Alpha (`white(0.07)`)**: Remove any milky/opaque `0.20–0.30` hover fill on queue rows. Paint pill fill ONLY when `hover_t > 0.0 || is_current`:
     - Non-active hovered row: `Color32::from_white_alpha((0.07 * hover_t * 255.0) as u8)`.
     - Active playing row: `Color32::from_white_alpha(((0.07 + 0.05 * hover_t) * 255.0) as u8)`.
     - Inactive unhovered row: `Color32::TRANSPARENT`.
   - Keep `CornerRadius::same(14)` for the pill and ensure hover animation (`0.15s`) uses a unique per-row `Id` (keyed by queue index + track ID) so hover state never bleeds across rows.

2. **1:1 `ytm-rs` Now Playing Column Split, Hero Cover Scale & Cohesive Spacing (`src/ui/overlays.rs` — `ytm-rs/src/ui/nowplaying.rs` L725–747, L858–861, L934–952)**:
   - **Content Area**: Inset horizontally by `36.0px` (`area.shrink2(vec2(36.0, 0.0))`), top starting cleanly below the compact top bar (`header.bottom() + 12.0`), bottom above Player Bar (`+ 16.0px` breathing room).
   - **Exact `42% / 28px / 58%` Split (when `np_queue_open` & wide window `>= 900px`)**:
     - Left cover column (`col_panel`): `col_w = content.width() * 0.42`, anchored at `content.left()`.
     - Gap between left cover column and right `"Tiếp theo"` column: **strictly `28.0px`** (`right_x = col_panel.right() + 28.0`), eliminating the wide empty dead void in the middle.
     - Right `"Tiếp theo"` column occupies the entire remaining width (`right_x..=content.right()`), preserving the smooth `0.6s` `np-panel` glide (`col_art.lerp(col_panel, glide)`) and slide-fade when toggling the queue.
   - **Hero Album Cover Scale (`art_side`)**:
     - Compute `side = (col.width() * 0.82).min(col.height() - 120.0).clamp(180.0, 440.0)` so the album art looks bold, generous, and balanced right beside the `"Tiếp theo"` list (matching `ytm-rs`).
     - Vertically center the `[Cover + Title + Artist + Compact Action Row]` block cleanly inside `col` so the top edge of the cover aligns harmoniously with the `"Tiếp theo"` / `Auto-Vibe` header on the right.

## 3. Verification Gates (Windows PowerShell 5.1 — NO `&&`, NO `cargo clean`)
Run in `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`:
1. Add/update headless `egui::Context` unit tests verifying:
   - Two consecutive queue rows' painted pill rects have `row_i.bottom() < row_{i+1}.top()` (strictly disjoint, zero vertical overlap) and rest rows have alpha `0`, hover max alpha `<= 0.075` (`19/255`).
   - Now Playing `col_panel` width equals `content.width() * 0.42`, gap to `"Tiếp theo"` equals `28.0px`, and `art_side` follows `(col.width() * 0.82).min(col.height() - 120.0).clamp(180.0, 440.0)`.
2. Execute:
   ```powershell
   cargo test --quiet
   cargo clippy --all-targets -- -D warnings
   cargo build --release
   ```
3. Commit cleanly on `feat/wave3-ui-rewrite`, update `docs/progress/progress_prom3g.md` in place, and report commit hash, test count, clippy status, and release binary size.
