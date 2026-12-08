# Wave 1, Wave 1.1, Wave 1.2 & Wave 1.3 Progress Tracker (`bong`)

## Checklist
- [x] Git repo initialized on `main` + `.gitignore`
- [x] Repo rules (`GEMINI.md` 27 lines < 80, `.agents/rules/audio-soundcloud.md`, `.agents/rules/ui-m3e-desktop.md`)
- [x] Wave 1 spec (`docs/promt/prom1.md`) & progress tracker (`docs/progress/progress_prom1.md`)
- [x] `Cargo.toml`, `src/models.rs`, `src/lib.rs`
- [x] `src/db/mod.rs` (SQLite WAL schema + CRUD + `transition_style` persistence + 7 unit tests)
- [x] `src/sc_api/` (`client_id` auto-discovery with bounded regex DFA cache, search, URL resolve, progressive/HLS stream selection, compact shrunk `#EXT-X-MAP` `.m3u8` parser, 13 unit tests)
- [x] `src/audio/` (persistent `cpal` stream, bounded ring buffers, full `symphonia` 0.6.1 + `symphonia-opus` 0.1.3 codec registry, automatic transcoding fallback, Catmull-Rom cubic resampler, dual-deck background prefetch `prefetched_next` `<= 3 MB` with 0ms Next/auto-advance, leading-silence trim `< -45 dBFS`, DJ `EqualPowerBassSwap` / `EchoOut` / `ReverseSwell` DSP mixer, cached `TrackStreamSession` `< 300ms` fast seek, 21 unit tests)
- [x] `src/app.rs` & `src/main.rs` (minimal `egui` verification harness + zero-jump `pending_seek` latch & instant click/drag seek slider + `Transition` selector & `[Next Ready]` badge + stripped single-font `segoeui.ttf`/`arial.ttf` Vietnamese loader + focus-safe keyboard shortcuts + `souvlaki` Windows SMTC global media keys + 4-checkpoint `WorkingSetSize`/`PrivateUsage` RAM telemetry, 3 unit tests)
- [x] Verification (`cargo check --all-targets`, `cargo test` 44/44, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`)
- [x] Zero `unwrap()` verified across non-test runtime code (`src/db`, `src/sc_api`, `src/audio`, `src/app.rs`, `src/main.rs`)

---

## Wave 1.1 Live Windows 11 Bugfix Root-Cause Analysis

### 1. `Error: unsupported audio codec: unsupported feature: core (codec): unsupported audio codec`
- **Root Causes**:
  1. `Cargo.toml` used `symphonia` with `default-features = false` and only `["mp3", "aac", "ogg", "isomp4", "pcm"]` — omitting `"mpa"` (`mp1`/`mp2`/`mp3`, while `MpaReader` probes all three MPEG layers), `"vorbis"`, `"flac"`, `"alac"`, `"adpcm"`, `"wav"`, `"mkv"`, and `"id3v1"`/`"id3v2"` (needed to skip ID3v2 headers on MP3 streams). Additionally, when `IsoMp4Reader` probed an encrypted/unrecognized MP4 sample entry (such as `enca` or unsupported object types), `codec_params.codec` stayed `CODEC_ID_NULL_AUDIO` (`0x0`), causing `CodecRegistry::make_audio_decoder` (`symphonia-core/src/codecs/registry.rs:344`) to fail with `"core (codec): unsupported audio codec"`.
  2. `rank_transcodings` matched any `mime.contains("opus")` as tier 0, allowing fragmented MP4 Opus (`audio/mp4; codecs="opus"`, affected by `symphonia-format-isomp4 0.6.1`'s upstream `dOps` bug) to rank ahead of working Ogg/Opus (`audio/ogg; codecs="opus"`) and Progressive/HLS MP3; similarly HE-AAC (`mp4a.40.5`, rejected by `AacDecoder` as `"aac: aac too complex"`) was grouped with AAC-LC (`mp4a.40.2`), and `parse_m3u8` skipped `#EXT-X-MAP:URI="..."` fMP4 initialization headers.
  3. Playback startup only tried the single first transcoding that returned an HTTP 200 URL instead of falling back to the next ranked transcoding when Symphonia probing or codec initialization failed.
- **Fixes**:
  - Enabled full audio codec & ID3 tag support in `Cargo.toml` (`mpa`, `mp3`, `aac`, `ogg`, `vorbis`, `flac`, `alac`, `adpcm`, `wav`, `isomp4`, `mkv`, `pcm`, `id3v1`, `id3v2`, `opt-simd`) and explicitly registered `MpaDecoder`, `AacDecoder`, `PcmDecoder`, `VorbisDecoder`, `FlacDecoder`, `AlacDecoder`, `AdpcmDecoder`, and `OpusDecoder` (`CODEC_ID_OPUS`) in `build_codec_registry()`.
  - Updated `rank_transcodings` to rank Ogg/Opus (`audio/ogg; codecs="opus"`) -> Progressive MP3 -> HLS MP3 -> AAC-LC (`mp4a.40.2`) ahead of fMP4 Opus / HE-AAC (`mp4a.40.5`), and added `#EXT-X-MAP:URI="..."` init segment parsing & prepending in `parse_m3u8_playlist` / `feed_hls`.
  - Added `start_track_decoder_with_fallback` + `spawn_stream_decoder_verified` (verifying format probe, `make_audio_decoder`, and first decoded audio packet before committing the stream, automatically falling back across ranked transcodings and reporting `mime_type`, `protocol`, and `codec_id` in diagnostics).

### 2. High RAM (`228.2 MB` reported at `Voices: 0`, `Gen: 10`)
- **Root Causes**:
  1. **Metric confusion**: `app.rs` displayed `PROCESS_MEMORY_COUNTERS_EX::PrivateUsage` (virtual commit charge), which on Windows 11 includes ~100–150 MB of OpenGL (`wgl`/`glow`) GPU driver virtual reservations even when resident physical RAM (`WorkingSetSize`, Windows Task Manager Memory) is far smaller.
  2. **Thread & pool commit overhead**: `tokio::runtime::Builder::new_multi_thread()` defaulted to spawning N logical-core worker threads + default 2 MB stacks (plus 2 MB stacks on decoder/audio threads and uncapped `reqwest` idle sockets after scanning 8 webpack JS bundles).
  3. **Paused-state & superseded buffer retention**: In `MultiVoiceMixer::process`, while `MasterRamp::Paused` returned `None`, the loop `continue`d before sweeping finished `VoiceFadeState::FadeOut` voices, retaining superseded `Voice`s (1.54 MB PCM `HeapRb` + 2 MB `SharedByteBuffer`) if seeks/skips happened while paused; furthermore, `push_pcm_blocking` did not check `Observer::read_is_held()`, delaying decoder exit until the delayed cancellation timer fired, and `SharedByteBuffer::mark_cancelled` did not `clear()` + `shrink_to_fit()` its `VecDeque`.
- **Fixes**:
  - Added `read_process_memory_mb()` reporting both **`WorkingSetSize` (`WS`)** and **`PrivateUsage` (`Commit`)** in the top bar (`RAM: XX.X MB WS (YY.Y MB Commit)`) and logged snapshots at startup, post-OpenGL init, and `Gen: 5`.
  - Capped Tokio runtime to `.worker_threads(2)`, `.max_blocking_threads(4)`, `.thread_stack_size(512 * 1024)`, set 256 KB stacks on `"bong-decoder"` and `"bong-audio-host"`, capped `reqwest` `.pool_max_idle_per_host(2)`, and explicitly set `eframe::NativeOptions` (`multisampling: 0`, `depth_buffer: 0`, `stencil_buffer: 0`, `Renderer::Glow`).
  - Swept `FadeOut` voices immediately while paused in `MultiVoiceMixer::process`, checked `!prod.read_is_held()` in `decode_stream_loop` / `push_pcm_blocking`, freed `SharedByteBuffer` immediately via `clear()` + `shrink_to_fit()` on cancel/drop, and released `EngineMutableState::active_load` as soon as `Voices` reaches `0`.
  - Verified in `rapid_skip_10_generations_zero_ringbuf_leak` (`Gen 5 memory: WS=19.52 MB, PrivateCommit=16.29 MB`; 0 retained ring buffers across `Gen 1..=10` once stopped).

### 3. Missing Vietnamese Glyphs (`□` in track titles)
- **Root Cause**: `eframe`'s built-in `default_fonts` (`Ubuntu-Light` / `Hack`) lack full Vietnamese precomposed Latin Extended Additional glyphs (`Ấ`, `Ầ`, `Ẩ`, `Ẫ`, `Ậ`, `Ắ`, `Ằ`, `Ẳ`, `Ẵ`, `Ặ`, `Đ`, `Ơ`, `Ư`, etc.).
- **Fix**: Added `build_vietnamese_font_definitions()` / `configure_vietnamese_fonts()` in `src/app.rs` (invoked at startup in `src/main.rs`) loading `C:\Windows\Fonts\segoeui.ttf` (with graceful fallback to `arial.ttf`) as primary `FontFamily::Proportional` font and `FontFamily::Monospace` fallback.

---

## Verification Outputs (Wave 1.1)
- `cargo check --all-targets` -> **PASS** (exit 0, `Finished dev profile [unoptimized + debuginfo] target(s) in 1.60s`)
- `cargo test` -> **PASS** (exit 0, **33 passed; 0 failed; 0 ignored**:
  - `src/lib.rs` (32 passed):
    - `db::tests`: 6 passed
    - `sc_api::client_id::tests`: 6 passed
    - `sc_api::stream::tests`: 5 passed (including `deprioritizes_fmp4_opus_and_he_aac_below_ogg_opus_mp3_and_aac_lc` & `parses_m3u8_ext_x_map_init_segment`)
    - `sc_api::tests`: 2 passed
    - `audio::resampler::tests`: 3 passed
    - `audio::decoder::tests`: 4 passed (including `codec_registry_creates_opus_decoder` verifying MP1/MP2/MP3 + AAC + Opus + Vorbis & `transcoding_fallback_recovers_when_first_candidate_fails_codec_probe`)
    - `audio::mixer::tests`: 6 passed (including `rapid_skip_10_generations_zero_ringbuf_leak` & `rapid_skip_stress_test_5x`)
  - `src/main.rs` (1 passed):
    - `app::tests::loads_windows_system_font_for_vietnamese_glyphs`)
- `cargo clippy --all-targets -- -D warnings` -> **PASS** (exit 0, 0 warnings)
- `cargo build --release` -> **PASS** (exit 0, `Finished release profile [optimized] target(s) in 48.77s`)

## Binary Size (`target/release/bong.exe`)
- Path: `target\release\bong.exe`
- Size: `11,088,384` bytes (`10.57 MiB` / `11.09 MB`)

## Assumptions & Untested Live Items (Wave 1.1)
- Live SoundCloud CDN playback with automatic transcoding fallback and interactive OpenGL driver `WorkingSetSize` vs `PrivateUsage` comparison should be confirmed by running `.\target\release\bong.exe` directly on Windows 11.
- If a track ONLY offers DRM/CENC-encrypted fMP4 (`enca`) or HE-AAC (`mp4a.40.5`) with zero Ogg/Opus, MP3, or AAC-LC transcodings, all candidates will cleanly fail and surface the detailed `(mime, protocol, codec_id)` diagnostic in the UI banner without crashing.

---

## Wave 1.2 Audio UX, Fast Seek, Media Keys & RAM Profiling Fix

### 1. Smooth Pause/Resume Fade & True Overlapping Manual Crossfade (Zero Dead-Silence Cuts)
- **Root Cause**: `start_track_playback` previously sent `BeginFadeOutOthers` (350ms) and cancelled the outgoing stream *before* the incoming track finished resolving its CDN URL and buffering decoded PCM frames, causing a dead-silence gap during network buffering. In addition, `MasterRamp` used a 20ms micro-ramp for user Pause/Resume, which felt like an abrupt cut rather than an audible smooth fade.
- **Fixes**:
  - Updated `MasterRamp` in `src/audio/mixer.rs` to fade out over `PAUSE_FADE_OUT_MS = 200` ms on Pause and fade in over `RESUME_FADE_IN_MS = 160` ms on Resume (`MICRO_RAMP_MS = 20` ms retained strictly for cold-start anti-click when no audible outgoing voice exists).
  - Separated `EngineMutableState` (`src/audio/mod.rs`) into `pending_load` (in-flight HTTP/probe task) and `active_load` (currently audible mixer voice), and updated `decode_stream_loop` (`src/audio/decoder.rs`) to fire its ready signal only *after* post-skip resampled PCM frames are buffered inside `HeapRb<f32>`.
  - Outgoing audio now plays uninterrupted at full gain while the new `generation_id` resolves and buffers; rapid skips cancel superseded `pending_load` tasks immediately; the exact instant incoming PCM frames are ready, `MixerCmd::CrossfadeTo` triggers a true Equal-Power (`cos`/`sin`) overlap (`min(settings.crossfade_ms, 1500)` ms for manual switch, full `settings.crossfade_ms` for natural end-of-track, `100` ms for intra-track seek).

### 2. Instant Fast Seek (`< 300ms` Target on HLS & Progressive)
- **Root Cause**: Seeking previously re-downloaded `.m3u8` playlists (and `#EXT-X-MAP` / segment-0 Ogg headers) on every seek, skipped URL reuse when seeking back to `0ms`, and issued redundant `HEAD` requests on Progressive MP3 streams.
- **Fixes**:
  - Added `TrackStreamSession` (`src/audio/decoder.rs`) caching the resolved CDN `StreamInfo`, shrunk `HlsPlaylist` segment table (`< 50 KB` for a 240-segment 40-minute mix), `#EXT-X-MAP` fMP4 init bytes, leading Ogg BOS/tags header pages, and progressive byte length (`Content-Length` / `Content-Range`). Dropped immediately when switching `track.id`.
  - Intra-track `seek(target_ms)` reuses `TrackStreamSession` with **0** `client_id` lookups, **0** SoundCloud transcoding API calls, and **0** `.m3u8` re-downloads (recovering via fresh transcoding resolution if the CDN returns HTTP `403`/`410` expired):
    - **HLS**: `O(log N)` binary search (`select_hls_seek_target`) opens *only* the target segment over the warm keep-alive HTTP client (prepending cached `#EXT-X-MAP` or Ogg headers from RAM), decodes to the intra-segment offset, and crossfades (`100ms`) into the new position.
    - **Progressive MP3/Ogg**: Computes proportional byte offset from cached byte length (with bitrate fallback), issues a single `Range: bytes=<offset>-` request (prepending cached Ogg BOS/tags headers and syncing to `"OggS\x00"` page boundary for Ogg), and crossfades (`100ms`) into the new position.

### 3. In-App Keyboard Shortcuts & Global Windows SMTC (`souvlaki`)
- **In-App Shortcuts (`src/app.rs`)**: Active strictly when `!ctx.wants_keyboard_input()` (suppressed whenever the search `TextEdit` holds focus) and consuming matched events so focused buttons/scrollbars never double-trigger:
  - `Space`: Play / Pause toggle (200ms / 160ms cosine fade)
  - `ArrowLeft` / `ArrowRight`: Seek `-5s` / `+5s`
  - `Ctrl+ArrowLeft` / `Ctrl+ArrowRight`: Previous / Next track
  - `ArrowUp` / `ArrowDown`: Volume `+5%` / `-5%`
- **Global Windows SMTC (`Cargo.toml`, `src/app.rs`, `src/main.rs`)**: Wired `souvlaki` (`0.8`, `default-features = false`) to the `eframe` Win32 `HWND` via `raw-window-handle` (`0.6`), handling global hardware/headset `Play`, `Pause`, `Toggle`, `Next`, `Previous`, `Stop`, and `Seek` events even when unfocused or minimized, and syncing track title, artist, duration, cover URL, and `Playing`/`Paused`/`Stopped` status on state/seek changes.

### 4. 4-Checkpoint Live Windows 11 RAM Breakdown & Optimization (`149.7 MB -> 128.1 MB WS`)
- **Avoidable RAM Trimmed**:
  - `build_vietnamese_font_definitions()` now builds from `egui::FontDefinitions::empty()` when Windows `segoeui.ttf` / `arial.ttf` loads, retaining **1** font instead of 5 and stripping bundled `Ubuntu-Light`, `Hack`, `NotoEmoji-Regular`, and `emoji-icon-font` raw buffers, `ab_glyph` tables, and GPU font atlas pages (**`-21.6 MB WS` saved** on live Windows 11 release launch).
  - Capped static `OnceLock<Regex>` lazy-DFA cache (`256 KB` limit in `src/sc_api/client_id.rs`) so scanning multi-MB webpack bundles cannot retain 10 MB DFA caches.
  - Shrunk `.m3u8` segment `Vec` and URL `String` capacities (`parse_m3u8_playlist` verified `< 50 KB` for 240 segments in unit test) and dropped `active_session` immediately on track switch.
- **Measured Live Windows 11 Release Telemetry (`target\release\bong.exe`)**:
  - **Checkpoint (a) — Process start (before Tokio / SQLite / `eframe`)**:
    `[RAM Checkpoint A] Process start (before Tokio/SQLite/eframe): WorkingSet=9.0 MB, PrivateCommit=2.0 MB`
  - **Checkpoint (b) — After Tokio + SQLite + `ScClient` + `AudioEngine` (48 kHz WASAPI) init, before `eframe::run_native`**:
    `[RAM Checkpoint B] After Tokio + SQLite + ScClient init (before eframe::run_native): WorkingSet=14.4 MB (delta=+5.3 MB), PrivateCommit=2.8 MB (delta=+0.8 MB)`
  - **Checkpoint (c) — Right after `eframe` window + `Glow` renderer creation**:
    `[RAM Checkpoint C] Right after eframe window + Glow renderer creation: WorkingSet=62.2 MB (window+OpenGL ICD delta=+45.6 MB, font+SMTC delta=+2.2 MB), PrivateCommit=57.8 MB (total GUI delta=+55.0 MB)`
    - After first swapchain present (`SwapBuffers`) on hybrid NVIDIA Optimus + Intel Iris Xe Windows 11: steady idle `WorkingSet = 128.1 MB` (down from `149.7 MB`, **`-21.6 MB WS`**), `PrivateCommit = 154.1 MB`.
    - **`Renderer::Glow` vs `wgpu` Diagnosis**: Bông's entire Rust core + Tokio + SQLite + `reqwest`/`rustls` + WASAPI `cpal` + `segoeui.ttf` + Windows SMTC consumes only **`16.6 MB WS` (`~5.0 MB` app private commit)**. The remaining **`~111.5 MB WS`** (`+45.6 MB` at `wglCreateContext` + `+65.9 MB` at first `SwapBuffers` cross-adapter present) comes entirely from Windows WDDM loading *both* discrete NVIDIA and integrated Intel user-mode GPU driver/compiler DLLs on hybrid Optimus laptops (`nvgpucomp64.dll` `110.34 MB`, `nvwgf2umx.dll` `88.87 MB`, `igc64.dll` `82.70 MB`, `nvoglv64.dll` `40.85 MB`, `igd10um64xe.DLL` `17.09 MB`). Switching `eframe` to `wgpu` (DX12/Vulkan) still loads `d3d12core.dll` + `nvwgf2umx.dll` + `nvgpucomp64.dll` + `igd12umd64.dll` plus `wgpu-hal` descriptor heaps and adds ~4–6 MB to binary size, so `Renderer::Glow` (`multisampling: 0`, `depth_buffer: 0`, `stencil_buffer: 0`) remains optimal.
  - **Checkpoint (d) — Active playback (`[RAM Checkpoint D] Active playback (gen=..., voices=...)`)**:
    Logged automatically in `sync_state_from_telemetry` (`src/audio/mod.rs`) once per active playing generation; adds `~2.1–3.8 MB` per active voice (`1.50 MiB` stereo `f32` `HeapRb` + `64 KB..2 MiB` bounded `SharedByteBuffer` + `256 KB` decoder stack + `< 50 KB` cached `TrackStreamSession`).

---

## Verification Outputs (Wave 1.2)
- `cargo check --all-targets` -> **PASS** (exit 0)
- `cargo test` -> **PASS** (exit 0, **37 passed; 0 failed; 0 ignored**:
  - `src/lib.rs` (35 passed):
    - `db::tests`: 6 passed
    - `sc_api::client_id::tests`: 6 passed
    - `sc_api::stream::tests`: 5 passed
    - `sc_api::tests`: 2 passed
    - `audio::resampler::tests`: 3 passed
    - `audio::decoder::tests`: 6 passed (added `cached_hls_240_segment_binary_search_and_compact_memory` & `instant_hls_seek_reuses_cached_session_without_api_or_m3u8_refetch`)
    - `audio::mixer::tests`: 7 passed (updated `pause_200ms_and_resume_160ms_cosine_fade_zero_clicks` & added `manual_switch_holds_outgoing_at_full_gain_until_incoming_ready_then_equal_power_overlaps`)
  - `src/main.rs` (2 passed):
    - `app::tests::loads_windows_system_font_for_vietnamese_glyphs` (verifying `font_data.len() == 1`)
    - `app::tests::keyboard_shortcuts_fire_only_when_text_edit_unfocused`)
- `cargo clippy --all-targets -- -D warnings` -> **PASS** (exit 0, 0 warnings)
- `cargo build --release` -> **PASS** (exit 0, `target\release\bong.exe` = `11,134,976` bytes / `10.62 MiB`)

---

## Wave 1.3 DJ-Grade Dual-Deck Prefetch, Studio Musical Transitions & Zero-Jump Seek UI

### 1. Root-Cause Fix for Seek Slider "Jump-Back" (`nhảy cóc`) & Stationary Clicks (`src/app.rs`, `src/audio/mod.rs`)
- **Root Causes**:
  1. `egui::Slider` allocates its rail with `Sense::drag()` (not `Sense::click()`). On a stationary rail click (`0px` movement `< interact_drag_radius`), `seek_resp.dragged()`, `seek_resp.drag_stopped()`, and `seek_resp.clicked()` all remain `false` across press and release—so Wave 1.2 moved the thumb for 1 press frame (`is_pointer_button_down_on()`) and then snapped back to old `state.position_ms` on release without ever calling `engine.seek()`.
  2. Clearing `seek_drag_ms = None` immediately on release caused the slider to read `state.position_ms` from the outgoing voice's telemetry before the audio thread confirmed the new seek `generation_id`.
- **Fixes**:
  - Added `pending_seek: Option<(u64, Instant)>` (with `SEEK_LATCH_TIMEOUT = 1.5s`) and `confirmed_generation_id: u64` telemetry confirmation in `AudioState`.
  - Added `step_seek_slider()` capturing stationary presses immediately via `is_pointer_button_down_on()`, committing `engine.seek(target_ms)` on click release or drag release (zero continuous drag spam), and locking the thumb at `target_ms` until `confirmed_generation_id` catches up on the audio mixer thread (or 1.5s timeout).

### 2. True Dual-Deck Background Prefetch (`prefetched_next`, 0ms Next & Auto-Advance, `<= 3 MB`)
- **Fixes (`src/audio/mod.rs`, `src/audio/decoder.rs`)**:
  - Added `maybe_schedule_prefetch()` + `PREFETCH_COMPRESSED_BUFFER_BYTES = 512 KB`: as soon as Deck A (`active_load`) starts playing and `queue[idx + 1]` exists, Deck B (`prefetched_next`) automatically resolves the next stream URL in the background, decodes ~4s of resampled stereo PCM into its bounded `1.54 MB` `HeapRb<f32>`, trims leading `< -45 dBFS` near-silence (`<= 2.5s`), and parks armed at post-silence frame 0 (`~2.35 MB` total extra RAM `<= 3 MB`, surfacing `[Next Ready]` in the UI).
  - Pressing **Next**, clicking `queue[idx + 1]`, or hitting natural `duration - crossfade_ms` invokes `try_trigger_prefetched_transition()` to assign a fresh monotonic `generation_id` at trigger time (preserving armed Deck B across intra-track seeks on Deck A!), send `MixerCmd::TransitionTo` at **0ms latency** with zero network wait, and immediately arm the subsequent track in `queue`.
  - Any queue mutation (`remove_from_queue`, `clear_queue`, `set_queue_and_play`, `play_track_now`) or un-prefetched jump cancels and frees `prefetched_next` immediately.

### 3. Pure-Rust Studio / DJ Musical Transitions & Leading-Silence Trim (`src/audio/mixer.rs`, `src/db/mod.rs`)
- **`TransitionStyle` Enum (SQLite `settings` key `"transition_style"` + transport UI selector)**:
  1. **`EqualPowerBassSwap` (`Bass-Swap`, default)**: S-curve Equal-Power (`cos`/`sin`) high-band crossfade combined with a pre-warmed 1-pole exact-complementary `180 Hz` crossover (`LP + HP == x`, `|H_LP|^2 + |H_HP|^2 == 1`) and accelerated constant-power low-band swap (`cos^2 + sin^2 == 1`), rolling off outgoing sub-bass early (`< 0.19` gain by midpoint) as incoming bass enters cleanly.
  2. **`EchoOut` (`Echo-Out`)**: Pre-allocated bounded stereo feedback delay line (`300ms` max = `115.2 KB` @ 48 kHz; `240ms` delay tap, `3.5 kHz` 1-pole warm low-pass feedback damping, `0.48` feedback, `~900ms` smooth raised-cosine decay, `180ms` outgoing dry fade, `20ms` wet cosine attack). Also fires automatically at **0ms** (`MixerCmd::TriggerEchoOut`) on un-prefetched manual track clicks so the outgoing note echoes out warmly while Deck B buffers (`~300–600ms`) and drops cleanly on top of the decaying tail.
  3. **`ReverseSwell` (`Reverse-Swell`)**: Pre-allocated bounded riser unit (`400ms` max = `153.6 KB` @ 48 kHz) peeking the first `~360ms` of Deck B's post-silence PCM via `Observer::as_slices()`, applying `220 Hz` HP + `4.5 kHz` warm LP + time-reversal + `exp(3.5p)` rising envelope with a `15ms` full-bandwidth boundary cross-blend so swell frame `N - 1` meets Deck B frame `0` (`B[0]`) with zero discontinuity (plus 2-float residual anti-click decay on rapid-skip interruptions).
- **Leading-Silence Trim (`skip_leading_silence` / `trim_buffered_leading_silence`)**: Scans and skips leading `< -45.0 dBFS` (`0.0056234` linear) stereo frames in-place on `HeapCons<f32>` (capped at `2,500ms`) and advances `start_offset_frames` accordingly.

---

## Verification Outputs (Wave 1.3)
- `cargo check --all-targets` -> **PASS** (exit 0, `Finished dev profile [unoptimized + debuginfo] target(s) in 1.83s`)
- `cargo test` -> **PASS** (exit 0, **44 passed; 0 failed; 0 ignored** in `0.76s`:
  - `src/lib.rs` (41 passed):
    - `db::tests`: 7 passed (added `settings_transition_style_roundtrip_and_validation`)
    - `sc_api::client_id::tests`: 6 passed
    - `sc_api::stream::tests`: 5 passed
    - `sc_api::tests`: 2 passed
    - `audio::resampler::tests`: 3 passed
    - `audio::decoder::tests`: 6 passed
    - `audio::mixer::tests`: 11 passed (added `leading_silence_trimmer_skips_sub_45dbfs_and_caps_at_max_trim`, `equal_power_bass_swap_smooth_energy_and_attenuates_outgoing_low_band`, `echo_out_produces_decaying_tail_without_hard_cut_or_dc_pop`, `reverse_swell_rises_into_seamless_deck_b_frame_zero`)
    - `audio::tests`: 1 passed (added `armed_prefetched_next_triggers_zero_latency_overlap_and_rapid_skip_5x_zero_leaks`)
  - `src/main.rs` (3 passed):
    - `app::tests`: 3 passed (added `seek_slider_click_and_drag_latch_prevents_jump_back_until_confirmed_or_timeout`))
- `cargo clippy --all-targets -- -D warnings` -> **PASS** (exit 0, 0 warnings)
- `cargo build --release` -> **PASS** (exit 0, `Finished release profile [optimized] target(s) in 39.22s`, `target\release\bong.exe` = `11,132,416` bytes / `10.62 MiB`)

---

## Wave 1.4 Clean Rewrite: DX12 LowPower GPU, Sub-150ms Instant Seek & Unified Studio Auto-Mix

### 1. Deterministic Low-Power GPU, Release Codec SIMD & `PROCESS_MEMORY_COUNTERS_EX2` Telemetry (`Cargo.toml`, `src/main.rs`, `src/audio/mod.rs`, `src/db/mod.rs`)
- **`Cargo.toml`**:
  - Stripped `"default_fonts"` from `eframe`/`egui` (`default-features = false`, `eframe` features `["wgpu", "accesskit"]`), and enabled `wgpu` (`24`, `default-features = false`, `features = ["dx12"]`).
  - Added `[profile.release.package.symphonia-opus]`, `[profile.release.package.symphonia-bundle-mp3]`, and `[profile.release.package.symphonia-codec-aac]` with `opt-level = 3` (note: in `symphonia 0.6.1`, the MP3/MPEG decoder crate in `Cargo.lock` is `symphonia-bundle-mp3`, not `symphonia-codec-mpa`).
  - Unified `gpu-allocator 0.27.0` on `windows v0.58.0` in `Cargo.lock` to match `wgpu-hal 24.0.4`.
- **`src/main.rs` & `src/audio/mod.rs`**:
  - Replaced `Renderer::Glow` with `Renderer::Wgpu` configured strictly to `wgpu::Backends::DX12`, `PowerPreference::LowPower`, and `MemoryHints::MemoryUsage` (no `Backends::all()`), updated window title to `"Bông — Wave 1.4 Studio Auto-Mix"`, and logged active `wgpu::AdapterInfo` at Checkpoint C.
  - Upgraded `read_process_memory_mb()` to query `PROCESS_MEMORY_COUNTERS_EX2` (`PrivateWorkingSetSize` + `WorkingSetSize` + `PrivateUsage`, with `PROCESS_MEMORY_COUNTERS_EX` fallback) and moved memory reads/`info!()` outside mutex locks (`sync_state_from_telemetry`).
- **`src/db/mod.rs`**:
  - Added `PRAGMA cache_size = -1024; PRAGMA mmap_size = 0;` in `Db::open` and `Db::open_in_memory`, set `DEFAULT_CROSSFADE_MS = 3500`, removed `TransitionStyle` persistence, and silently ignored legacy `"transition_style"` keys.

### 2. Sub-150 ms Instant Seek Pipeline (`src/sc_api/mod.rs`, `src/audio/decoder.rs`, `src/audio/mod.rs`, `src/app.rs`)
- **`src/sc_api/mod.rs`**: Configured `reqwest::Client::builder()` with `.pool_idle_timeout(90s)`, `.pool_max_idle_per_host(4)`, `.http2_keep_alive_interval(20s)`, `.http2_keep_alive_while_idle(true)`, and `.tcp_keepalive(30s)`.
- **`src/audio/decoder.rs`**:
  - Added bounded `3 MB` LRU `HlsSegmentCache` (`Ready(Arc<[u8]>) | InFlight(Arc<SharedStreamingSegment>)` deduplication via `tokio::sync::watch`) inside `TrackStreamSession` (cancelled & cleared immediately on `Drop`).
  - Rewrote `feed_hls` + exported `prefetch_hls_seek_target()` to serve cached segments from RAM (`0` network I/O) and concurrently prefetch `segments[i + 1]` over HTTP/2 whenever seeking within `< 350 ms` of a segment boundary.
  - Rewrote `decode_stream_loop` (`PreDecodeSkipper`) to skip packets pre-decode using `packet.dur` (with RFC 6716 1-byte Opus TOC `opus_packet_duration_48k_frames` + `pts` delta fallback) until within codec preroll (`Opus 80 ms`, `MP3 90 ms`, `AAC 50 ms`), trim remaining samples before `StereoResampler::process`, and lower the seek `min_ready_samples` gate to `20 ms` (`960` stereo frames @ 48 kHz).
- **`src/app.rs` & `src/audio/mod.rs`**:
  - Triggered `engine.prefetch_seek_target(preview_ms)` on `mousedown` and 60 ms debounced slider drag, wired `egui::Context::request_repaint()` engine-to-UI wakeup callback, coalesced rapid arrow-key seeks (`80 ms` window), and set `SEEK_CROSSFADE_MS = 25` ms (outgoing cancel delay `55 ms`).

### 3. Unified Studio Auto-Mix Transition Engine (`src/audio/mixer.rs`, `src/audio/mod.rs`, `src/app.rs`)
- Removed `TransitionStyle`, `TriggerEchoOut`, `EchoDelayUnit`, `ReverseSwellUnit`, leaky 1-pole crossover, hard `.clamp(-1.0, 1.0)`, and the 3 UI mode buttons; replaced with one unified `Auto-Mix` slider (`0..=8000 ms`, default `3500 ms`) + `[Next Ready]` badge.
- **Zero-Gap Transition Gate (`src/audio/mod.rs`)**: Replaced `trigger_instant_echo` with `TransitionGate::PreparingIncoming` (Deck A stays at 100% gain until Deck B has silence-trimmed PCM ready, then `MixerCmd::AutoMixTo` triggers simultaneous overlap), promoted in-flight `PrefetchStage::Arming` on Next/click instead of cancelling, added 5s backoff retry for `PrefetchStage::Failed`, reused active queue on `set_queue_and_play` / history click, raised foreground leading-silence trim timeout to `1200 ms`, and added `-38 dBFS` (`400 ms` hold) outro-silence early auto-advance on a `50 ms` monitor tick.
- **Pure-Rust Studio DSP Core (`src/audio/mixer.rs`)**:
  - Added 4th-order Linkwitz-Riley `Lr4Crossover` (`230 Hz`, `24 dB/oct`, TDF-II `f64`, flat `0 dB` all-pass sum) with pure `cos`/`sin` mids/highs and aligned `[0.25, 0.75]` bass swap when overlap `>= 1200 ms`.
  - Added ITU-R BS.1770-4 K-weighted dual-EMA `LoudnessMeter` (`400 ms` / `1000 ms`) + incoming `800 ms` RMS pre-scan -> clamped `±6 dB` match gain slewing back to `1.0` at `1.5 dB/s` once `Steady`.
  - Added overlap-only prime-tap stereo `AmbientGlueUnit` (`73 ms` L / `109 ms` R, `~34.1 KB <= 48 KB`, fed only from outgoing highs while both voices are active: `0.16` natural, `0.10` manual, `0.0` rapid-skip & seek), `soft_clip_ceiling` (`tanh` soft-knee above `0.92`), mandatory `20 ms` anti-click floor, smooth underrun micro-decay, and `2 ms` RMS hysteresis + zero-crossing snap leading-silence trimming.

### 4. Live Windows 11 Release Probe (`target\release\bong.exe`)
- **Binary Size**: `12,618,752` bytes (`12.03 MiB`).
- **Active GPU Adapter**: `name="Intel(R) UHD Graphics", backend=Dx12, device_type=IntegratedGpu, driver="32.0.101.7080"`.
- **Measured Memory Telemetry (`RUST_LOG=bong=info`)**:
  - Checkpoint A (process start): `PrivateWS=1.5 MB, WS=9.6 MB, Commit=2.2 MB`
  - Checkpoint B (Tokio + SQLite + ScClient + WASAPI AudioEngine): `PrivateWS=2.2 MB (+0.7 MB), WS=15.1 MB (+5.5 MB), Commit=3.1 MB (+0.9 MB)`
  - Checkpoint C (right after `eframe` window + `wgpu` DX12 creation): **`PrivateWS=117.5 MB`** (`window+DX12 delta=+114.3 MB`, `font+SMTC delta=+1.0 MB`), `WS=190.0 MB`, `Commit=197.0 MB`
  - 4s Live Idle (`Get-Process` + `Win32_PerfFormattedData_PerfProc_Process`): `WS=80.41 MiB`, `Commit=97.73 MiB`, `WorkingSetPrivate=127.81 MiB`
- **Risk Note (`PrivateWS > 80 MB` & NVIDIA DLL Enumeration)**:
  - Although `wgpu::Backends::DX12` + `PowerPreference::LowPower` deterministically selected `Intel(R) UHD Graphics`, `egui-wgpu 0.31.1` still calls `enumerate_adapters(Backends::DX12)` across all DXGI adapters in the system to populate `RenderState::available_adapters`, which triggers D3D12 adapter probing on the discrete GPU as well.
  - Observed loaded GPU DLLs in the live process included **6 NVIDIA DLLs** (`nvldumdx.dll`, `nvgpucomp64.dll`, `NvMemMapStoragex.dll`, `nvwgf2umx.dll`, `nvspcap64.dll`, `nvppex.dll`) alongside **9 Intel DX12/shader DLLs** (`igc64.dll`, `igd12dxva64.dll`, `igd12um64xel.dll`, `igd12umd64.dll`, `igddxvacommon64.dll`, `igdext64.dll`, `igdgmm2_64.dll`, `igdgmm64.dll`, `igdinfo64.dll`) plus `d3d12.dll`, `D3D12Core.dll`, `d3d11.dll`, `d3d10warp.dll`, `dxgi.dll`, and `opengl32.dll`. This dual-driver + DX12 heap residency pushes Checkpoint C `PrivateWorkingSetSize` to **`117.5 MB`** (above the `<= 65 MB` target and `<= 80 MB` budget).

---

## Verification Outputs (Wave 1.4)
- `cargo check --all-targets` -> **PASS** (exit 0, 0 warnings, `Finished dev profile [unoptimized + debuginfo] target(s) in 2.03s`)
- `cargo test` -> **PASS** (exit 0, **51 passed; 0 failed; 0 ignored**:
  - `src/lib.rs` (48 passed):
    - `db::tests`: 7 passed (`settings_legacy_transition_style_is_ignored`, `cache_size = -1024`, `mmap_size = 0`, default `3500`)
    - `sc_api::client_id::tests`: 6 passed
    - `sc_api::stream::tests`: 5 passed
    - `sc_api::tests`: 2 passed
    - `audio::resampler::tests`: 3 passed
    - `audio::decoder::tests`: 8 passed (added `hls_segment_cache_enforces_3mb_lru_bound_and_inflight_dedup` & `pre_decode_packet_skip_opus_and_mp3_skips_until_preroll`)
    - `audio::mixer::tests`: 14 passed (added `lr4_crossover_230hz_flat_unity_magnitude_sum_and_24db_slope`, `loudness_meter_clamps_plus_minus_6db_and_slews_at_1_5_db_per_sec`, `ambient_glue_overlap_only_and_silent_on_seek_or_single_voice`, `soft_clip_ceiling_and_mandatory_20ms_floor_at_zero_crossfade`, `leading_silence_hysteresis_rejects_single_sample_click_and_snaps_zero_crossing`)
    - `audio::tests`: 3 passed (added `zero_gap_preparing_incoming_holds_deck_a_at_full_gain_until_deck_b_ready` & `read_process_memory_ex2_reports_positive_private_working_set`)
  - `src/main.rs` (3 passed): `app::tests`: 3 passed)
- `cargo clippy --all-targets -- -D warnings` -> **PASS** (exit 0, 0 warnings)
- `cargo build --release` -> **PASS** (exit 0, `Finished release profile [optimized] target(s) in 2m 49s`, `target\release\bong.exe` = `12,618,752` bytes / `12.03 MiB`)
- Zero `.unwrap(` verified across all non-test runtime code (`src/db`, `src/sc_api`, `src/audio`, `src/app.rs`, `src/main.rs`).
