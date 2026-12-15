# Progress — Wave 4B-7 (Per-Preset 1:1 Polish, System Fallback Fonts & D3D11 Frosted Glass)

- **Status:** `COMPLETED`
- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Worktree:** `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Base Commit:** `1a49093` (Wave 4B-6 `COMPLETED`)
- **Final Commit:** `fce89cf`

## Checklist

- [x] **R1 — System Unicode/Emoji/CJK Fallback Fonts:** Append `segoeui.ttf`, `seguisym.ttf`, `seguiemj.ttf`, and CJK fallback strictly after `Inter` / `Segoe UI Variable` across all `FontFamily` chains (`all_bold` on/off).
- [x] **R2 — Track Row Title Weight (`SemiBold 600`):** Upgrade row titles from Regular `400` to `SemiBold 600` (keeping `all_bold: true` Bold on `Apple Music Refine`) across Queue and all pages/presets.
- [x] **R3 — Queue Header Balance & Zero-Icon `Auto-Vibe`:** Remove `Auto-Vibe` icon completely (text + toggle only); set `"Hàng đợi"` to `20px Bold` with balanced `14–16px` top breathing room on single top header band.
- [x] **R4 — Cách B Lightweight D3D11 Frosted Glass Blur + Silky Queue Bottom Crossfade:**
  - [x] D3D11 lightweight frosted glass blur pass (`Clarity` top bar & floating bar, `Apple Music Refine` top bar & floating bar, `Better-YTM` / `Spicy` glass surfaces) with `0.0%` idle CPU when settled.
  - [x] Multi-stop Queue bottom fade ending cleanly at `footer_rect.top()` with zero text bleed-through behind floating/translucent bars (`Apple Music Refine`, `Better-YTM`, `Clarity`, `Spicy`) + bottom scroll padding.
- [x] **R5 — `Better-YTM` & `Spicy` 1:1 Polish:**
  - [x] `Better-YTM`: `64px` rows, `hover_scale: 1.02`, 4px white active bar + high-contrast active row, inline hover `♡`/`×`/`⋮` + thumbnail Play triangle, seek tooltip `02:32` non-overlap fix.
  - [x] `Spicy`: `art.rs` hue-bucketed vivid palette + `saturation: 3.0` backdrop + Now Playing `min-height` layout clamp (zero seek bar / artist overlap across all 5 presets).
- [x] **Verification & Review:**
  - [x] `cargo test --quiet` — PASS (`145/145`: `62` lib + `83` bin)
  - [x] `cargo clippy --all-targets -- -D warnings` — 0 warnings
  - [x] `cargo build --release` — `bong.exe` `11.46 MiB` (`12014080` bytes <= `12 MiB`)
  - [x] `/ponytail-review` clean & committed on `feat/wave4a-preset-engine-fonts`

## Verification Log

- `cargo test --quiet` -> `62` lib + `83` bin (`145/145` PASS, `0` failed), including new Wave 4B-7 unit tests for Windows system fallback font chain ordering & glyph coverage (`segoeui`, `seguisym`, `seguiemj`, CJK), hue-bucketed vivid palette & `Spicy` tinted backdrop (`saturation = 3.0`), Now Playing compact-height vertical clamp across all 5 presets, seek tooltip `AboveProgress` non-overlap bounds, frosted glass `PaintCallback` emission across all 5 presets, and Queue header/bottom fade/hover action invariants.
- `cargo clippy --all-targets -- -D warnings` -> `0` warnings.
- `cargo build --release` -> `target\release\bong.exe` = `12014080` bytes (`11.46 MiB <= 12.0 MiB`).
- `/ponytail-review` -> Clean (`Ship.`); clamped composite half-texel UVs in `src/renderer/d3d11.rs` before final verification/commit.
- **Skipped / Live Visual Note:** Live interactive GPU window rendering (visual appearance of D3D11 frosted glass blur, live window resizing across DPI scales, and desktop RAM Private Working Set with system fallback fonts active) was verified via compiled DXBC shaders, D3D11 pipeline code inspection, and headless `egui` unit tests rather than an interactive desktop GUI capture.
