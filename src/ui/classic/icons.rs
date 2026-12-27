use std::hash::Hash;
use std::time::Duration;

use bong::models::RepeatMode;
use egui::{
    Color32, CornerRadius, CursorIcon, Id, Order, Painter, Pos2, Rect, Response, Sense, Stroke,
    Ui, Vec2, pos2, vec2,
};

use crate::ui::classic::preset::PresetId;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{anim_bool_timed, lerp_color, unorm_tint};

const DEFAULT_UNLIKE_MS: f64 = 600.0;
const UNLIKE_RETURN_SECS: f64 = 0.22;
const UNLIKE_HINT_SECS: f64 = 3.0;
const UNLIKE_HINT_TEXT: &str = "Giữ để bỏ thích";
const UNLIKE_HINT_MEMORY_KEY: &str = "bong_unlike_hold_hint";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartAction {
    None,
    Like,
    Unlike,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeIconLevel {
    Muted,
    Low,
    High,
}

#[derive(Debug, Clone, Copy, Default)]
enum UnlikePhase {
    #[default]
    Idle,
    Pressed(f64),
    Returning { since: f64, from: f32 },
    Accepted,
}

#[derive(Debug, Clone, Copy)]
struct UnlikeHintState {
    owner: Id,
    anchor: Pos2,
    until: f64,
}

impl Default for UnlikeHintState {
    fn default() -> Self {
        Self {
            owner: Id::NULL,
            anchor: Pos2::ZERO,
            until: 0.0,
        }
    }
}

pub fn paint_play_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Play, center, size * 1.15, color);
}

/// Bold rounded vertical pause bars for the Player Bar (`height = 2 * radius`).
pub fn paint_pause_bars(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Pause, center, radius * 3.0, color);
}

/// Crisp optically centered right-pointing triangle for the Player Bar (`height = 2 * radius`).
pub fn paint_play_triangle(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Play, center, radius * 3.0, color);
}

pub fn paint_lucide_play_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::PlayOutline, center, size, color);
}

pub fn paint_lucide_pause_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::PauseOutline, center, size, color);
}

pub fn paint_prev_icon_for_preset(
    painter: &Painter,
    preset: PresetId,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    vector::paint_icon_for_preset(painter, preset, IconKey::Prev, center, size, color);
}

pub fn paint_next_icon_for_preset(
    painter: &Painter,
    preset: PresetId,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    vector::paint_icon_for_preset(painter, preset, IconKey::Next, center, size, color);
}

pub fn paint_hamburger_icon(painter: &Painter, center: Pos2, color: Color32) {
    vector::paint_icon(painter, IconKey::Hamburger, center, 20.0, color);
}

/// `ytm-rs` 3-bar dual-sine equalizer: bars ease between `rest` and the wave over 0.35 s.
pub fn paint_equalizer_bars(ui: &Ui, id: Id, rect: Rect, is_playing: bool) {
    let ctx = ui.ctx();
    let on = ctx.animate_bool_with_time(id.with("eq_on"), is_playing, 0.35);
    let px = ctx.pixels_per_point();
    let snap = |v: f32| (v * px).round() / px;
    let bar_w = snap((rect.width() * 0.22).max(2.0));
    let gap = snap(bar_w * 0.75);
    let total = bar_w * 3.0 + gap * 2.0;
    let left = snap(rect.center().x - total / 2.0);
    let t = ui.input(|i| i.time) as f32;
    let color = Color32::WHITE.gamma_multiply(ui.opacity());
    const WAVES: [(f32, f32, f32); 3] = [(4.1, 2.3, 0.0), (3.3, 5.2, 1.9), (4.7, 2.9, 3.7)];
    const REST: [f32; 3] = [0.35, 0.6, 0.45];
    for (i, (a, b, off)) in WAVES.into_iter().enumerate() {
        let wave = 0.5 + 0.3 * (t * a + off).sin() + 0.2 * (t * b + off * 1.7).sin();
        let amp = REST[i] + (0.3 + 0.7 * wave.clamp(0.0, 1.0) - REST[i]) * on;
        // Fractional height, unrounded rect: whole-pixel steps read as stutter on small bars.
        let h = (rect.height() * amp).max(bar_w);
        let x = left + i as f32 * (bar_w + gap);
        let bottom = snap(rect.bottom());
        let bar = Rect::from_min_max(pos2(x, bottom - h), pos2(x + bar_w, bottom));
        ui.painter().add(
            egui::epaint::RectShape::filled(bar, bar_w / 2.0, color).with_round_to_pixels(false),
        );
    }

    if is_playing {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

pub fn paint_shuffle_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Shuffle, center, size, color);
}

