# Wave 2 Progress Tracker (`bong`) — Thin Native D3D11 Shell + Asymmetric DJ Auto-Mix + Search Autocomplete + Frameless M3E UI

## Checklist
- [x] Target branch `feat/wave2-d3d11-shell-automix` created from Wave 1.4 `main` baseline (`676e228`) in worktree `C:\Users\baolo\.gemini\antigravity\worktrees\bong\wave2_d3d11_shell_automix`
- [x] Replaced `eframe` / `egui-wgpu` / `wgpu` / `gpu-allocator` with thin `winit` (`0.30.13`) + `egui` (`0.31.1`) + `egui-winit` (`0.31.1`, `clipboard` feature only) + native `windows` (`0.58.0`) D3D11/DXGI/DWM bindings
- [x] Implemented native Direct3D 11 egui renderer (`src/renderer/mod.rs`, `src/renderer/d3d11.rs`) using strict single-adapter `IDXGIFactory6::EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)` + `D3D11_CREATE_DEVICE_SINGLETHREADED` + `DXGI_SWAP_EFFECT_FLIP_DISCARD`
- [x] Wired event-driven `winit` loop (`src/main.rs`) with `EventLoopProxy<UserEvent>` UI wakeup, `ControlFlow::Wait` 0 Hz idle when paused, and ~18 Hz (`55 ms`) timed repaint only during playback/animation
- [x] Implemented 3-phase Asymmetric DJ "Hold-Out / Early-In" Auto-Mix curve + Phase 3 LP sweep (`18 kHz -> 700 Hz`) + smooth LR4 phase blend (`src/audio/mixer.rs`)
- [x] Removed `450–800 ms` manual-skip cap so manual track switches respect `Auto-Mix` slider up to `4500 ms`, and raised backward seek crossfade to `75 ms` / cancel delay to `110 ms` (`src/audio/mod.rs`) with full `HlsSegmentCache` segment caching (`src/audio/decoder.rs`)
- [x] Implemented live SoundCloud API v2 autocomplete `ScClient::search_suggestions` (`/search/queries`) with 180 ms debounce, generation discard, keyboard/mouse dropdown, and silent error fallback (`src/sc_api/mod.rs`, `src/ui/search_bar.rs`)
- [x] Implemented frameless Windows 11 `ytm-rs`-style shell + slim `68px <-> 200px` Navigation Rail + M3E `Bông Warm` tonal palette + 3-role Vietnamese system typography + Squircle-Morph Play/Pause + Wavy Progress Seek Bar (`src/ui/{mod,theme,shell,search_bar,player_bar,views}.rs`, `src/app.rs`)
- [x] Preserved Windows SMTC (`souvlaki`) via `winit` Win32 `HWND`, SQLite WAL persistence, and zero non-test `.unwrap()` calls
- [x] Verified `cargo check --all-targets`, `cargo test` (**56/56 PASS**), `cargo clippy --all-targets -- -D warnings`, `cargo build --release`, and live Windows 11 4s probe

---

## Changed & Added Files
- `Cargo.toml`, `Cargo.lock` — Removed `eframe`, `wgpu`, `egui-wgpu`, `gpu-allocator`; added `winit`, `egui-winit` (`clipboard`), and `windows 0.58` Win32 D3D11/DXGI/DWM/Fxc features.
- `src/renderer/mod.rs`, `src/renderer/d3d11.rs` — Custom D3D11 egui renderer: single-adapter `MINIMUM_POWER` selection, `D3D_DRIVER_TYPE_UNKNOWN`, `D3D11_CREATE_DEVICE_SINGLETHREADED`, `IDXGISwapChain1` flip-discard (`BufferCount = 2`, `R8G8B8A8_UNORM`, VSync), premultiplied alpha blend, scissor clipping, dynamic VB/IB single-map upload, incremental `TexturesDelta` updates, zero-work minimized resize.
- `src/audio/mixer.rs` — Replaced `aligned_bass_swap_progress` with `asymmetric_fade_in_gains`, `asymmetric_fade_out_gains`, and `asymmetric_outgoing_lp_hz` (`18 kHz -> 700 Hz` 1-pole LP sweep in Phase 3); added click-free `crossover_mix` transition between dry and `Lr4Crossover`; set `SEEK_CROSSFADE_MS = 75` and `MANUAL_SWITCH_MAX_MS = 4_500`; added unit tests (`asymmetric_phase3_lowpass_sweep_and_short_overlap_equal_power` + updated 3-phase `equal_power_bass_swap_smooth_energy_and_attenuates_outgoing_low_band`).
- `src/audio/mod.rs` — Raised `SEEK_CANCEL_DELAY_MS` to `110 ms`; updated `compute_automix_params` so manual Next/switches use `user_crossfade_ms.clamp(20, 4500)` (engaging Asymmetric Bass-Swap when `>= 1200 ms`), rapid skips (`< 600 ms`) stay `250 ms` with `0.0` glue, and auto-advance uses full `0..=8000 ms`; added unit tests `automix_params_respect_user_slider_on_manual_and_auto_transitions` and `backward_seek_holds_deck_a_uninterrupted_and_crossfades_75ms`.
- `src/audio/decoder.rs` — Routed all HLS segments (`rel_idx >= 0`) through `ensure_hls_segment_entry` so forward playback caches segments inside the 3 MB LRU `HlsSegmentCache` for zero-network backward seeks; added unit test `hls_forward_playback_caches_segments_for_zero_network_backward_seek`.
- `src/sc_api/mod.rs` — Added `SoundCloudClient` alias, `ScClient::search_suggestions` (`GET /search/queries`), deduplicating parser, and unit test `parses_search_queries_suggestions_with_dedup_and_vietnamese`.
- `src/ui/mod.rs`, `src/ui/theme.rs`, `src/ui/shell.rs`, `src/ui/search_bar.rs`, `src/ui/player_bar.rs`, `src/ui/views.rs` — Frameless rounded Win11 shell (`44px` top bar, drag/double-click maximize, 5px edge resize, `- [] x` controls), `68px <-> 200px` Navigation Rail (`Trang chủ`, `Tìm kiếm`, `Thư viện`, `Cài đặt`), `Bông Warm` tonal palette (no blur, no drop shadows, no borders), 3-role Vietnamese system fonts (`SegUIVar.ttf`, `segoeuib.ttf`, `CascadiaMono.ttf`), 180 ms debounced autocomplete dropdown, Squircle-Morph Play/Pause, and M3E Wavy Progress Seek Bar with `pending_seek` latch.
- `src/app.rs`, `src/main.rs` — Refactored `BongApp` as pure UI/state coordinator (removing `eframe::App`), added `Ctrl+K` focus-search shortcut, and replaced `eframe::run_native` with `winit 0.30` `ApplicationHandler<UserEvent>` + Win32 `DwmSetWindowAttribute` (`DWMWCP_ROUND` + `DWMWA_USE_IMMERSIVE_DARK_MODE`).

