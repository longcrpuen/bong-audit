# Progress — Wave 3H (Final 2 Polish Fixes: `"Tiếp theo"` Row Stride & Top-Left Symmetric Notch)

- **Branch / Worktree**: `feat/wave3-ui-rewrite` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`)
- **Base Commit**: `7583cb1` (Wave 3G)
- **Status**: DONE

## Checklist
- [x] 1. `"Tiếp theo"` queue rows: real stride is now `56 + 4 = 60px`. Root cause: `scope_builder` for thumbnail/slot pulled the parent cursor back up (~45px stride); replaced with `child_no_advance` (`new_child`) in `render_queue_track_row`. Pill stays inside `row_rect`, hover alpha `<= 18/255`.
- [x] 2. Top-left Now Playing close = `Side::Start` notch (`41x32`, `se = 14`, flare `8`, `NOTCH_FILL` on `Order::Foreground`) via `shell::paint_start_notch`; button `30x24` at `(3,3)`, hover `white(0.14*h)`, `v` 16px, tooltip `Thu gọn (Esc)`.
- [x] 3. `cargo test --quiet` PASS (68 passed, new test `up_next_rows_render_disjoint_pills_and_start_notch_matches_end_notch`)
- [x] 4. `cargo clippy --all-targets -- -D warnings` PASS (0 warnings)
- [x] 5. `cargo build --release` PASS (built into a separate target dir because a running `bong.exe` locked `target\release`)
- [x] 6. Committed on `feat/wave3-ui-rewrite`

## Verification Log
- Commit: see `git log -1`
- Tests: 68 passed, 0 failed
- Clippy: clean
- Release binary size: 10,010,112 bytes (~9.5 MB)
