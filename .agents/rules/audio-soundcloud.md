# Audio Engine & SoundCloud API v2 Rules

## SoundCloud API v2 (`src/sc_api/`)
- Auto-discover `client_id` by fetching `https://soundcloud.com`, extracting webpack asset JS URLs (`https://a-v2.sndcdn.com/assets/...js`), and scanning in reverse order for `client_id` tokens.
- Cache `client_id` in memory and SQLite (`client_id_cache` table) with a 24h TTL (`86400` seconds).
- Serialize refresh under an async mutex on HTTP 401/403: clear cache, discover a fresh `client_id`, and retry the request once.
- Support both `Progressive` and `Hls` (`m3u8` segment playlist) transcodings, preferring highest-quality anonymous-playable Opus (`audio/ogg; codecs="opus"`) then MP3 (`audio/mpeg`), skipping `snipped` previews unless no full stream exists, and falling back on HTTP 401/403/404.
- Every HTTP request and streaming download MUST accept a `CancellationToken` bound to playback `generation_id` and abort immediately when cancelled.

## Bounded Streaming & Ring Buffers (`src/audio/decoder.rs`)
- NEVER buffer full tracks (compressed bytes or decoded PCM) in RAM; target <= 4 MB total per active voice.
- Compressed HTTP stream feeds a bounded `StreamingByteSource` capped at `2 * 1024 * 1024` bytes (2 MB) with `Condvar` backpressure.
- Symphonia decoder (with `symphonia_opus::OpusDecoder` registered at `Tier::Fallback`) resamples to device stereo `f32` and writes into a bounded lock-free SPSC `ringbuf` (~1.5 MB / ~4s at 48 kHz stereo).

## Multi-Voice Equal-Power Crossfade Mixer (`src/audio/mixer.rs`)
- Single persistent `cpal` stereo `f32` output stream driven lock-free via `ringbuf` command queue.
- Minimum 2 concurrent voices supported (outgoing fading out + incoming fading in).
- Equal-Power curves: fade-in `sin(t * pi/2)`, fade-out `cos(t * pi/2)`, starting from the voice's current instantaneous gain when interrupted mid-fade so rapid skips never click or jump.
- Rapid-skip invariant: commands for stale `generation_id < latest_generation_id` are dropped immediately; outgoing audio fades smoothly to 0 and drops; only the latest generation fades in.
- Pause, Resume, and Seek apply a 20ms cosine micro-ramp (`0.5 * (1 - cos(t * pi))`).

## Local-First SQLite (`src/db/`)
- Tables: `client_id_cache`, `liked_tracks`, `playlists`, `playlist_tracks`, `play_history`, `settings` (storing `crossfade_ms`, default `2500`).
- Enable `PRAGMA journal_mode = WAL;` (file DB) and `PRAGMA foreign_keys = ON;`.
