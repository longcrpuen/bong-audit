# Bông — Current State

- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Latest Code Commit (Wave 4B Step 2A):** `391358c` (`feat(ui): Wave 4B-2A Apple Music Refine 1:1`)
- **Previous:** `e47d8cf` (Step 1B notch/scrollbar), `fa18050` (Step 1A GPU/Kawase).
- **Verification:** `cargo check --all-targets` (0 warnings), `cargo clippy --all-targets -- -D warnings` clean, `cargo test` all pass. Ponytail-review (self-run on diff): no new `unwrap()`, no banned non-UNORM color helpers.
- **Test Suite:** `168` passing (`62` lib + `106` bin). New/updated: all_bold → `bold` (theme + fonts), AMR page/bar tokens + other presets keep contrast/scale `1.0`, `zoom_uv` + contrast bake, related-vs-queue dedup.
- **Release Binary:** `target\release\bong.exe` = `11.27 MiB` (`11,816,448` bytes `<= 12 MiB`).
- **Delivered in Step 2A (Apple Music Refine only):**
  - `all_bold`: `light/regular/medium/semibold` and Body/Button/Small text styles resolve to `bold` (Inter ExtraBold 800); font families `Proportional/regular/light/medium/semibold/bold` all map to the bold chain (no thin fallback). `SF Pro Display` is not bundled; Inter bold is the fallback.
  - Backdrop: new `page_contrast` (`1.3`, baked into the 32x32 texture, part of its cache key) and `page_scale` (`1.6`, UV centre crop via `zoom_uv`); `np_dim` `0.57`. Other presets default to `1.0`/`1.0` (unchanged).
  - Already matching the JSON from earlier waves (verified, untouched): floating pill bar tokens, sidebar, capsule top bar/search, cover/card/queue/menu tokens, Dual Kawase glass.
  - Now Playing `Liên quan`: `Có thể bạn cũng thích` excludes tracks already in `Tiếp theo` (`dedup_related`); `Thêm từ [Nghệ sĩ]` unchanged.
- **Not verified:** visual check in the running app (page backdrop look, bold weight on all surfaces); `scrim`/`scrim_gradient` in Now Playing were not changed. Old `bong.old.exe` left in `target\release` (locked exe was renamed).
- **Next Step (Wave 4B Step 2B):** `Better-YTM` preset styling pass (then Spicy, Clarity, Fluent).
