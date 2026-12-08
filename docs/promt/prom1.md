# Wave 1 Specification: Bông (`bong`) Core & Audio MVP

## 1. Scope & Branch
- **Branch**: `main` (new repo bootstrap + Wave 1 Core & Audio MVP).
- **In Scope**:
  - Project scaffolding, repo rules (`GEMINI.md`, `.agents/rules/`), Wave 1 docs (`docs/promt/prom1.md`, `docs/progress/progress_prom1.md`).
  - SoundCloud API v2 client (`src/sc_api/`) with auto-discovered `client_id`, search, URL resolve, progressive + HLS (`m3u8`) stream selection, and `CancellationToken` cancellation.
  - Universal Crossfade Audio Engine (`src/audio/`) with persistent `cpal` stream, bounded 2–4 MB per-voice streaming ring buffers, `symphonia` + `symphonia-opus` decode, cubic resampler, Equal-Power Crossfade (`cos`/`sin`), `generation_id` rapid-skip cancellation, and 20ms pause/resume/seek micro-ramp.
  - Local-first SQLite store (`src/db/`) with `client_id_cache`, `liked_tracks`, `playlists`, `playlist_tracks`, `play_history`, `settings`.
  - Minimal functional `egui` harness (`src/main.rs`, `src/app.rs`) to verify search/URL resolve, playback, queue, like, rapid-skip crossfade, seek, crossfade slider, and live RAM readout.
- **Out of Scope (Deferred to Waves 2–4)**:
  - Frameless custom titlebar, M3E 35 shapes/Bento layout, Wavy Progress, wallpaper pre-baking, LRCLIB lyrics, Windows SMTC, System Tray, WebView2 login.

## 2. Hard Constraints
- Zero `yt-dlp`, zero `Deno`, zero external `ffmpeg.exe`, zero WebView2/Electron.
- No full-file audio buffering into RAM; strictly bounded per-voice streaming ring buffers.
- No panics or `unwrap()` on network/audio/decode paths; surface clean errors in UI state.
- Unit tests must cover: `client_id` regex extraction, HLS/progressive transcoding selection priority & `.m3u8` parsing, Equal-Power Crossfade math, rapid-skip `generation_id` cancellation & mixer voice lifecycle, and SQLite CRUD.

## 3. Acceptance Criteria
- `cargo check` passes cleanly.
- `cargo test` passes 100% (including mixer crossfade & rapid-skip unit tests).
- `cargo clippy -- -D warnings` passes with 0 warnings.
- `cargo build --release` produces standalone `target/release/bong.exe`.
- `docs/progress/progress_prom1.md` updated in-place with verification outputs, binary size, and any assumptions or untested live-network items.