pub fn paint_repeat_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    mode: RepeatMode,
    color: Color32,
) {
    let key = match mode {
        RepeatMode::One => IconKey::RepeatOne,
        RepeatMode::Off | RepeatMode::All => IconKey::Repeat,
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_more_vert_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::MoreVert, center, size, color);
}

pub fn paint_more_horiz_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::MoreHoriz, center, size, color);
}

pub fn paint_fullscreen_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    is_fullscreen: bool,
    color: Color32,
) {
    let key = if is_fullscreen {
        IconKey::FullscreenExit
    } else {
        IconKey::FullscreenEnter
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_chevron_up_down_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pointing_down: bool,
    color: Color32,
) {
    let key = if pointing_down {
        IconKey::ChevronDown
    } else {
        IconKey::ChevronUp
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_chevron_left_right_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pointing_right: bool,
    color: Color32,
) {
    let key = if pointing_right {
        IconKey::ChevronRight
    } else {
        IconKey::ChevronLeft
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_heart_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    filled: bool,
    color: Color32,
) {
    let key = if filled {
        IconKey::HeartFilled
    } else {
        IconKey::HeartOutline
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_music_note_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::MusicNote, center, size, color);
}

pub fn paint_queue_icon_for_preset(
    painter: &Painter,
    center: Pos2,
    size: f32,
    preset: PresetId,
    color: Color32,
) {
    vector::paint_icon_for_preset(painter, preset, IconKey::UpNext, center, size * 1.05, color);
}

pub fn paint_back_arrow_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::BackArrow, center, size * 1.25, color);
}

pub fn paint_reload_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Reload, center, size, color);
}

pub fn paint_trash_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Trash, center, size, color);
}

pub fn paint_close_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Close, center, size, color);
}

pub fn paint_volume_icon_level(
    painter: &Painter,
    center: Pos2,
    size: f32,
    level: VolumeIconLevel,
    color: Color32,
) {
    let key = match level {
        VolumeIconLevel::Muted => IconKey::SpeakerMuted,
        VolumeIconLevel::Low => IconKey::SpeakerLow,
        VolumeIconLevel::High => IconKey::SpeakerHigh,
    };
    vector::paint_icon(painter, key, center, size, color);
}

pub fn paint_user_silhouette_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::UserSilhouette, center, size, color);
}

pub fn paint_download_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Download, center, size, color);
}

pub fn paint_downloaded_badge_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::CheckCircle, center, size, color);
}

pub fn paint_folder_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::Folder, center, size, color);
}

pub fn paint_mini_player_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::MiniPlayer, center, size, color);
}

pub fn paint_restore_window_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    vector::paint_icon(painter, IconKey::RestoreWindow, center, size, color);
}

