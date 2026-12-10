# Progress — Wave 4B-8 (UI 1:1 Parity, RAM/GPU Performance Lock, Queue Dissolve & Settings/Home Polish)

- **Status:** `COMPLETED`
- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Worktree:** `C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`
- **Base Commit:** `de3ffa1` (Wave 4B-7 `COMPLETED`)
- **Final Commit:** `5179519`

## Checklist

- [x] **R1 — RAM (`<= 70 MB`) & GPU/CPU (`0.0%` Idle) Performance Lock:**
  - [x] Zero-copy Win32 `MapViewOfFile` + `FontData::from_static` for Windows fallback & Segoe UI fonts (`fonts.rs`), removing `PlusJakartaSans` (`-253 KB`) with serde alias.
  - [x] Paused `0 Hz` sleep fix (remove `|| state.active_voices > 0` in `app.rs`, `200ms` steady tick), equalizer VSync fix (`icons.rs`, `83ms`), default `anim_bg: false`, Fullscreen Now Playing occlusion culling (`mod.rs`).
  - [x] D3D11 frosted glass `1/4`-res 2-pass H+V + dirty-cached SRV (`d3d11.rs`).
- [x] **R2 — Queue Dissolve, Clean Headers & Circular `Auto-Vibe`:**
  - [x] Delete opaque black `paint_queue_bottom_fade`; implement shape alpha dissolve `[cutoff_y - 40 .. cutoff_y]` + `cutoff_y = footer_top - 6px` clip with X-intersection guard across Outer & Fullscreen Queue.
  - [x] Remove `"16"` count badge everywhere (`queue.rs`, `now_playing.rs`, `player_bar.rs`) and `"Tiếp theo"` heading in Fullscreen Queue.
  - [x] Shared `render_auto_vibe_row` with `18x18px` circular M3E-style check button (zero icon) across Outer Queue, Fullscreen Queue, and Settings.
- [x] **R3 — Per-Preset 1:1 Surfaces, Accent, Typography & Full-Height `current_bar`:**
  - [x] `Apple Music Refine`: fixed `#FF3048` accent (active track + Shuffle/Repeat toggles, keeping `Bare` play button) + `all_bold` `bold_chain` (`800`) / `Monospace` fix.
  - [x] `Spicy`: transparent Outer Queue (`surface_alpha = 0.0`, remove `0.5` clamp & left shadow).
  - [x] `Clarity`: darkened muted cover-synced outer bg (`page_saturation: 0.85`, `page_cover_alpha: 0.38`, `page_dim: 0.84`) + frosted glass `top_bar` (`under_top: true`).
  - [x] `Fluent`: `top_bar_solid: true` (`100%` opaque Windows 11 chrome).
  - [x] Full-height `current_bar` (`row_rect.height()` from `row_rect.min`) across all track-row renderers (`Better-YTM = 4px #FFFFFF`, `Fluent = 3px accent`, others `0`).
- [x] **R4 — Per-Preset Hover Parity & Scrollbar Hitbox Fix:**
  - [x] `CardLook`, `NavItemLook`, `ControlsLook`, `MenuLook` wired across all 5 presets (`Better-YTM`, `Spicy`, `Clarity`, `Apple Music Refine`, `Fluent`).
  - [x] `ScrollStyle` (`floating_width = 6`, `bar_width = 11`, `bar_outer_margin = 5`, `dormant_handle_opacity = 0.24`), East `RESIZE_EDGE_PX = 4.0`, Outer Queue `side_pad` inside `ScrollArea`.
- [x] **R5 — Unified Classic Settings Page & Home Page Card Parity:**
  - [x] Unified translucent Classic Settings cards (no `2px` background slits, no `Plus Jakarta Sans`, clean labels).
  - [x] Home `SQUARE_CARD_H = 198.0`, animated `CardLook` hover, `"Phát tất cả"` on `"Gợi ý theo vibe"`, square card `⋮` context menu.
- [x] **Verification & Review:**
  - [x] `cargo test --quiet` — PASS (`147/147`: 62 lib + 85 bin)
  - [x] `cargo clippy --all-targets -- -D warnings` — 0 warnings
  - [x] `cargo build --release` — `11.23 MiB` (`11,772,928 bytes <= 12 MiB`)
  - [x] `/ponytail-review` clean & committed on `feat/wave4a-preset-engine-fonts`

## Verification Log

- **Implementation commit:** `5179519` (`feat(ui): Wave 4B-8 UI 1:1 parity, Win32 mmap fonts, D3D11 glass cache & queue dissolve`, 19 files in `src/`).
- **`cargo test --quiet`:** PASS — `62` lib tests + `85` bin tests = `147/147` passed, `0` failed.
- **`cargo clippy --all-targets -- -D warnings`:** PASS — `0` warnings.
- **`cargo build --release`:** PASS — `target\release\bong.exe` = `11.23 MiB` (`11,772,928` bytes, down from `11.46 MiB`).
- **`/ponytail-review`:** Checked UNORM safety (`0` new `from_rgba_unmultiplied` / `from_white_alpha`), Win32 `MapViewOfFile` `'static` handle/lifetime safety, D3D11 cache-hit pipeline bindings, paused `0 Hz` repaint guard, and Fullscreen Queue dissolve & header assertions; Ship.