---

## Verification Results
- **Non-test `.unwrap()` audit (`src/`)**: **0** occurrences in non-test code.
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**56 passed; 0 failed; 0 ignored**):
  - `src/lib.rs` (**53 passed**, 0 failed):
    - `db::tests`: 7 passed
    - `sc_api::client_id::tests`: 6 passed
    - `sc_api::stream::tests`: 5 passed
    - `sc_api::tests`: 3 passed (added `parses_search_queries_suggestions_with_dedup_and_vietnamese`)
    - `audio::resampler::tests`: 3 passed
    - `audio::decoder::tests`: 9 passed (added `hls_forward_playback_caches_segments_for_zero_network_backward_seek`)
    - `audio::mixer::tests`: 15 passed (added `asymmetric_phase3_lowpass_sweep_and_short_overlap_equal_power`)
    - `audio::tests`: 5 passed (added `automix_params_respect_user_slider_on_manual_and_auto_transitions` & `backward_seek_holds_deck_a_uninterrupted_and_crossfades_75ms`)
  - `src/main.rs` (**3 passed**, 0 failed):
    - `app::tests`: 3 passed (`loads_windows_system_font_for_vietnamese_glyphs`, `keyboard_shortcuts_fire_only_when_text_edit_unfocused`, `seek_slider_click_and_drag_latch_prevents_jump_back_until_confirmed_or_timeout`)
