# Bông — Current State

- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Latest Code Commit (Wave 4B Step 2A-fix):** `109c962` (`fix(ui): Wave 4B-2A-fix refine polish`)
- **Previous:** `391358c` (Step 2A), `e47d8cf` (Step 1B), `fa18050` (Step 1A).
- **Verification:** `cargo check --all-targets` (0 warnings), `cargo clippy --all-targets -- -D warnings` clean, `cargo test` all pass. Ponytail-review (self-run on diff): no new `unwrap()`, no banned non-UNORM color helpers.
- **Test Suite:** `171` passing (`62` lib + `109` bin). New: artwork `-large`->`-t500x500`, AMR row radius <= 8, AMR `central_fill` transparent with `Static`, backdrop luma floor.
- **Release Binary:** `bong.exe` = `11.27 MiB` (`11,816,960` bytes).
- **Step 2A-fix delivered:** Player Bar time uses `theme.regular(12)` + `byline_color()` (single alpha); light capsule fill = `unorm_white(cap_alpha)`; queue rows use `min(queue_look.radius, row_look.radius)`, AMR row radius `8`; Home tile gap `14`; scrollbar dormant handle `0.0` (this egui has no `fade`); dark `Static` backdrop gets `STATIC_LUMA_FLOOR=56`; artwork URL -> `-t500x500` (in `src/ui/artwork.rs`).
- **Delivered in Step 2A (Apple Music Refine only):**
  - `all_bold`: `light/regular/medium/semibold` and Body/Button/Small text styles resolve to `bold` (Inter ExtraBold 800); font families `Proportional/regular/light/medium/semibold/bold` all map to the bold chain (no thin fallback). `SF Pro Display` is not bundled; Inter bold is the fallback.
  - Backdrop: new `page_contrast` (`1.3`, baked into the 32x32 texture, part of its cache key) and `page_scale` (`1.6`, UV centre crop via `zoom_uv`); `np_dim` `0.57`. Other presets default to `1.0`/`1.0` (unchanged).
  - Already matching the JSON from earlier waves (verified, untouched): floating pill bar tokens, sidebar, capsule top bar/search, cover/card/queue/menu tokens, Dual Kawase glass.
  - Now Playing `Liên quan`: `Có thể bạn cũng thích` excludes tracks already in `Tiếp theo` (`dedup_related`); `Thêm từ [Nghệ sĩ]` unchanged.
- **Not verified:** visual check in the running app (page backdrop look, bold weight on all surfaces); `scrim`/`scrim_gradient` in Now Playing were not changed. Old `bong.old.exe` left in `target\release` (locked exe was renamed).
- **Next Step (Wave 4B Step 2B):** `Better-YTM` preset styling pass (then Spicy, Clarity, Fluent).