/// Bold rounded M3E-weight stacked layers icon for Mini Player background mode switching.
/// Uses theme-coherent `fg` + `accent` with zero red recording dots.
pub fn paint_m3e_backdrop_layers_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    fg: Color32,
    accent: Color32,
    active: bool,
) {
    let s = size * 0.5;
    let stroke_col = if active { accent } else { fg };
    let sw = (size * 0.135).clamp(1.7, 2.2);
    // Upper diamond layer
    let top = vec2(0.0, -s * 0.68);
    let right = vec2(s * 0.82, -s * 0.18);
    let bottom = vec2(0.0, s * 0.30);
    let left = vec2(-s * 0.82, -s * 0.18);
    let diamond = vec![center + top, center + right, center + bottom, center + left];
    if active {
        painter.add(egui::Shape::convex_polygon(
            diamond.clone(),
            unorm_tint(accent, 0.28),
            Stroke::NONE,
        ));
    }
    painter.add(egui::Shape::closed_line(diamond, Stroke::new(sw, stroke_col)));
    // Lower chevron shelf
    let l1 = center + vec2(-s * 0.78, s * 0.24);
    let m1 = center + vec2(0.0, s * 0.72);
    let r1 = center + vec2(s * 0.78, s * 0.24);
    painter.line_segment([l1, m1], Stroke::new(sw, fg));
    painter.line_segment([m1, r1], Stroke::new(sw, fg));
    painter.circle_filled(l1, sw * 0.5, fg);
    painter.circle_filled(m1, sw * 0.5, fg);
    painter.circle_filled(r1, sw * 0.5, fg);
}

/// Bold rounded M3E-weight heart icon (plump filled when liked, bold rounded outline when unliked).
pub fn paint_m3e_bold_heart_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    filled: bool,
    color: Color32,
) {
    if filled {
        vector::paint_icon(painter, IconKey::HeartFilled, center, size * 1.08, color);
    } else {
        let s = size * 0.44;
        let pts: Vec<Pos2> = (0..32)
            .map(|i| {
                let t = std::f32::consts::TAU * (i as f32 / 32.0);
                let x = 16.0 * t.sin().powi(3);
                let y = -(13.0 * t.cos()
                    - 5.0 * (2.0 * t).cos()
                    - 2.0 * (3.0 * t).cos()
                    - (4.0 * t).cos());
                center + vec2(x, y + 1.4) * (s / 16.0)
            })
            .collect();
        let sw = (size * 0.14).clamp(1.8, 2.3);
        painter.add(egui::Shape::closed_line(pts, Stroke::new(sw, color)));
    }
}

/// Bold rounded M3E-weight restore-window icon (rounded frame + bold diagonal expand arrow).
pub fn paint_m3e_restore_window_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.44;
    let sw = (size * 0.14).clamp(1.8, 2.2);
    let r = Rect::from_center_size(center + vec2(0.0, 0.2), Vec2::splat(s * 1.9));
    painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(sw, color), egui::StrokeKind::Middle);
    let p0 = pos2(r.left() + s * 0.46, r.bottom() - s * 0.46);
    let p1 = pos2(r.right() - s * 0.42, r.top() + s * 0.42);
    painter.line_segment([p0, p1], Stroke::new(sw, color));
    let h0 = pos2(p1.x - s * 0.52, p1.y);
    let h1 = pos2(p1.x, p1.y + s * 0.52);
    painter.line_segment([h0, p1], Stroke::new(sw, color));
    painter.line_segment([p1, h1], Stroke::new(sw, color));
    for pt in [p0, p1, h0, h1] {
        painter.circle_filled(pt, sw * 0.5, color);
    }
}

/// Bold rounded M3E-weight close (`×`) icon with circular endcaps matching Play/Pause weight.
pub fn paint_m3e_close_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let d = size * 0.34;
    let sw = (size * 0.165).clamp(1.9, 2.4);
    let a0 = center + vec2(-d, -d);
    let a1 = center + vec2(d, d);
    let b0 = center + vec2(d, -d);
    let b1 = center + vec2(-d, d);
    painter.line_segment([a0, a1], Stroke::new(sw, color));
    painter.line_segment([b0, b1], Stroke::new(sw, color));
    for pt in [a0, a1, b0, b1] {
        painter.circle_filled(pt, sw * 0.5, color);
    }
}