- **`cargo build --release`**: **PASS** (exit 0 in `3m 30s`)
  - `target\release\bong.exe`: **`9,186,816` bytes (`8.76 MiB`)** (down `-3,431,936` bytes / `-3.27 MiB` vs Wave 1.4's `12.03 MiB`).

---

## Live Windows 11 Release Probe (`RUST_LOG=bong=info`, ~4s runtime)
- **Selected D3D11 Adapter**:
  `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check (`(Get-Process bong).Modules | Where-Object { $_.ModuleName -like "*nv*" }`)**:
  **`NV_DLL_COUNT=0`** (0 NVIDIA DLLs loaded).
- **Loaded GPU/DWM Modules**:
  `D3D10Warp.dll, d3d11.dll, d3dcompiler_47.dll, dwmapi.dll, dxgi.dll, igc64.dll, igd10iumd64.dll, igd10um64xe.DLL, igdgmm2_64.dll, igdgmm64.dll`
- **Loaded Fonts**:
  `C:\Windows\Fonts\SegUIVar.ttf, C:\Windows\Fonts\segoeuib.ttf, C:\Windows\Fonts\CascadiaMono.ttf`
- **Checkpoints & 4s Idle Telemetry**:
  - **Checkpoint A** (process start): `PrivateWS=1.3 MB, WS=17.2 MB, Commit=1.9 MB`
  - **Checkpoint B** (Tokio + SQLite + `ScClient` + 48 kHz WASAPI `AudioEngine`): `PrivateWS=1.9 MB (+0.6 MB), WS=20.8 MB (+3.7 MB), Commit=2.7 MB (+0.8 MB)`
  - **Checkpoint C** (right after `winit` + D3D11 + 3-role fonts + SMTC): **`PrivateWS=29.5 MB`** (`window+D3D11 delta=+21.6 MB`, `font+SMTC delta=+6.0 MB`), `WS=70.6 MB`, `Commit=54.0 MB` (down from Wave 1.4's `117.5 MB PrivateWS`, **`-88.0 MB`**, well under `<= 45 MB` target and `<= 55 MB` cap).
  - **4s Live Idle** (`Get-Process` + `Win32_PerfFormattedData_PerfProc_Process`): **`PrivateWS=41.26 MiB`** (down from Wave 1.4's `127.81 MiB`), `WS=95.42 MiB`, `Commit=66.17 MiB`.

---

## Remaining Caveats / Untested Live Items
- Live SoundCloud API v2 `/search/queries` autocomplete, live HLS/Progressive audio playback, and interactive mouse/keyboard drag/resize behavior in the frameless D3D11 shell were verified via unit tests and headless startup probe; interactive GUI rendering and live SoundCloud CDN streaming should be spot-checked manually by launching `.\target\release\bong.exe`.
- `assets/fonts/` does not exist in the repo yet, so `build_vietnamese_font_definitions()` uses Windows 11 system fonts (`SegUIVar.ttf`, `segoeuib.ttf`, `CascadiaMono.ttf`) with full Vietnamese coverage; dropping custom `.ttf` files into `assets/fonts/` (`BeVietnamPro-Regular.ttf`, `BricolageGrotesque-SemiBold.ttf`, `JetBrainsMono-Regular.ttf`) will pick them up automatically in Wave 3.

---

## Wave 2.5 Turn 1 (Core)

### Checklist
- [x] Precompiled `vs_main` (`vs_4_0`) and `ps_main` (`ps_4_0`) into static DXBC `.cso` bytes (`src/renderer/shaders/{vs,ps}.cso`), removed `D3DCompile` runtime compilation and `Win32_Graphics_Direct3D_Fxc` (`d3dcompiler_47.dll` completely absent at runtime)
- [x] Replaced `std::fs::read` + `FontData::from_owned` with zero-copy Win32 `CreateFileW` + `CreateFileMappingW(PAGE_READONLY)` + `MapViewOfFile(FILE_MAP_READ)` -> `FontData::from_static` (`Cow::Borrowed`) with `std::fs::read` fallback (`src/ui/theme.rs`, `Cargo.toml`)
- [x] Lowered `max_texture_side` to `2048` (`src/main.rs`), shrank `D3d11Renderer::scratch_rgba` back to `<= 64 KiB` after texture uploads, and added `IDXGIDevice3::Trim()` on 0 Hz idle transitions (`src/renderer/d3d11.rs`, `src/main.rs`)
- [x] Fixed DSP Auto-Mix remix clash (`src/audio/mixer.rs`): `MANUAL_SWITCH_MAX_MS = 2_000`, `AMBIENT_GLUE_MANUAL_WET = 0.02`, complementary mid/high ducking (`<= +0.4 dB` ceiling), equal-power sub-bass swap (`0.707` midpoint, `0 dB` bass), and early `t = 0.15` 2-pole (`12 dB/oct`) outgoing LP sweep (`18000 -> 2200 -> 550 Hz`)
- [x] Updated `AudioEngine` (`src/audio/mod.rs`) with non-restarting `set_queue_and_play` when active/loading track matches, `loading_track: Option<Track>` preserving outgoing Deck A `active_track`/`position_ms` during `TransitionGate::PreparingIncoming`, and Vibe Auto-Queue (`set_auto_radio_enabled` + `/tracks/{id}/related` queue extension & Deck B auto-arm)
- [x] Migrated `play_history` SQLite schema idempotently (`src/db/mod.rs`, `src/models.rs`) to deduplicate on `track_id` (`UNIQUE INDEX`), store `artwork_url` + `transcodings_json`, upsert via `ON CONFLICT(track_id) DO UPDATE`, add `PlayHistoryEntry::to_track()`, persist `auto_radio_enabled`, and rename local DB `PlaylistSummary` -> `LocalPlaylistSummary`
- [x] Added SoundCloud API v2 `ArtistSummary`, `PlaylistSummary`, `fetch_related_tracks`, `search_users`, `search_playlists`, `fetch_user_tracks`, and `fetch_playlist_tracks` (`src/sc_api/mod.rs`, `src/models.rs`)
- [x] Wired `PlayHistoryEntry::to_track()` direct playback in `src/app.rs` without UI layout rewrites

### Changed & Added Files (Turn 1 Core)
- `Cargo.toml`, `Cargo.lock` — Removed `Win32_Graphics_Direct3D_Fxc`; added `Win32_Security`, `Win32_Storage_FileSystem`, `Win32_System_Memory`.
- `src/renderer/shaders/vs.cso`, `src/renderer/shaders/ps.cso`, `src/renderer/d3d11.rs` — Static `include_bytes!` DXBC shaders, `scratch_rgba.shrink_to(64 * 1024)` post-upload trim, and `D3d11Renderer::trim()` via `IDXGIDevice3::Trim()`.
- `src/ui/theme.rs` — Zero-copy Win32 file mapping (`map_font_file_static`) feeding `FontData::from_static` with `OnceLock` handle cache and `std::fs::read` fallback.
- `src/main.rs` — Lowered `max_texture_side` to `2048` and triggered `rt.renderer.trim()` once when entering `ControlFlow::Wait` 0 Hz idle.
- `src/audio/mixer.rs` — Tightened manual overlap (`2_000 ms`, `0.02` glue), updated 3-phase complementary ducking + equal-power bass-swap curves, upgraded outgoing high-band LP to cascaded 2-pole starting at `t = 0.15`, and updated/added unit tests.
- `src/audio/mod.rs` — Added `PlaybackSnapshot` alias, `loading_track`, `auto_radio_enabled`, `set_auto_radio_enabled`, non-restarting `set_queue_and_play`, `PreparingIncoming` snapshot preservation, `filter_new_related_tracks`, Vibe Auto-Queue `/tracks/{id}/related` background fetch, and 2 new unit tests.
- `src/models.rs`, `src/db/mod.rs` — Added `LocalPlaylistSummary`, `ArtistSummary`, `PlaylistSummary`, `PlayHistoryEntry::artwork_url`/`transcodings`/`to_track()`, idempotent `migrate_play_history` + `record_play` upsert, `auto_radio_enabled` persistence, and migration/dedup tests.
- `src/sc_api/mod.rs` — Added `fetch_related_tracks`, `search_users`, `search_playlists`, `fetch_user_tracks`, `fetch_playlist_tracks`, `new_with_api_base` (`#[cfg(test)]`), and JSON parsing unit tests.
- `src/app.rs` — Minimal wiring for `entry.to_track()` history playback, new `AudioState` test fields, and zero-copy `Cow::Borrowed` font test assertion.

### Verification Results
- **Non-test `.unwrap()` audit (`src/`)**: **0** occurrences outside `#[cfg(test)]` (all 87 matches in `src/db/mod.rs` are inside `mod tests`).
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**60 passed; 0 failed; 0 ignored**):
  - `src/lib.rs`: **57 passed**, 0 failed (`db::tests`: 8, `sc_api::tests`: 4, `sc_api::client_id::tests`: 6, `sc_api::stream::tests`: 5, `audio::decoder::tests`: 9, `audio::resampler::tests`: 3, `audio::mixer::tests`: 15, `audio::tests`: 7).
  - `src/main.rs`: **3 passed**, 0 failed (`app::tests`: 3).
- **`cargo build --release`**: **PASS** (exit 0 in `26.56s`)
  - `target\release\bong.exe`: **`9,224,704` bytes (`8.80 MiB`)**.

