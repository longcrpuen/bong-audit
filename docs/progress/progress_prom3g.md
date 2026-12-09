# Progress — Wave 3G (Final Surgical Fix: Queue Hover Pill & 1:1 `ytm-rs` Now Playing Layout)

- **Branch / Worktree**: `feat/wave3-ui-rewrite` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`)
- **Base**: Wave 3F (`126/126 tests PASS`)
- **Status**: DONE

## Checklist
- [x] 1. Queue hover pill strictly inside `row_rect` (56px rows, 4px gap), `white(0.07)` alpha, per-row id, 0.15s hover
- [x] 2. Now Playing 42% / 28px / 58% split, `art_side = (col.width() * 0.82).min(col.height() - 120.0).clamp(180.0, 440.0)`, 36px inset, 16px bottom
- [x] 3. Unit tests PASS
- [x] 4. Clippy `-D warnings` PASS
- [x] 5. Release build PASS
- [x] 6. Committed

## Verification Log
- Commit: `7583cb1`
- Tests: 128 passed (61 + 67), 0 failed
- Clippy: 0 warnings
- Release binary size: 10,010,112 bytes (~9.5 MB)
