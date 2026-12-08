# UI & M3E Desktop Invariants (Wave 2–3 Stub)

Wave 1 ships a minimal functional `egui` verification harness (`src/app.rs`). Waves 2–3 must lock and uphold these desktop shell invariants:

- **Frameless Rounded Shell**: Custom frameless window with rounded corners, draggable header, custom top-right `- [] x` controls, and slim left Navigation Rail.
- **3 Theme Presets**: `Bông Warm`, `M3E Tonal` (no blur), and `Linux Rice` (pre-baked backdrop + HCT auto-accent).
- **M3E 70/20/10 Shape Rule**: Keep dense track lists clean and scannable; reserve expressive shapes (`Cookie*`, `Clover4Leaf`, `SoftBurst`, `Arch`), spring morphing, and Wavy Progress for Hero cards, Artist avatars, Transport controls, and Now Playing.
- **3-Font Hierarchy**: Bricolage Grotesque (Display), Be Vietnam Pro (Body), JetBrains Mono with `tabular-nums` (Timers/Data).
- **Strict Image & Idle Budgets**:
  - Downscale list thumbnails to 128x128 with an LRU texture/image cache capped at 15 MB.
  - Pre-bake custom wallpaper once on load (max 1280x720 + blur/dim); never run per-frame full-screen blur shaders.
  - Stop the repaint loop when paused/idle or minimized to tray (`<= 80 MB` playing, `<= 30 MB` in tray).