### Live Windows 11 Release Probe (`RUST_LOG=bong=info`, 4s idle)
- **Selected D3D11 Adapter**: `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check**: **`NV_DLL_COUNT=0`**
- **`d3dcompiler_47.dll` Check**: **`D3DCOMPILER_COUNT=0`** (completely absent from `(Get-Process bong).Modules`)
- **Loaded GPU/DWM Modules**: `D3D10Warp.dll, d3d11.dll, dwmapi.dll, dxgi.dll, igc64.dll, igd10iumd64.dll, igd10um64xe.DLL, igdgmm2_64.dll, igdgmm64.dll`
- **Checkpoints & 4s Live Idle**:
  - **Checkpoint A** (process start): `PrivateWS=1.1 MB, WS=8.1 MB, Commit=1.7 MB`
  - **Checkpoint B** (Tokio + SQLite + `ScClient` + 48 kHz WASAPI `AudioEngine`): `PrivateWS=1.8 MB (+0.6 MB), WS=13.5 MB (+5.4 MB), Commit=2.5 MB (+0.8 MB)`
  - **Checkpoint C** (`winit` + D3D11 + zero-copy 3-role fonts + SMTC): **`PrivateWS=22.8 MB`** (`window+D3D11 delta=+20.8 MB`, `font+SMTC delta=+0.2 MB`), `WS=48.9 MB`, `Commit=46.7 MB` (down `-6.7 MB` vs Wave 2's `29.5 MB`)
  - **4s Live Idle**: **`PrivateWS=31.29 MiB`** (down **`-9.97 MiB`** from Wave 2's `41.26 MiB`, under `<= 32 MiB` target), `WS=71.41 MiB`, `Commit=55.89 MiB`

---

## Wave 2.5 Turn 2 (UI & UX)

### Checklist
- [x] Added zero-tofu `egui::Painter` vector icon helpers (`paint_play_icon`, `paint_pause_icon`, `paint_heart_icon`, `paint_music_note_icon`, `paint_queue_icon`, `paint_plus_icon`, `paint_back_arrow_icon`, `paint_sparkle_radio_icon`, `paint_close_icon`) plus reusable `icon_only_button` & `pill_icon_button` (`src/ui/icons.rs`), removing all `▶`, `▶*`, `♥`, `♡`, `♪` glyph strings from `src/ui/`
- [x] Added `image = { version = "0.25", default-features = false, features = ["jpeg", "png"] }` (`Cargo.toml`) and bounded `128x128` RGBA8 `ArtworkCache` (`src/ui/artwork.rs`) with max `120` LRU textures (`<= 7.5 MiB`), in-flight dedup, `Semaphore(4)` fetch cap, `-large.jpg -> -t200x200.jpg` rewrite + original fallback, and `paint_artwork_thumb` (`Sense::empty()`)
- [x] Implemented full-row click-to-play across Search tracks, Artist/Playlist drill-down tracks, Liked tracks, Library History rows, Queue drawer rows, and Home `Nghe gần đây` / Hero Resume cards (`src/ui/views.rs`, `src/app.rs`), checking secondary buttons (`+Q`, `♥`, `×`) before row playback and playing History entries directly via `entry.to_track()` without tab switching
- [x] Replaced the embedded Library queue panel with a global collapsible `egui::SidePanel::right("bong_queue_drawer")` (`300px`) accessible across all tabs, paired with a Player Bar Queue toggle button + count badge (`src/ui/player_bar.rs`), `Auto-Vibe` toggle pill (`engine.set_auto_radio_enabled`), `40x40` artwork rows, and immediate `ctx.request_repaint()` on queue actions
- [x] Built Multi-Entity Search UI (`Bài hát`, `Nghệ sĩ`, `Playlist & Album`) with lazy cached tab fetching, `request_gen` cancellation, and inline Artist / Playlist & Album drill-down views (`← Quay lại`, `Phát tất cả`, circular/rounded cover headers) (`src/ui/views.rs`, `src/app.rs`)
- [x] Styled `ytm-rs`-style docked top-right window control notch (`—`, `□`, `×`) + compact RAM pill (`src/ui/shell.rs`), wrapped all `Frame::show` bodies in explicit `ui.vertical`, redesigned Home Bento (`TIẾP TỤC NGHE`, `TỔNG QUAN` 2x2 grid, responsive `Nghe gần đây` cards), Library segmented pills + `Phát tất cả`, and Player Bar `48x48` artwork + `Đang tải...` badge (`src/ui/player_bar.rs`, `src/ui/views.rs`)

### Changed & Added Files (Turn 2 UI & UX)
- `Cargo.toml`, `Cargo.lock` — Added `image 0.25` (`default-features = false`, `jpeg` + `png` only).
- `src/ui/mod.rs` — Exported `artwork` & `icons` modules and added `SearchTab` enum (`Tracks`, `Artists`, `Playlists`).
- `src/ui/icons.rs` — New zero-tofu `egui::Painter` vector icon primitives and `icon_only_button` / `pill_icon_button` helpers.
- `src/ui/artwork.rs` — New bounded `128x128` `ArtworkCache` (`MAX_ARTWORK_TEXTURES = 120`, `MAX_CONCURRENT_FETCHES = 4`), `preferred_artwork_url`, `paint_artwork_thumb`, and 2 unit tests (`preferred_artwork_url_rewrites_large_jpg_and_preserves_others`, `artwork_cache_enforces_lru_eviction_bound`).
- `src/ui/shell.rs`, `src/ui/search_bar.rs` — Docked top-right `ytm-rs` control notch (`118x36`, bottom-left `14px` radius), adjacent RAM telemetry pill, and vector close icon in search clear button.
- `src/ui/player_bar.rs` — `48x48` artwork thumbnail, `Đang tải...` badge while `loading_track.is_some()`, vector heart & Play/Pause icons, and right-side Queue Drawer toggle button with count badge.
- `src/ui/views.rs` — Global `render_queue_drawer`, redesigned `Trang chủ` Bento + `TỔNG QUAN` 2x2 grid + clickable `Nghe gần đây` grid, `Thư viện` full-width History/Liked rows with `Phát tất cả`, Multi-Entity `Tìm kiếm` tabs (`Bài hát`, `Nghệ sĩ`, `Playlist & Album`) + inline `SearchDetailView`, explicit `ui.vertical` inside all `Frame::show` blocks, and `Auto-Vibe` toggle in `Cài đặt`.
- `src/app.rs` — Wired `ArtworkCache`, `queue_drawer_open`, `SearchState` lazy tab & detail fetches with `request_gen` cancellation, background history resolve fallback without tab switching, immediate `ctx.request_repaint()` on queue actions, and `queue_drawer_toggle_and_search_tab_state_transitions` unit test.

### Verification Results
- **Unicode glyph audit (`[▶♥♡♪]` in `src/ui/`)**: **0** matches.
- **Non-test `.unwrap()` audit (`src/`)**: **0** occurrences outside `#[cfg(test)]` (all 87 matches in `src/db/mod.rs` are inside `mod tests`).
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**63 passed; 0 failed; 0 ignored**):
  - `src/lib.rs`: **57 passed**, 0 failed.
  - `src/main.rs`: **6 passed**, 0 failed (`app::tests`: 4 including `queue_drawer_toggle_and_search_tab_state_transitions`; `ui::artwork::tests`: 2).
