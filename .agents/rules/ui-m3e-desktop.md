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

## Desktop UX Guardrail (Wave UI-2a+)

1. Window Chrome (`Minimize`, `Maximize`, `Close`) and titlebar drag zone MUST remain topmost and clickable at all times — no drawer, scrim, or sheet may cover `y < TOP_BAR_H`.
2. Canvas & Scrollbars: root `panel_fill` is `Color32::TRANSPARENT` so Top/Bottom panels never slice the baked backdrop; `ScrollStyle` keeps viewport-edge margins (`bar_inner_margin = 2.0`, `bar_outer_margin = 2.0`) and tab ScrollAreas flush to the central panel edge.
3. Side sheets (`M3E Studio`, `Queue Sheet`) dock strictly between `TOP_BAR_H` and bottom `mini-dock` top, and are mutually exclusive. Queue is a non-modal docked `SidePanel::right` (zero modal scrim; main canvas remains scrollable/clickable and drag-to-queue stays active).
4. Every seekbar and volume control MUST wire `SeekWheel` (`±5s`) and `VolumeWheel` (`±5%`) on hover scroll, with dynamic `H:MM:SS` width and concentric thumb radii (`concentric_radius(outer, padding)`).
5. Global Queue Sheet is reachable from every non-Focus tab; inside **Focus View** (`Up Next` + `Autoplay` + bottom bar), toggling Queue toggles Focus View's built-in `Up Next` pane cleanly without spawning a duplicate Queue Sheet.
6. Home shelves MUST be single-row horizontal carousels (`SmoothShelfState`, fixed `160×216` card slots, stacked 2-line Title/Subtitle, hidden scrollbar), never wrapped multi-row grids; cards rely on M3E tonal elevation (no idle `1.0 px` borders).

## Desktop Polish Invariants (Wave UI-2b)

7. **Optical Concentricity**: Nested M3E surfaces MUST obey `R_outer = R_inner + uniform_pad` with matching corner families (e.g., `22 px` top pill island with `5 px` padding -> `17 px` active indicator / search box; `24 px` player bar with `10 px` padding -> `14 px` artwork radius).
8. **Shared Persistent Player Bar**: One shared bottom bar (`render_shared_player_bar`, `SHARED_PLAYER_BAR_H = 96.0`) renders across both Normal mode and Focus View with identical geometry, padding, typography, 2-way Focus toggle on artwork/title/artist/empty background (never intercepting child controls), and zero `Open Morph Disc` or `AutoDJ` buttons.
9. **Bottom Edge Fade**: Scrollable non-Vibe tab/detail viewports clip cleanly inside `CentralPanel` above `SHARED_PLAYER_BAR_H` with `24.0 px` bottom scroll clearance and a `28.0 px` UNORM-safe linear gradient (`paint_vertical_edge_fade`) above the player bar; zero Kawase blur.
10. **Queue Scrollbar Right Gutter**: Every queue list (`Up Next`, Global Queue Sheet, Bento Queue/Liked) reserves `QUEUE_SCROLLBAR_GUTTER_PX = 14.0` between row timestamps/`×` buttons and the scrollbar bounds.
