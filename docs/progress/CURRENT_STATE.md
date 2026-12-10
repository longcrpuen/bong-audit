# Bông — Current State

- **Branch:** `feat/wave4a-preset-engine-fonts`
- **Latest Code Commit (Wave 4B Step 1B):** `e47d8cf` (`feat(ui): Wave 4B-1B unified titlebar notch, scrollbar clearance, concentric cards, 3-bar EQ`)
- **Previous (Step 1A):** `fa18050` (game-safe 0% occluded GPU, playback repaint gating, Dual Kawase blur)
- **Verification Status:** `cargo check --all-targets` (`0` warnings), `cargo clippy --all-targets -- -D warnings` (`0` warnings), `cargo test` all pass, ponytail-review clean (no new `unwrap()`, no banned non-UNORM color helpers).
- **Test Suite:** `166` passing (`62` lib + `104` bin, `0` failed), `4` new: notch body width/rect (with/without items), strict UNORM notch fill (Dark/Light), scrollbar top-clearance (`>= NOTCH_H`), concentric radius (`outer == inner + padding`).
- **Release Binary:** `target\release\bong.exe` = `11.27 MiB` (`11,815,424` bytes `<= 12.0 MiB` budget).
- **Delivered in Step 1B:**
  - One unified top-right notch (`chrome.rs`): main shell `[Avatar | − □ ×]` (24x24 guest slot, tooltip `Tài khoản SoundCloud (Sắp hỗ trợ)`); Now Playing grows the same notch with its `⋯` trigger + `[Tiếp theo | Liên quan | Fullscreen]` chips (no detached circle). Fill Dark `unorm_black(0.42)` / Light `unorm_white(0.55)`; notch stays visible in fullscreen.
  - All 14 vertical `ScrollArea`s use `scroll_bar_rect` clamped below `NOTCH_H` (`widgets::scrollbar_rect_below_notch`).
  - Concentric hover radius (`concentric_outer`) on square "Nghe gần đây" cards, search top-result and playlist cards; search artist cards intentionally stay at `16`.
  - Sidebar "Cài đặt" `bottom_up` with a tighter floating-bar clearance; all sidebar text already uses theme tokens (`display`/`medium`/`regular`, honoring `all_bold`), no hardcoded fonts.
  - `ytm-rs` 3-bar dual-sine equalizer (`icons::paint_equalizer_bars`); `equalizer_shown` gating untouched.
- **Not verified:** visual check of the notch items layering (sublayer above the notch `Area`) in the running app.
- **Next Step (Wave 4B Step 2A):** `Apple Music Refine` preset styling pass (then Better-YTM, Spicy, Clarity, Fluent).