- **`cargo build --release`**: **PASS** (exit 0 in `45.38s`)
  - `target\release\bong.exe`: **`9,728,000` bytes (`9.28 MiB`)**.

### Live Windows 11 Release Probe (`RUST_LOG=bong=info`, 4s idle)
- **Selected D3D11 Adapter**: `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check**: **`NV_DLL_COUNT=0`**
- **`d3dcompiler_47.dll` Check**: **`D3DCOMPILER_COUNT=0`**
- **Checkpoints & 4s Live Idle**:
  - **Checkpoint A** (process start): `PrivateWS=1.1 MB, WS=8.1 MB, Commit=1.7 MB`
  - **Checkpoint B** (Tokio + SQLite + `ScClient` + 48 kHz WASAPI `AudioEngine`): `PrivateWS=1.8 MB (+0.6 MB), WS=13.5 MB (+5.4 MB), Commit=2.5 MB (+0.8 MB)`
  - **Checkpoint C** (`winit` + D3D11 + zero-copy 3-role fonts + SMTC): `PrivateWS=22.8 MB`, `WS=49.0 MB`, `Commit=46.6 MB`
  - **4s Live Idle**: **`PrivateWS=34.25 MiB`** (`<= 35 MiB` budget), `WS=76.70 MiB`, `Commit=59.47 MiB`

---

## Wave 2.5 Turn 3 (UI Precision Polish)

### Checklist
- [x] Added shared `format_duration_ms(ms: u64) -> String` (`MM:SS` for `< 1h`, `H:MM:SS` for `>= 1h`) in `src/ui/mod.rs` and replaced all duration formatting across Player Bar, Home, Search, Library, and Queue Drawer (`src/ui/player_bar.rs`, `src/ui/views.rs`)
- [x] Replaced `egui::Grid` in `Nghe gần đây` (`src/ui/views.rs`) with deterministic equal-width `chunks(cols)` rows (`cols = 3` at `>= 860`, `2` at `>= 540`, `1` below; `gap = 10.0`, clamped `set_min_width`/`set_max_width(card_w)` + `.truncate()`), and tightened the top Home Bento row (`TIẾP TỤC NGHE` 62% + `TỔNG QUAN` 38%, `112px` height, `gap = 12.0`) flush with the grid below
- [x] Implemented reusable custom M3E slim slider `paint_slim_slider` (`src/ui/player_bar.rs`) with `thumb_r = 6.0` strictly inset endpoints, `4.0px` rounded track (`surface_container_highest`), active fill (`primary`), and `12px`/`14px` thumb; removed all `egui::Slider` calls across Player Bar (`92px`) and `Cài đặt` (`180px`), and rebalanced the `74px` Player Bar right section (`paint_volume_icon` + `Auto-Mix` + Queue button) with zero clipping at `>= 860px`
- [x] Refined the top bar to `38px` (`src/ui/shell.rs`, `src/ui/search_bar.rs`) and anchored a flush top-right `ytm-rs`-style window control notch (`96x30`, three `32x30` buttons, `CornerRadius { sw: 12 }`, `#1D1915`, `10px` `1.25px`-stroke vector glyphs) with `8px` spacing to the low-contrast RAM pill while preserving `drag_window()` and double-click maximize
- [x] Added smooth `200 ms` cubic ease-out tab/view float-in (`offset_y` + `multiply_opacity`), `180 ms` `64px <-> 200px` Navigation Rail width animation, and `60 Hz` (`16 ms`) burst repaint strictly while `app.has_active_animation()` is true (`src/app.rs`, `src/main.rs`), returning to `ControlFlow::Wait` 0 Hz idle immediately on completion
- [x] Styled `Tìm kiếm` and `Thư viện` track lists with borderless `52px` rows and `2px` spacing (`surface_container` hover, `primary_container` active tint) (`src/ui/views.rs`)

### Changed Files (Turn 3 UI Precision Polish)
- `src/ui/mod.rs` — Added `format_duration_ms` and unit test `format_duration_ms_handles_minutes_and_hours`.
- `src/ui/theme.rs` — Added `surface_container_highest` (`#36302A`) token to `BongTheme`.
- `src/ui/icons.rs` — Added vector `paint_volume_icon` (unmuted waves / muted cross).
- `src/ui/search_bar.rs` — Tightened search pill vertical sizing (`22px` inner / `14px` corner radius) for the `38px` slim header.
- `src/ui/shell.rs` — Shrunk top bar to `38px`, docked flush `96x30` top-right notch (`#1D1915`), dimmed RAM pill, and parameterized `render_nav_rail` with animated `rail_width`.
- `src/ui/player_bar.rs` — Added `paint_slim_slider` (+ unit test `paint_slim_slider_updates_value_within_inset_bounds`), updated `step_wavy_seek_bar` and `render_player_bar` to `format_duration_ms`, and rebalanced the `74px` Player Bar.
- `src/ui/views.rs` — Replaced `Nghe gần đây` `egui::Grid` and `TỔNG QUAN` grid with deterministic equal-width Bento rows, replaced `egui::Slider` in `Cài đặt` with `paint_slim_slider`, updated all duration strings to `format_duration_ms`, and made Search/Library rows borderless `52px` (`2px` spacing).
- `src/app.rs`, `src/main.rs` — Tracked `ViewKey` + `view_transition_start` (`200 ms`), `rail_anim_start` (`180 ms`, `64 <-> 200px`), `has_active_animation()`, `ExactHeight(74.0)` Player Bar, and `16 ms` (`~60 Hz`) burst scheduling in `main.rs`.

