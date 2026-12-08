# Bông (`bong`) — Native Rust SoundCloud Desktop Client (Windows 11)

## Core Stack & Hard Budgets
- Language & UI: Rust stable + `eframe`/`egui` (`glow` backend, pure native GPU, ZERO Electron, ZERO WebView2 during playback).
- Network: `tokio` + `reqwest` (`rustls-tls`, no OpenSSL) for SoundCloud API v2 with auto-discovered `client_id`.
- Audio: `symphonia` + `symphonia-opus` + `cpal` (fixed 2–4 MB streaming ring buffer per voice; NO `yt-dlp`, NO `Deno`, NO external FFmpeg binary).
- Storage & OS: `rusqlite` (`bundled`, local-first SQLite), plus Waves 3–4 `souvlaki` (SMTC) & `tray-icon`.
- RAM Budget: `<= 80 MB` Private Working Set while playing; `<= 30 MB` hidden in tray (stop repaint loop when hidden/paused).
- Image Memory Rules: Downscale list thumbnails to 128x128 (LRU cache cap 15 MB). Pre-bake wallpaper (max 1280x720 + blur/dim) ONCE on load; no per-frame full-screen blur shaders.

## Audio & Playback Invariants
- Universal Equal-Power Crossfade (`cos`/`sin` gain curve) for natural end-of-track, manual Next/Prev/click, and rapid-skip transitions.
- Atomic `generation_id` + `CancellationToken` on every load/decode task: rapid skips cancel superseded tasks immediately; outgoing voice fades smoothly (~350ms) and drops with zero ghost audio or DC clicks.
- 20ms cosine micro-ramp on Pause, Resume, and Seek.

## UI & Shell Invariants (Waves 2–3)
- Frameless rounded window with custom top-right `- [] x` controls and slim left Navigation Rail.
- 3 theme presets: `Bông Warm`, `M3E Tonal`, `Linux Rice` (pre-baked backdrop + HCT auto-accent).
- 3-font hierarchy: Bricolage Grotesque (Display), Be Vietnam Pro (Body), JetBrains Mono `tabular-nums` (Data).
- M3E 70/20/10 shape rule: dense lists stay clean; expressive shapes (`Cookie*`, `Clover4Leaf`, `SoftBurst`, `Arch`), spring morphing, and Wavy Progress reserved for Hero, Artist avatars, Controls, and Now Playing.

## Environment & Agent Rules
- Shell: Windows PowerShell 5.1 (NEVER use `&&`; separate commands with newline or `;`).
- Build/Verify: `cargo check`; `cargo test`; `cargo clippy -- -D warnings`.
- Never place progress/handoff files inside `docs/promt/`; update `docs/progress/progress_prom1.md` in-place.
- Work autonomously to acceptance criteria; zero `unwrap()` on network/audio/decode paths; verify every claim with real command output.