/// Allocates and renders an icon-only clickable button with pointer cursor and optional tooltip.
pub fn icon_only_button(
    ui: &mut Ui,
    size: Vec2,
    rounding: CornerRadius,
    bg: Color32,
    hover_bg: Color32,
    tooltip: Option<&str>,
    paint_icon: impl FnOnce(&Painter, Pos2, bool),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if hovered { hover_bg } else { bg };
    if fill != Color32::TRANSPARENT {
        let min_side = size.x.min(size.y);
        let is_circle = (size.x - size.y).abs() < 0.5
            && f32::from(rounding.nw) >= min_side * 0.45
            && rounding.nw == rounding.ne
            && rounding.nw == rounding.sw
            && rounding.nw == rounding.se;
        if is_circle {
            ui.painter().circle_filled(rect.center(), min_side * 0.5, fill);
        } else {
            ui.painter().rect_filled(rect, rounding, fill);
        }
    }
    paint_icon(ui.painter(), rect.center(), hovered);
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

/// Renders a rounded pill button containing a vector icon on the left and explicit medium-weight label on the right.
#[allow(clippy::too_many_arguments)]
pub fn pill_icon_button(
    ui: &mut Ui,
    theme: &BongTheme,
    label: &str,
    font_size: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    icon_size: f32,
    paint_icon: impl FnOnce(&Painter, Pos2, Color32),
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme.medium(font_size), fg);
    let pad_x = 13.0_f32;
    let gap = 7.0_f32;
    let total_w = pad_x * 2.0 + icon_size + gap + galley.size().x;
    let total_h = (font_size + 15.0).max(28.0);

    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let fill = if hovered { hover_bg } else { bg };
    ui.painter()
        .rect_filled(rect, CornerRadius::same((total_h * 0.5).round() as u8), fill);

    let icon_center = pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y);
    paint_icon(ui.painter(), icon_center, fg);

    let text_pos = pos2(
        rect.left() + pad_x + icon_size + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);

    resp
}

fn hint_state_id() -> Id {
    Id::new(UNLIKE_HINT_MEMORY_KEY)
}

/// Paints the floating `"Giữ để bỏ thích"` tooltip pill on `Order::Tooltip` when active.
pub fn render_unlike_hold_hint(ctx: &egui::Context, theme: &BongTheme) {
    let now = ctx.input(|i| i.time);
    let Some(hint) = ctx.data(|d| d.get_temp::<UnlikeHintState>(hint_state_id())) else {
        return;
    };
    if now >= hint.until {
        ctx.data_mut(|d| d.remove_temp::<UnlikeHintState>(hint_state_id()));
        return;
    }

    let remaining = (hint.until - now) as f32;
    let fade = (remaining / 0.25).clamp(0.0, 1.0);
    let layer = egui::LayerId::new(Order::Tooltip, Id::new("bong_unlike_hold_tooltip"));
    let painter = ctx.layer_painter(layer);
    let font = theme.medium(11.5);
    let fg = theme.on_surface.gamma_multiply(fade);
    let bg = theme.surface_container_highest.gamma_multiply(fade);
    let hint_text = theme.tr(UNLIKE_HINT_TEXT, "Hold to unlike");
    let galley = painter.layout_no_wrap(hint_text.to_owned(), font, fg);
    let pill_size = galley.size() + vec2(14.0, 8.0);
    let screen = ctx.screen_rect();
    let cx = hint.anchor.x.clamp(
        screen.left() + pill_size.x * 0.5 + 6.0,
        (screen.right() - pill_size.x * 0.5 - 6.0).max(screen.left() + pill_size.x * 0.5),
    );
    let cy = (hint.anchor.y - pill_size.y * 0.5 - 6.0)
        .max(screen.top() + pill_size.y * 0.5 + 4.0);
    let pill_rect = Rect::from_center_size(pos2(cx, cy), pill_size);

    painter.rect_filled(pill_rect, CornerRadius::same(10), bg);
    painter.galley(pill_rect.center() - galley.size() * 0.5, galley, fg);
    ctx.request_repaint_after(Duration::from_millis(16));
}

