# Bông — Current State

- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Latest Code Commit (Wave 4B Step 2A-fix2):** `8debb65` (`fix(ui): Apple Music Refine backdrop 0.45, square card bottom padding, and duration regular font`)
- **Previous:** `109c962` (Step 2A-fix), `391358c` (Step 2A), `e47d8cf` (Step 1B), `fa18050` (Step 1A).
- **Verification:** `cargo check --all-targets` (0 warnings), `cargo clippy --all-targets -- -D warnings` clean, `cargo test` all pass. Ponytail-review (self-run on diff): no new `unwrap()`, no banned non-UNORM color helpers.
- **Test Suite:** `170` passing (`62` lib + `108` bin). Added/updated: AMR `page_cover_alpha == 0.45`, AMR outer static backdrop renders at `0.45` without double-dimming scrim, square card `+6.0`px bottom padding (`SQUARE_CARD_H = 204.0`) with concentric corners, track-row/queue/search duration timestamps use `theme.regular(12.0)`.
- **Release Binary:** `bong.exe` = `11.27 MiB` (`11,816,960` bytes <= 12 MiB).
- **Step 2A-fix2 delivered:**
  - `AppleMusicRefine` outer page backdrop: `page_cover_alpha` raised `0.14` -> `0.45` (`1.0 - page_dim 0.55`) in `preset.rs`, and `CoverBackdrop::step` / `paint_layer` in `backdrop.rs` omits redundant `scrim` when `cover_alpha < 0.999` on AMR outer pages so Dark Mode blurred cover paints full-screen behind transparent `CentralPanel` and `0.28` glass `Sidebar` without double-dimming (`Now Playing` `cover_alpha == 1.0` keeps `np_dim = 0.57`).
  - Square card hover bottom padding: `SQUARE_CARD_H` raised `198.0` -> `204.0` with `12.0`px bottom inner padding (`+6.0`px) in `widgets.rs`, preserving concentric outer corners (`R_outer = R_inner + 6`).
  - Track-row duration font parity: replaced `theme.mono(12.0)` with `theme.regular(12.0)` in `widgets.rs`, `queue.rs`, and `pages/search.rs` so duration timestamps inherit `all_bold` cleanly like the Player Bar timer.
- **Step 2A-fix delivered:** Player Bar time uses `theme.regular(12)` + `byline_color()` (single alpha); light capsule fill = `unorm_white(cap_alpha)`; queue rows use `min(queue_look.radius, row_look.radius)`, AMR row radius `8`; Home tile gap `14`; scrollbar dormant handle `0.0` (this egui has no `fade`); dark `Static` backdrop gets `STATIC_LUMA_FLOOR=56`; artwork URL -> `-t500x500` (in `src/ui/artwork.rs`).
- **Delivered in Step 2A (Apple Music Refine only):**
  - `all_bold`: `light/regular/medium/semibold` and Body/Button/Small text styles resolve to `bold` (Inter ExtraBold 800); font families `Proportional/regular/light/medium/semibold/bold` all map to the bold chain (no thin fallback). `SF Pro Display` is not bundled; Inter bold is the fallback.
  - Backdrop: new `page_contrast` (`1.3`, baked into the 32x32 texture, part of its cache key) and `page_scale` (`1.6`, UV centre crop via `zoom_uv`); `np_dim` `0.57`. Other presets default to `1.0`/`1.0` (unchanged).
  - Already matching the JSON from earlier waves (verified, untouched): floating pill bar tokens, sidebar, capsule top bar/search, cover/card/queue/menu tokens, Dual Kawase glass.
  - Now Playing `Liên quan`: `Có thể bạn cũng thích` excludes tracks already in `Tiếp theo` (`dedup_related`); `Thêm từ [Nghệ sĩ]` unchanged.
- **Not verified:** visual check in the running app (page backdrop look, bold weight on all surfaces); `scrim`/`scrim_gradient` in Now Playing were not changed. Old `bong.old.exe` left in `target\release` (locked exe was renamed).
- **Next Step (Wave 4B Step 2B):** `Better-YTM` preset styling pass (then Spicy, Clarity, Fluent).
