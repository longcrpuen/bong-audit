# Progress — Wave 4B-2 (`prom4b2.md`)

- **Branch / Worktree**: `feat/wave4a-preset-engine-fonts` (`C:\Users\baolo\.gemini\antigravity\worktrees\bong\execute_prompt_prom4a`)
- **Status**: `CODE DONE — release build blocked by running bong.exe (PID locked target\release\bong.exe)`
- **Last Updated**: `2026-12-09`

## Checklist

- [x] **1. Remove `ThemeRipple` completely** (struct, state, origin capture, overlay, test; settings returns 3-tuple)
- [x] **2. Fix Sidebar 1:1 `ytm-rs`**
  - [x] `nav_radius` 10 default (6 Refine/Better-YTM, 4 Fluent), height 40, gap 3, active fill `white(0.09)`/`black(0.07)`
  - [x] Divider above `Cài đặt` removed; bottom clearance via `page_bottom_spacer()` when floating
  - [x] `NavStyle::{Pill, Inverse, LeftBar}`
- [x] **3. Zero-Overlap Preset Card Grid** — root cause: description text lived in an unclipped child `Ui` and spilled out of the 152px card into the next row. Now every card is one `allocate_exact_size(card_w, 168)` painted via a clipped painter (`render_preset_grid`).
- [x] **4. Exactly 8 presets** (`ytm-rs`, `apple-music-refine`, `better-ytm`, `clarity`, `spicy`, `fluent`, `spinning-record`, `minimal`)
  - [x] Removed AppleTify/Darky/Apple Music/Lucid/Classic; serde aliases kept
  - [x] Refine: `bar_alpha 0.88` (also in Now Playing), white bottom progress, borderless centered song (gray box removed)
  - [x] Better-YTM: 20% (140–260px) centered progress, `0:30 / 2:54` above it, transport below, `NavStyle::Inverse`, alpha 0.86/0.35 NP
  - [x] Clarity: white monochrome, mini spinning vinyl disc (10s/rev), power-guarded by `should_spin_disc`
  - [x] Spicy: `cover_controls` (33px bold title, 23px artist, bare Prev/Play/Next + progress under cover), card hover centered play glyph, `card_radius 10`
- [ ] **5. Verification & Release Build**
  - [x] `cargo test --quiet` — PASS (61 + 94 tests)
  - [x] `cargo clippy --all-targets -- -D warnings` — 0 warnings
  - [ ] `cargo build --release` — blocked: `Access is denied (os error 5)`, a running `bong.exe` locks the output. Existing exe (old, 11,938,304 B) not a valid measurement.
  - [x] Commit on `feat/wave4a-preset-engine-fonts`

## Execution Log

- Not done: Clarity `time_at = UnderTransport` (time stays in right controls); Spicy NP progress bar is display-only (seek via Player Bar).
- Not visually verified in the running app; only headless tests.
