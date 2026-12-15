# Progress — Wave 4A (Classic Preset Engine + Full Appearance Settings + 4-Weight Typography)

- **Branch / Worktree**: `feat/wave4a-preset-engine-fonts` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`)
- **Base Commit**: `add09e2` (`main`)
- **Status**: DONE (ready for live verification before merge)

## Milestones
- [x] 1. Branch setup (`feat/wave4a-preset-engine-fonts`), `Win32_System_Registry` feature, and 4-weight Vietnamese font assets (`Inter` + `Plus Jakarta Sans`, 0 missing Vietnamese diacritics)
- [x] 2. Classic Preset Engine (10 distinct presets, zero M3E/Material 3) & JSON config persistence (`src/ui/preset.rs`, `%LOCALAPPDATA%\bong\config.json` with `#[serde(default)]`)
- [x] 3. 4-weight typography registry (`install_fonts` generation-gated, `regular`/`medium`/`semibold`/`bold`) & Light/Dark `BongTheme` with WCAG AA (`>= 4.5:1`) contrast
- [x] 4. Smooth scroll (`wheel.rs` mouse glide + touchpad momentum coast + `smooth_scroll` toggle + `< 0.25px` zero idle wakeup)
- [x] 5. Wire presets, classic titlebar (`3 × 46px`), centered/left search, `LeftBar`/`Pill` nav indicator, Mesh Drift (`0` HLSL shaders + power guard), Spinning Record (`60s/rev`), and typography across UI
- [x] 6. Full Appearance Settings UI (`settings_view.rs`: Theme Mode, Accent Source + Custom picker, 10-preset procedural vector grid, and all Display/Animation/Font/Zoom controls) & `BongApp` / `main.rs` wiring (`Ctrl +/-/0` zoom, `Occluded` visibility guard)
- [x] 7. Automated tests (`142/142` PASS), `cargo clippy --all-targets -- -D warnings` (`0` warnings), `cargo build --release` (`11.37 MiB <= 12 MiB`), and clean commit

## Verification Log
- **Implementation Commit**: `1aec01b` (`feat/wave4a-preset-engine-fonts`)
- **Tests**: `cargo test --quiet` — `61 + 81 = 142 passed, 0 failed`
- **Clippy**: `cargo clippy --all-targets -- -D warnings` — `PASS (0 warnings)`
- **Release binary**: `target\release\bong.exe` = `11,924,992` bytes (`11.37 MiB`)
- **Target directory**: Kept warm (`cargo clean` not run)

## Live Verification Checklist
- Switch between all 10 Classic Presets in `Cài đặt › Giao diện` and confirm instant 1-frame layout/bar/radius/font updates (`Apple Music`/`Darky` SongMiddle, `Clarity` floating bar + bottom progress, `Spinning Record` vinyl rotation in Now Playing, `Fluent` Windows accent + LeftBar).
- Toggle `Sáng` / `Tối` / `Theo hệ thống`, `Thanh tiêu đề cổ điển`, `Căn giữa thanh tìm kiếm`, `Cuộn mượt`, `Nền phẳng 1 màu`, and `Ctrl +/-/0` zoom.
- Pause playback and verify CPU drops to `0.0%` (`Mesh Drift` and `Spinning Record` stop immediately).