### Verification Results
- **Unicode glyph audit (`[▶♥♡♪]` in `src/ui/`)**: **0** matches.
- **`egui::Slider` audit (`src/`)**: **0** matches.
- **Non-test `.unwrap()` audit (`src/ui/`, `src/app.rs`, `src/main.rs`)**: **0** occurrences.
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**65 passed; 0 failed; 0 ignored**):
  - `src/lib.rs`: **57 passed**, 0 failed.
  - `src/main.rs`: **8 passed**, 0 failed (added `ui::tests::format_duration_ms_handles_minutes_and_hours` and `ui::player_bar::tests::paint_slim_slider_updates_value_within_inset_bounds`).
- **`cargo build --release`**: **PASS** (exit 0 in `29.85s`)
  - `target\release\bong.exe`: **`9,711,616` bytes (`9.26 MiB`)**.

### Live Windows 11 Release Probe (`RUST_LOG=bong=info`, 4s idle)
- **Selected D3D11 Adapter**: `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check**: **`NV_DLL_COUNT=0`**
- **`d3dcompiler_47.dll` Check**: **`D3DCOMPILER_COUNT=0`**
- **Checkpoints (A / B / C)**:
  - **Checkpoint A**: `PrivateWS=1.1 MB, WS=8.1 MB, Commit=1.7 MB`
  - **Checkpoint B**: `PrivateWS=1.8 MB (+0.6 MB), WS=13.5 MB (+5.4 MB), Commit=2.5 MB (+0.8 MB)`
  - **Checkpoint C**: `PrivateWS=22.8 MB (window+D3D11 delta=+20.8 MB, font+SMTC delta=+0.2 MB), WS=49.0 MB, Commit=46.6 MB`
- **4s Live Idle**:
  - **Clean fresh profile**: **`PrivateWS=31.12 MiB`**, `WS=71.29 MiB`, `Commit=55.87 MiB`
  - **Populated local DB (`968 KB` `bong.db-wal` + history artwork)**: **`PrivateWS=35.15 MiB`**, `WS=77.40 MiB`, `Commit=60.41 MiB`


---

## Wave 2.5 Turn 4 (ytm-rs Parity + SoundCloud Waveform)

### Checklist
- [x] Implemented exact 1:1 `ytm-rs` top-right window control notch (`src/ui/shell.rs`): `NOTCH_H = 32.0`, `NOTCH_BUTTON = 30x24`, `NOTCH_TOP = 3.0`, `NOTCH_GAP = 2.0`, `NOTCH_PAD_EDGE = 3.0`, `NOTCH_PAD_IN = 8.0`, `NOTCH_FLARE = 8.0`, `NOTCH_CURVE = 14`, `BUTTON_RADIUS = 7.0`, pixel-snapped `105px` body with `CornerRadius { sw: 14 }` and 12-segment anti-aliased concave top-left fillet mesh, `7px` rounded hover pills (`#E81123`/`#B80F1D` on Close), pixel-snapped `1.0px` crisp glyphs (`CornerRadius::same(2)` Maximize), and RAM pill positioned left of `body.left() - NOTCH_FLARE - 10.0`
- [x] Ported staggered per-item `arrive` cascade (`src/ui/arrive.rs`: `FADE = 0.56s`, `STEP = 0.045s`, `MAX_SEQ = 14`, in-place layout + `PaintList::transform_range` translation, clip & opacity isolation, scroll-triggered `group`) and smooth exponential mouse-wheel scroll glide (`src/ui/wheel.rs`: `NOTCH_PX = 70.0`, `GLIDE_TAU_SECS = 0.06s`, direction-reversal cancellation, `Ctrl+wheel` passthrough)
- [x] Removed Turn 3's single-block `add_space` page fade from `src/app.rs` and wired `arrive::page` / `arrive::group` / `arrive::item` across Home Bento & Recent cards (`rise = 16.0`), Search tracks/artists/playlists/detail (`rise = 12.0`/`16.0`), Library History & Liked (`rise = 12.0`), and Settings cards (`rise = 16.0`), plus `wheel::Glide` in `src/main.rs` with `16 ms` burst repaints strictly while active before returning to `0 Hz` `ControlFlow::Wait` idle
- [x] Fixed `Trang chủ` top Bento row separation & alignment (`src/ui/views.rs`): explicit `12px` gap between fixed `hero_w` (`~62%`) and `stats_w` (`~38%`) `118px` cards (`CornerRadius::same(14)`, `14px` margin, `84x84` Hero art, locked inner column widths) flush with the `Nghe gần đây` grid below
- [x] Removed duplicate/clipped `Đang tải...` pill from Player Bar bottom-left track info (`src/ui/player_bar.rs`), keeping strictly one compact status badge in the center transport strip
- [x] Plumbed real SoundCloud `waveform_url` JSON (`src/models.rs`, `src/sc_api/mod.rs`, idempotent `play_history` SQLite migration in `src/db/mod.rs`), added `ScClient::fetch_waveform` + `parse_and_downsample_waveform` (`128` bars), bounded `32`-entry waveform LRU cache in `src/app.rs`, and rendered SoundCloud 70%/30% reflection Waveform Seek Bar + hover time tooltip with M3E Wavy Progress fallback (`src/ui/player_bar.rs`)

