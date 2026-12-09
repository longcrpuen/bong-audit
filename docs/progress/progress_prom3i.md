# Progress — Wave 3I (Full-Window Ambient Color Sync & Explore Track Row Hover)

- **Branch / Worktree**: `feat/wave3-ui-rewrite` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave3_ui_rewrite`)
- **Base Commit**: `6c122da` (Wave 3H)
- **Status**: DONE

## Checklist
- [x] 1. Now Playing `now_playing_wash_mesh` extends to `screen.bottom()` behind translucent Bottom Player Bar (`black(0.45)`, `115/255`)
- [x] 2. Global subtle ambient track-color wash on main pages (`CentralPanel` transparent, Sidebar `black(0.28)`, Player Bar `black(0.55)`, `0.45s` crossfade)
- [x] 3. `track_row.rs` hover pill locked strictly to `white(0.07)` (`<= 18/255`, fixing milky grey hover on `Khám phá`/Search/Library)
- [x] 4. Unit tests (`cargo test --quiet`) PASS
- [x] 5. `cargo clippy --all-targets -- -D warnings` PASS (`0` warnings)
- [x] 6. Fresh `cargo build --release` PASS (`target\release\bong.exe` unlocked & updated)
- [x] 7. Committed on `feat/wave3-ui-rewrite`

## Verification Log
- Commit: 057b558
- Tests: 61 + 72 passed, 0 failed
- Clippy: PASS (0 warnings)
- Release binary size: 10012160 bytes (~9.55 MB)


