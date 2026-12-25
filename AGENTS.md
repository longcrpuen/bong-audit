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

## Verification

Run `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
`cargo build --release`. Review the full diff, commit scoped changes only,
and push the active branch with `git push audit <branch>`.
