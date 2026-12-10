# Bông — Current State

- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Latest Code Commit (Wave 4B Step 1A):** `fa18050` (`feat(ui,d3d11): Wave 4B-1A game-safe 0% occluded GPU, playback repaint gating & Dual Kawase blur`)
- **Verification Status:** `cargo check --all-targets` (`0` warnings), `cargo clippy --all-targets -- -D warnings` (`0` warnings), `/ponytail-review` clean.
- **Test Suite:** `161` passing (`62` lib + `99` bin, `0` failed), including occlusion/minimize render-halt & wakeup, refresh-rate `FramePacer`, `equalizer_shown` off-screen gating, `<= 2 Hz` static-playback progress ticks, 5-level Dual Kawase math, Dark/Light glass routing, and D3D11 WARP DXBC validation.
- **Release Binary:** `target\release\bong.exe` = `11.26 MiB` (`11,811,328` bytes `<= 12.0 MiB` budget).
- **Delivered in Step 1A:**
  - `VisibilityGate` in `src/main.rs` + `D3d11Renderer::set_hidden` halt 100% of `egui`, tessellation, D3D11 passes, `Present()`, and `WaitUntil` timers while occluded or minimized, waking immediately with 1 clean redraw on restore.
  - `FramePacer` (`0.9 / hz` non-blocking `WaitUntil` coalescing) caps pointer-move floods when VSync is forced Off; `equalizer_shown(ctx)` + `playback_progress_repaint_delay` cut static-page playback presents to `1–2 Hz`.
  - Ported 5-level (`1/2..1/32`) Dual Kawase D3D11 HLSL/DXBC blur (`glass_blit_ps`, `glass_down_ps`, `glass_up_ps`, `glass_show_ps`) scoped strictly to snapped panel sub-regions.
- **Next Step (Wave 4B Step 1B):**
  - Unified `ytm-rs` top-right window controls notch (`[Avatar | − □ ×]` in main shell, `[⋯ / chips | − □ ×]` in Now Playing, 12-segment flare curve, UNORM fill), global vertical scrollbar clearance below window controls across all 5 presets & Dark/Light, and shared shell polish (concentric radii, `"Cài đặt"` `bottom_up`, 3-bar dual-sine EQ, sidebar font/weight sync).