### Changed & Added Files (Turn 4)
- `src/ui/arrive.rs` *(new)* — Staggered cascade float-in engine (`page`, `begin_frame`, `is_active`, `group`, `item`) + 3 unit tests.
- `src/ui/wheel.rs` *(new)* — Smooth exponential mouse-wheel `Glide` filter + 3 unit tests.
- `src/ui/mod.rs` — Exported `arrive` and `wheel` modules.
- `src/ui/shell.rs` — Exact `ytm-rs` top-right window control notch, 12-segment AA concave top-left fillet mesh, `7px` rounded hover pills, and pixel-snapped `1.0px` icons.
- `src/ui/player_bar.rs` — Removed duplicate bottom-left `Đang tải...` badge; added `step_seek_bar` SoundCloud Waveform Seek Bar + floating hover timestamp tooltip + Wavy Progress fallback.
- `src/ui/views.rs` — Fixed Home top Bento row separation/alignment (`hero_w + 12 + stats_w == avail_w`) and wired `arrive::group` / `arrive::item` across Home, Search, Library, and Settings (replacing `egui::Grid` in Artist/Playlist grids with deterministic `chunks(cols)` rows).
- `src/models.rs`, `src/db/mod.rs`, `src/sc_api/mod.rs` — Added `Track::waveform_url` & `PlayHistoryEntry::waveform_url`, idempotent `ALTER TABLE play_history ADD COLUMN waveform_url TEXT`, `ScClient::fetch_waveform` & `parse_and_downsample_waveform`, and unit tests.
- `src/app.rs`, `src/main.rs` — Replaced single-block transition with `arrive`, added `MAX_WAVEFORM_CACHE = 32` async LRU cache + `ensure_active_waveform`, and wired `ui::wheel::Glide` in `winit` `RedrawRequested`.
- `src/audio/decoder.rs`, `src/audio/mod.rs` *(test fixtures only)* — Added `waveform_url: None` to `#[cfg(test)]` `Track` literals (zero production audio changes).

### Verification Results
- **Unicode glyph audit (`[▶♥♡♪]` in `src/ui/`)**: **0** matches.
- **Non-test `.unwrap()` audit (`src/`)**: **0** occurrences outside `#[cfg(test)]` (all 87 matches in `src/db/mod.rs` are inside `mod tests`).
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**72 passed; 0 failed; 0 ignored**):
  - `src/lib.rs`: **58 passed**, 0 failed (added `sc_api::tests::parses_and_downsamples_soundcloud_waveform_json` + updated `db::tests::play_history_migration_dedups_legacy_rows_and_adds_columns` for `waveform_url`).
  - `src/main.rs`: **14 passed**, 0 failed (added 3 `ui::arrive::tests` and 3 `ui::wheel::tests`).
- **`cargo build --release`**: **PASS** (exit 0 in `51.12s`)
  - `target\release\bong.exe`: **`9,768,448` bytes (`9.32 MiB`)**.