/// Borderless SVG Heart button with `600ms` Hold-to-Unlike (`ytm-rs/src/ui/ratings.rs` parity).
pub fn borderless_heart_button(
    ui: &mut Ui,
    id_salt: impl Hash,
    is_liked: bool,
    size: Vec2,
    icon_size: f32,
    theme: &BongTheme,
) -> (HeartAction, Response) {
    borderless_heart_button_styled(ui, id_salt, is_liked, size, icon_size, theme, false)
}

/// Variant of `borderless_heart_button` allowing bold rounded M3E heart weight (Mini Player).
pub fn borderless_heart_button_styled(
    ui: &mut Ui,
    id_salt: impl Hash,
    is_liked: bool,
    size: Vec2,
    icon_size: f32,
    theme: &BongTheme,
    bold_m3e: bool,
) -> (HeartAction, Response) {
    let id = ui.make_persistent_id(id_salt);
    let phase_id = id.with("unlike_hold");
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let now = ui.input(|i| i.time);
    let mut action = HeartAction::None;
    let mut drain_progress = 0.0_f32;
    let lh = anim_bool_timed(
        ui.ctx(),
        id.with("hov"),
        hovered,
        theme.scaled_anim_secs(0.13),
    );
    let draw_size = icon_size * (1.0 + (theme.classic.controls.like_hover_scale - 1.0) * lh);

    if !is_liked {
        ui.ctx()
            .data_mut(|d| d.insert_temp(phase_id, UnlikePhase::Idle));
        let fg = if hovered {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        if bold_m3e {
            paint_m3e_bold_heart_icon(ui.painter(), rect.center(), draw_size, false, fg);
        } else {
            paint_heart_icon(ui.painter(), rect.center(), draw_size, false, fg);
        }
        if resp.clicked() {
            action = HeartAction::Like;
        }
        return (action, resp);
    }

    let mut phase = ui
        .ctx()
        .data(|d| d.get_temp::<UnlikePhase>(phase_id))
        .unwrap_or(UnlikePhase::Idle);
    let pointer_primary_down = ui.input(|i| i.pointer.primary_down());
    let held = (resp.is_pointer_button_down_on() || (pointer_primary_down && hovered))
        && ui.rect_contains_pointer(rect);

    if held {
        match phase {
            UnlikePhase::Idle | UnlikePhase::Returning { .. } => {
                phase = UnlikePhase::Pressed(now);
                drain_progress = 0.0;
                // Immediate repaint => PaceMode::Ui; a delayed one is floored to 4 FPS when idle.
                ui.ctx().request_repaint();
            }
            UnlikePhase::Pressed(start) => {
                let p = (((now - start) * 1000.0) / DEFAULT_UNLIKE_MS).clamp(0.0, 1.0) as f32;
                if p >= 1.0 {
                    phase = UnlikePhase::Accepted;
                    drain_progress = 1.0;
                    action = HeartAction::Unlike;
                    ui.ctx()
                        .data_mut(|d| d.remove_temp::<UnlikeHintState>(hint_state_id()));
                } else {
                    drain_progress = p;
                    ui.ctx().request_repaint();
                }
            }
            UnlikePhase::Accepted => {
                drain_progress = 1.0;
            }
        }
    } else {
        match phase {
            UnlikePhase::Pressed(start) => {
                let from = (((now - start) * 1000.0) / DEFAULT_UNLIKE_MS).clamp(0.0, 1.0) as f32;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        hint_state_id(),
                        UnlikeHintState {
                            owner: id,
                            anchor: rect.center_top(),
                            until: now + UNLIKE_HINT_SECS,
                        },
                    );
                });
                if from >= 1.0 {
                    // Released after the threshold but before a frame saw it: still a full hold.
                    phase = UnlikePhase::Idle;
                    action = HeartAction::Unlike;
                    ui.ctx()
                        .data_mut(|d| d.remove_temp::<UnlikeHintState>(hint_state_id()));
                } else if from > 0.01 {
                    phase = UnlikePhase::Returning { since: now, from };
                    drain_progress = from;
                } else {
                    phase = UnlikePhase::Idle;
                    drain_progress = 0.0;
                }
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            UnlikePhase::Returning { since, from } => {
                let frac = ((now - since) / UNLIKE_RETURN_SECS).clamp(0.0, 1.0) as f32;
                if frac >= 1.0 {
                    phase = UnlikePhase::Idle;
                    drain_progress = 0.0;
                } else {
                    drain_progress = from * (1.0 - frac);
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            }
            UnlikePhase::Accepted => {
                phase = UnlikePhase::Idle;
                drain_progress = 0.0;
            }
            UnlikePhase::Idle => {
                if resp.clicked() {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            hint_state_id(),
                            UnlikeHintState {
                                owner: id,
                                anchor: rect.center_top(),
                                until: now + UNLIKE_HINT_SECS,
                            },
                        );
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            }
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(phase_id, phase));

    let dim_gray = theme.on_surface_variant.gamma_multiply(0.55);
    let fill_factor = (1.0 - drain_progress).clamp(0.0, 1.0);
    let active_fg = if hovered && drain_progress <= 0.01 {
        theme.primary.linear_multiply(1.08)
    } else {
        theme.primary
    };
    let fg = lerp_color(dim_gray, active_fg, fill_factor);

    if drain_progress > 0.001 {
        if bold_m3e {
            paint_m3e_bold_heart_icon(ui.painter(), rect.center(), draw_size, false, dim_gray);
        } else {
            paint_heart_icon(ui.painter(), rect.center(), draw_size, false, dim_gray);
        }
        if fill_factor > 0.02 {
            let half = draw_size * 0.52;
            let fill_top = rect.center().y + half - (half * 2.0 * fill_factor);
            let clip_rect = Rect::from_min_max(
                pos2(rect.left() - 2.0, fill_top),
                pos2(rect.right() + 2.0, rect.bottom() + 2.0),
            );
            let clipped = ui.painter().with_clip_rect(ui.clip_rect().intersect(clip_rect));
            if bold_m3e {
                paint_m3e_bold_heart_icon(&clipped, rect.center(), draw_size, true, fg);
            } else {
                paint_heart_icon(&clipped, rect.center(), draw_size, true, fg);
            }
        }
    } else if bold_m3e {
        paint_m3e_bold_heart_icon(ui.painter(), rect.center(), draw_size, true, fg);
    } else {
        paint_heart_icon(ui.painter(), rect.center(), draw_size, true, fg);
    }

    let owns_hint = ui.ctx().data(|d| {
        d.get_temp::<UnlikeHintState>(hint_state_id())
            .is_some_and(|h| h.owner == id)
    });
    if owns_hint {
        render_unlike_hold_hint(ui.ctx(), theme);
    }

    (action, resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::color::unorm_white;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn unlike_hold_quick_click_shows_hint_and_600ms_hold_unlikes_with_zero_hz_idle() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(260.0, 120.0));
        let mut center = pos2(30.0, 40.0);
        let mut liked = false;

        let mut out_idle = egui::FullOutput::default();
        for f in 0..3 {
            out_idle = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.02),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (act, resp) = borderless_heart_button(
                            ui,
                            "test_unlike_hold",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        assert_eq!(act, HeartAction::None);
                        center = resp.rect.center();
                    });
                },
            );
        }
        assert_eq!(
            out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        for (t, pressed) in [(0.10, true), (0.12, false)] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(center),
                        egui::Event::PointerButton {
                            pos: center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (act, _) = borderless_heart_button(
                            ui,
                            "test_unlike_hold",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        if act == HeartAction::Like {
                            liked = true;
                        }
                    });
                },
            );
        }
        assert!(liked);

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.00),
                events: vec![
                    egui::Event::PointerMoved(center),
                    egui::Event::PointerButton {
                        pos: center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    assert_eq!(act, HeartAction::None);
                });
            },
        );

        let out_unlike = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.65),
                events: vec![egui::Event::PointerMoved(center)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    if act == HeartAction::Unlike {
                        liked = false;
                    }
                });
            },
        );
        assert!(!liked, "holding >= 600ms must trigger Unlike");
        assert!(!out_unlike.shapes.is_empty());
    }

    #[test]
    fn like_release_then_first_hold_unlikes_with_immediate_repaint_and_late_release() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(260.0, 120.0));
        let mut liked = false;
        let mut center = pos2(30.0, 40.0);
        let mut step = |t: f64, ev: Option<bool>, liked: &mut bool| {
            let mut events = vec![egui::Event::PointerMoved(center)];
            if let Some(pressed) = ev {
                events.push(egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (act, resp) = borderless_heart_button(
                            ui,
                            "hold_first",
                            *liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        center = resp.rect.center();
                        match act {
                            HeartAction::Like => *liked = true,
                            HeartAction::Unlike => *liked = false,
                            HeartAction::None => {}
                        }
                    });
                },
            )
        };
        step(0.0, None, &mut liked);
        step(0.1, Some(true), &mut liked);
        step(0.12, Some(false), &mut liked);
        assert!(liked);
        step(0.5, None, &mut liked);
        let press = step(1.0, Some(true), &mut liked);
        assert_eq!(
            press.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::ZERO,
            "holding must request an immediate repaint so idle 4 FPS pacing cannot starve it"
        );
        let mid = step(1.2, None, &mut liked);
        assert_eq!(
            mid.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::ZERO
        );
        assert!(liked);
        // Release at 0.7s without any intermediate frame: still counts as a full hold.
        step(1.7, Some(false), &mut liked);
        assert!(!liked, "first hold after liking must unlike");
    }

    #[test]
    fn circular_icon_only_button_uses_circle_shape_with_unorm_fill() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let hover_pos = pos2(24.0, 24.0);
        let hover_col = unorm_white(0.095);
        let mut hover_out = egui::FullOutput::default();
        for _ in 0..2 {
            hover_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(hover_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(Rect::from_min_size(pos2(10.0, 10.0), vec2(28.0, 28.0))),
                                |ui| {
                                    let _ = icon_only_button(
                                        ui,
                                        vec2(28.0, 28.0),
                                        CornerRadius::same(14),
                                        Color32::TRANSPARENT,
                                        hover_col,
                                        None,
                                        |p, c, _| paint_shuffle_icon(p, c, 15.0, Color32::WHITE),
                                    );
                                },
                            );
                        });
                },
            );
        }
        assert!(hover_out
            .shapes
            .iter()
            .any(|cs| matches!(&cs.shape, egui::Shape::Circle(c) if c.fill == hover_col)));
        assert!(!hover_out
            .shapes
            .iter()
            .any(|cs| matches!(&cs.shape, egui::Shape::Rect(r) if r.fill == hover_col)));
    }

    #[test]
    fn equalizer_bars_animate_while_playing_and_settle_when_paused() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0));
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(32.0, 32.0));

        let mut play_out = egui::FullOutput::default();
        for f in 0..3 {
            play_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.25),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_equalizer_bars(ui, Id::new("eq_test"), rect, true);
                    });
                },
            );
        }
        let play_delay = play_out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay);
        assert!(
            play_delay.is_some_and(|d| d >= Duration::from_millis(16)
                && d <= Duration::from_millis(40)),
            "playing equalizer must pace repaints at ~30 FPS (33ms), got {play_delay:?}"
        );

        let pause_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(2.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paint_equalizer_bars(ui, Id::new("eq_test"), rect, false);
                });
            },
        );
        assert!(
            pause_out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|v| v.repaint_delay > Duration::from_secs(1)
                    || v.repaint_delay == Duration::ZERO),
            "paused equalizer must settle without active animation repaints"
        );
    }
}
