# BONG repository rules

- Use Windows 11 and Windows PowerShell 5.1. Run commands on separate lines or
  use `;`. Never chain commands with `&&`.
- Keep the stack pure Rust with D3D11 UNORM, `winit 0.30.13`, and `egui 0.31.1`.
- Follow M3E Strict v4.2. Use pure tonal elevation, zero blur, and zero
  background canvas loops. Paused rendering must use 0.0% CPU/GPU.
- Never add `#![allow(dead_code)]` to `src/ui/m3e/mod.rs`.
- Keep non-test `LayerId::new` and `move_to_top` in `src/ui/m3e/layers.rs`.
  Keep the single `M3eLayer::Playbar` above the fully opaque `FocusSheet`.
- Keep colors UNORM-safe. Use `unorm_tint` for translucent tints.
- Never create progress or handoff Markdown under `docs/promt/` or
  `docs/progress/`.

## UI Craft Guardrails

- **Rule A — Single Scroll-Edge Fade Helper:** Every `ScrollArea` inside a
  rounded card (`Up Next`, `Liked`, `RCM`, `Studio`, `Library`) MUST call the
  shared `paint_scroll_edge_fades(painter, clip_rect, card_bg, fade_h)` AFTER
  `ScrollArea::show` closes, with a solid `2px` 100%-opaque `card_bg` cap
  flush at both `clip_rect.top()` and `clip_rect.bottom()` plus trailing bottom
  inner spacing (`>= 12px`). Never hand-roll partial-alpha fades or clip raw
  thumbnails at the bottom edge.
- **Rule B — 60-30-10 Tonal Color Role Contract:** No widget may invent ad-hoc
  pitch-black tracks (`#12050A`) or discordant traffic-light accent combos.
  Keep 60% tinted neutral surfaces, 30% harmonious tonal containers
  (`primary_container` / `secondary_container`), and 10% accent (`primary`
  hero, `tertiary` subtle highlight). All fills and tracks must maintain
  `>= 4.5:1` text contrast and avoid visual vibration.
- **Rule C — Swatch & Hero Clock Craft:** All swatch previews (`11 Palettes`
  and `9 Schemes`) MUST share the same crisp modular Bauhaus × M3E geometric
  language on real tinted scheme surfaces (never pitch-black boxes, never
  organic blobs, never diagonal knife-cuts). Hero clocks (`Condensed Split`)
  MUST fill `64–70%` of interior block height with both `HH` and `MM` on the
  same tall condensed display axis.

## Verification

Run `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
`cargo build --release`. Review the full diff, commit scoped changes only,
and push the active branch with `git push audit <branch>`.