### Live Windows 11 Release Probe (`RUST_LOG=bong=info`, 4s clean profile idle)
- **Selected D3D11 Adapter**: `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check**: **`NV_DLL_COUNT=0`**
- **`d3dcompiler_47.dll` Check**: **`D3DCOMPILER_COUNT=0`**
- **Checkpoints (A / B / C)**:
  - **Checkpoint A**: `PrivateWS=1.1 MB, WS=17.2 MB, Commit=1.7 MB`
  - **Checkpoint B**: `PrivateWS=1.8 MB (+0.7 MB), WS=20.9 MB (+3.7 MB), Commit=2.6 MB (+0.9 MB)`
  - **Checkpoint C**: `PrivateWS=22.9 MB (window+D3D11 delta=+20.9 MB, font+SMTC delta=+0.2 MB), WS=55.7 MB (+34.7 MB), Commit=46.7 MB (+44.1 MB)`
- **4s Live Idle (Clean fresh profile)**: **`PrivateWS=30.94 MiB`**, `WS=77.29 MiB`, `Commit=55.46 MiB` (under `<= 35 MiB` budget)


---

## Wave 2.5 Turn 5 (Final Core)

### Checklist
- [x] Implemented `ytm-rs` 2 ms Lookahead Peak Limiter (`src/audio/limiter.rs`: `CEILING = 0.891` / `-1 dBFS`, `LOOKAHEAD_MS = 2`, `RELEASE_MS = 100.0`, monotonic `VecDeque` peak tracker, `f64` gain tracker to eliminate `f32` release quantization stall, zero heap allocations after `new()`) and replaced `soft_clip_ceiling` in `MultiVoiceMixer::process`
- [x] Replaced outgoing 2-pole LP sweep, 230 Hz LR4 crossover, and `AmbientGlueUnit` delay smear in `src/audio/mixer.rs` with clean `ytm-rs` 3-style crossfades (`CrossfadeStyle::{Linear, Smooth, BassSwap}`, default `Smooth` persisted as `"crossfade_style"`): exact complementary mirror ramps (`in + out == 1.0`), `smoothstep(x) = x * x * (3.0 - 2.0 * x)`, and a transparent per-channel `160 Hz` 1-pole bass isolator for `BassSwap` while preserving `TransitionGate::PreparingIncoming`, `LoudnessMeter` normalization, `75 ms` backward seek crossfade, `250 ms` rapid-skip fallback, `MANUAL_SWITCH_MAX_MS = 4000`, `0..=8000 ms` auto-advance, and leading-silence trim
- [x] Added per-sample `pause_gain` smoothstep ramp (`PAUSE_FADE_MS = 200`, `PAUSE_FADE_FLOOR_MS = 5`) in `src/audio/mixer.rs` so pausing glides smoothly to silence and resuming glides cleanly from wherever `pause_gain` reached
- [x] Added `RepeatMode::{Off, All, One}` and `shuffle_enabled: bool` in `src/models.rs`, `src/audio/mod.rs`, and SQLite settings (`"repeat_mode"`, `"shuffle_enabled"`, `"crossfade_style"` in `src/db/mod.rs`) with `AudioEngine::{set_crossfade_style, set_repeat_mode, toggle_repeat_mode, set_shuffle_enabled}`, seamless `RepeatMode::One` replay, `RepeatMode::All` wrap + index-0 prefetch, and deterministic SplitMix64 Fisher-Yates upcoming shuffle + clean original order restoration
- [x] Added automatic startup `play_history` artwork/waveform/transcodings backfill (`Db::list_history_ids_missing_metadata`, `Db::backfill_history_metadata` preserving `played_at`, `ScClient::fetch_tracks_by_ids` batch-50 helper, and `BongApp::maybe_start_history_backfill` spawning 1 lightweight Tokio task only when rows lack metadata)
- [x] Added Unified Search & Explore Vibe API (`UnifiedSearchResults` & `ExploreVibe` presets in `src/models.rs`, `ScClient::search_all` running `search_tracks(25)` + `search_users(10)` + `search_playlists(10)` concurrently via `tokio::join!` with graceful partial-error degradation, `ScClient::fetch_vibe_tracks`, and `ScClient::fetch_home_recommendations` deduplicating `/tracks/{id}/related` across up to 2 recent seeds)

### Changed & Added Files (Turn 5 Core)
- `src/audio/limiter.rs` *(new)* — 2 ms lookahead peak limiter (`Limiter`, `CEILING = 0.891`, zero post-init heap allocs) + 2 unit tests (`below_ceiling_passes_100_percent_bit_clean`, `hot_transients_never_exceed_ceiling_and_release_cleanly`).
- `src/models.rs` — Added `CrossfadeStyle`, `RepeatMode`, `UnifiedSearchResults`, `ExploreVibe`, and `EXPLORE_VIBES` (6 presets).
- `src/audio/mixer.rs` — Replaced LR4/LP/AmbientGlue/tanh soft-clip with `CrossfadeStyle::{Linear, Smooth, BassSwap}`, `FadeGains`, 160 Hz 1-pole bass isolator, `Limiter` output stage, `PAUSE_FADE_MS = 200` `pause_gain` ramp, and updated unit tests.
- `src/audio/mod.rs` — Exported `limiter`, `CrossfadeStyle`, `RepeatMode`; added `crossfade_style`, `repeat_mode`, `shuffle_enabled` to `AudioState` / `AudioEngine`, `resolve_next_queue_index`, `deterministic_shuffle_slice`, `unshuffled_queue` restoration, and unit tests (`repeat_mode_all_wraps_and_one_replays_while_manual_next_advances`, `shuffle_deterministically_reorders_upcoming_and_restores_original_order`).
- `src/db/mod.rs` — Added `"crossfade_style"`, `"repeat_mode"`, `"shuffle_enabled"` settings helpers, `list_history_ids_missing_metadata`, `backfill_history_metadata` (preserving `played_at`), and 2 unit tests.
- `src/sc_api/mod.rs` — Added `fetch_tracks_by_ids` (reused by `hydrate_playlist_tracks`), concurrent `search_all`, `fetch_vibe_tracks`, `fetch_home_recommendations`, and mock-server unit test `fetch_tracks_by_ids_search_all_and_explore_recommendations`.
- `src/app.rs` — Wired `maybe_start_history_backfill` + `history_backfill_rx` polling and updated 2 `#[cfg(test)]` `AudioState` literals (zero UI layout edits).

### Verification Results
- **Non-test `.unwrap()` audit (`src/`)**: **0** occurrences outside `#[cfg(test)]` (`src/audio/mod.rs` and `src/db/mod.rs` matches are all inside `mod tests`).
- **`cargo check --all-targets`**: **PASS** (exit 0, 0 warnings).
- **`cargo clippy --all-targets -- -D warnings`**: **PASS** (exit 0, 0 warnings).
- **`cargo test`**: **PASS** (**75 passed; 0 failed; 0 ignored**):
  - `src/lib.rs`: **61 passed**, 0 failed (2 new `audio::limiter` tests, `crossfade_styles_complementary_and_160hz_bass_swap_transparent`, `limiter_ceiling_and_mandatory_20ms_floor_at_zero_crossfade`, `pause_200ms_and_resume_200ms_smooth_fade_zero_clicks`, `repeat_mode_all_wraps_and_one_replays_while_manual_next_advances`, `shuffle_deterministically_reorders_upcoming_and_restores_original_order`, 2 new `db` tests, `sc_api::tests::fetch_tracks_by_ids_search_all_and_explore_recommendations`).
  - `src/main.rs`: **14 passed**, 0 failed.
- **`cargo build --release`**: **PASS** (exit 0 in `51.60s`)
  - `target\release\bong.exe`: **`9,792,512` bytes (`9.34 MiB`)**.

### Live Windows 11 Release Probe (`RUST_LOG=bong=info`, 4s clean profile idle)
- **Selected D3D11 Adapter**: `[GPU Adapter] name="Intel(R) UHD Graphics", vendor=0x8086, device=0x468B, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)`
- **NVIDIA DLL Check**: **`NV_DLL_COUNT=0`**
- **`d3dcompiler_47.dll` Check**: **`D3DCOMPILER_COUNT=0`**
- **Checkpoints (A / B / C)**:
  - **Checkpoint A**: `PrivateWS=1.1 MB, WS=8.2 MB, Commit=1.7 MB`
  - **Checkpoint B**: `PrivateWS=1.8 MB (+0.7 MB), WS=13.7 MB (+5.5 MB), Commit=2.6 MB (+0.9 MB)`
  - **Checkpoint C**: `PrivateWS=22.8 MB (window+D3D11 delta=+20.8 MB, font+SMTC delta=+0.2 MB), WS=49.0 MB (+35.3 MB), Commit=46.6 MB (+44.0 MB)`
- **4s Live Idle (Clean fresh profile)**: **`PrivateWS=30.48 MiB`**, `WS=70.68 MiB`, `Commit=54.99 MiB` (under `<= 35 MiB` budget)
