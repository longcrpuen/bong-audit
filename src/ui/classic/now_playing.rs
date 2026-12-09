use std::collections::HashSet;
use std::time::Duration;

use bong::audio::AudioState;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Mesh, Order, Rect,
    RichText, Sense, Shape, Stroke, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::backdrop::{CoverBackdrop, drift_uv, paint_backdrop_frame};
use crate::ui::classic::chrome::{
    CLASSIC_BTN_W, NOTCH_TOTAL_W, backdrop_scrim, paint_drift_glows, paint_start_notch,
};
use crate::ui::classic::icons;
use crate::ui::classic::preset::{ClassicPreset, TitleAlign};
use crate::ui::classic::queue::{
    QUEUE_BOTTOM_FADE_H, apply_queue_row_outcome, paint_queue_bottom_fade, queue_uses_bottom_fade,
    render_queue_track_row, should_autoscroll_queue,
};
use crate::ui::classic::theme::{BongTheme, ThemePreset};
use crate::ui::classic::widgets::TRACK_ROW_GAP;
use crate::ui::color::{
    anim_bool_timed, attenuate_wash_color, ease_out_cubic, lerp_color, unorm_black, unorm_ink,
    unorm_white,
};
use crate::ui::state::{ViewsActions, WindowActions};
use crate::ui::window_frame::handle_drag_response;

pub const NOW_PLAYING_ANIM_SECS: f32 = 0.28;
pub const NOW_PLAYING_PANEL_ANIM_SECS: f32 = 0.6;
pub const NOW_PLAYING_CROSSFADE_SECS: f32 = 0.55;
const NOW_PLAYING_TOP_STRIP_H: f32 = 44.0;
const NP_CONTENT_INSET_X: f32 = 36.0;
const NP_COL_GAP: f32 = 28.0;

pub(crate) fn np_col_width(content_w: f32) -> f32 {
    content_w * 0.42
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn np_art_side(col_w: f32, col_h: f32) -> f32 {
    (col_w * 0.82).min(col_h - 120.0).clamp(180.0, 440.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NowPlayingStageLayout {
    pub art_dim: f32,
    pub top_pad: f32,
    pub gap_after_art: f32,
    pub text_h: f32,
    pub extra_controls_h: f32,
}

/// Computes `ytm-rs/src/ui/nowplaying.rs` vertical budget reservation so cover art shrinks
/// gracefully on compact heights and title/artist/cover_progress never overlap.
pub fn compute_now_playing_stage_layout(
    stage_w: f32,
    stage_h: f32,
    classic: &ClassicPreset,
    two_line_title: bool,
) -> NowPlayingStageLayout {
    let title_mult = if two_line_title { 2.5 } else { 1.4 };
    let text_h = 22.0 + classic.title_px * title_mult + classic.artist_px * 1.3;
    let extra_controls_h = if classic.cover_progress {
        28.0
    } else if classic.cover_controls {
        12.0
    } else {
        0.0
    };
    let gap_after_art = if stage_h < 380.0 { 12.0 } else { 18.0 };
    let bottom_guard = 12.0;
    let reserved = gap_after_art + text_h + extra_controls_h + bottom_guard;
    let max_art_from_h = (stage_h - reserved - 8.0).max(96.0);
    let max_art_from_w = (stage_w * 0.82).clamp(96.0, 440.0);
    let art_dim = max_art_from_w.min(max_art_from_h).clamp(96.0, 440.0);
    let top_pad = ((stage_h - (art_dim + reserved)) * 0.38).max(8.0);
    NowPlayingStageLayout {
        art_dim,
        top_pad,
        gap_after_art,
        text_h,
        extra_controls_h,
    }
}

pub fn np_panel_visibility(p: f32, np_queue_open: bool) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if np_queue_open {
        ease_out_cubic(((p - 0.3) / 0.7).clamp(0.0, 1.0))
    } else {
        1.0 - ease_out_cubic(((1.0 - p) / 0.45).clamp(0.0, 1.0))
    }
}

/// Tracks previous track accent & cover art so Now Playing crossfades smoothly over `0.55s`
/// without ever feeding `theme.surface` or mutated `theme.primary` back into `idle_accent`.
#[derive(Debug, Clone, Default)]
pub struct NowPlayingTransition {
    pub current_track_id: Option<u64>,
    pub current_cover_url: Option<String>,
    pub last_accent: Option<Color32>,
    pub target_accent: Option<Color32>,
    pub prev_track_id: Option<u64>,
    pub prev_accent: Option<Color32>,
    pub prev_cover_url: Option<String>,
    pub art_changed_time: Option<f64>,
}

impl NowPlayingTransition {
    pub fn step_with_bg(
        &mut self,
        cur_id: Option<u64>,
        cur_url: Option<&str>,
        target_accent: Color32,
        neutral_bg: Color32,
        now_secs: f64,
        crossfade_secs: f32,
    ) -> (Color32, f32) {
        if cur_id != self.current_track_id {
            if cur_id.is_some() {
                let from_col = self.last_accent.unwrap_or(neutral_bg);
                self.prev_track_id = self.current_track_id;
                self.prev_accent = Some(from_col);
                self.prev_cover_url = self.current_cover_url.take();
                self.art_changed_time = Some(now_secs);
            } else {
                self.prev_track_id = None;
                self.prev_accent = None;
                self.prev_cover_url = None;
                self.art_changed_time = None;
            }
            self.current_track_id = cur_id;
            self.current_cover_url = cur_url.map(str::to_owned);
            self.target_accent = Some(target_accent);
        } else {
            if self.current_cover_url.as_deref() != cur_url {
                self.current_cover_url = cur_url.map(str::to_owned);
            }
            if cur_id.is_some() && self.target_accent != Some(target_accent) {
                self.prev_accent = Some(self.last_accent.unwrap_or(neutral_bg));
                self.target_accent = Some(target_accent);
                self.art_changed_time = Some(now_secs);
            }
        }

        let blend = if crossfade_secs <= 0.001 {
            self.art_changed_time = None;
            self.prev_track_id = None;
            self.prev_accent = None;
            self.prev_cover_url = None;
            1.0
        } else if let Some(changed_at) = self.art_changed_time {
            let raw_t = ((now_secs - changed_at) as f32 / crossfade_secs).clamp(0.0, 1.0);
            if raw_t >= 1.0 {
                self.art_changed_time = None;
                self.prev_track_id = None;
                self.prev_accent = None;
                self.prev_cover_url = None;
                1.0
            } else {
                ease_out_cubic(raw_t)
            }
        } else {
            1.0
        };

        if cur_id.is_none() {
            self.last_accent = None;
            return (neutral_bg, 1.0);
        }

        let blended = if blend < 1.0 {
            let from = self.prev_accent.unwrap_or(neutral_bg);
            lerp_color(from, target_accent, blend)
        } else {
            target_accent
        };
        self.last_accent = Some(blended);
        (blended, blend)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NowPlayingStep {
    pub slide_t: f32,
    pub sheet_visible: bool,
    pub slide_animating: bool,
    pub accent: Color32,
    pub accent_blend: f32,
    pub accent_animating: bool,
}

/// Steps Now Playing slide + accent crossfade BEFORE Search Bar visibility is decided (Bug 1 fix).
pub fn step_now_playing_state(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    raw_cover_accent: Option<Color32>,
    preset_idle_accent: Color32,
    open: bool,
    transition: &mut NowPlayingTransition,
) -> NowPlayingStep {
    let display_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let cur_id = display_track.map(|tr| tr.id);
    let cur_url = display_track.and_then(|tr| tr.artwork_url.as_deref());

    let raw_t = ctx
        .animate_bool_with_time(
            Id::new("now-playing-overlay"),
            open,
            theme.scaled_anim_secs(NOW_PLAYING_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let slide_t = ease_out_cubic(raw_t);
    let slide_animating = raw_t > 0.0 && raw_t < 1.0;
    if slide_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    let target_accent = raw_cover_accent.unwrap_or(preset_idle_accent);
    let crossfade_secs = theme.scaled_anim_secs(NOW_PLAYING_CROSSFADE_SECS);
    let (accent, accent_blend) = transition.step_with_bg(
        cur_id,
        cur_url,
        target_accent,
        theme.surface,
        ctx.input(|i| i.time),
        crossfade_secs,
    );
    let accent_animating = accent_blend < 1.0;
    if accent_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    NowPlayingStep {
        slide_t,
        sheet_visible: open || slide_t > 0.001,
        slide_animating,
        accent,
        accent_blend,
        accent_animating,
    }
}

/// Renders the slide-up Now Playing sheet when `step.sheet_visible` is true.
#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_sheet(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    step: NowPlayingStep,
    np_queue_open: bool,
    player_bar_h: f32,
    transition: &NowPlayingTransition,
    np_backdrop: &mut CoverBackdrop,
    win_actions: &mut WindowActions,
    bg_phase: f32,
) -> (ViewsActions, bool, bool) {
    if !step.sheet_visible {
        return (ViewsActions::default(), false, false);
    }

    let display_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let cur_url = display_track.and_then(|tr| tr.artwork_url.as_deref());

    let p = ctx
        .animate_bool_with_time(
            Id::new("np-panel"),
            np_queue_open,
            theme.scaled_anim_secs(NOW_PLAYING_PANEL_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let np_panel_animating = p > 0.0 && p < 1.0;
    if np_panel_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    let now_secs = ctx.input(|i| i.time);
    let cur_tex = cur_url.and_then(|u| artwork.get_or_request(ctx, u));
    let small_img = cur_url.and_then(|u| artwork.small_image(u).cloned());
    let prev_tex = if step.accent_blend < 1.0 {
        transition
            .prev_cover_url
            .as_deref()
            .and_then(|u| artwork.get_or_request(ctx, u))
    } else {
        None
    };

    let mut actions = ViewsActions::default();
    let mut close_requested = false;
    let mut np_bd_animating = false;

    let screen = ctx.screen_rect();
    let top = screen.top();
    let bottom = (screen.bottom() - player_bar_h).max(top + 120.0);
    let avail_h = bottom - top;
    let avail_w = screen.width().max(320.0);
    let y_offset = (1.0 - step.slide_t) * avail_h;
    let overlay_rect = Rect::from_min_size(pos2(screen.left(), top + y_offset), vec2(avail_w, avail_h));
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), screen.bottom()));
    let wide = avail_w >= 900.0;

    egui::Area::new(Id::new("bong_now_playing_overlay"))
        .order(Order::Middle)
        .movable(false)
        .default_size(vec2(avail_w, avail_h))
        .fixed_pos(overlay_rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(visible_clip);
            let (panel_rect, _) =
                ui.allocate_exact_size(vec2(avail_w, avail_h), Sense::click());

            let base_fill = if theme.flat_bg {
                theme.flat_color.unwrap_or(theme.surface)
            } else if theme.preset == ThemePreset::LinuxRice {
                Color32::from_rgba_unmultiplied(
                    theme.surface.r(),
                    theme.surface.g(),
                    theme.surface.b(),
                    242,
                )
            } else {
                theme.surface
            };
            let painter = ui.painter();
            let backdrop = np_backdrop_rect(panel_rect, player_bar_h);
            let scrim = backdrop_scrim(theme, theme.classic.np_dim);
            let raw_tint = cur_url.and_then(|u| artwork.accent_color(u));
            let bd_frame = np_backdrop.step(
                ctx,
                theme.classic.id,
                !theme.flat_bg,
                cur_url,
                small_img.as_ref(),
                raw_tint,
                theme.classic.bg_saturation,
                theme.dim_bright,
                base_fill,
                scrim,
                1.0,
                now_secs,
                theme.scaled_anim_secs(theme.classic.crossfade_secs),
            );
            np_bd_animating = bd_frame.animating;
            if np_bd_animating {
                ctx.request_repaint_after(Duration::from_millis(16));
            }

            let drifting = theme.anim_bg && theme.bg_speed > 0.0;
            let uv = drift_uv(bg_phase, theme.bg_speed, drifting && !theme.flat_bg);
            paint_backdrop_frame(painter, backdrop, bd_frame, uv);

            if !theme.flat_bg && bd_frame.cur.tex.is_some() {
                if drifting {
                    let wash = attenuate_wash_color(
                        step.accent,
                        theme.dim_bright,
                        theme.bg_brightness,
                        theme.is_light,
                    );
                    let glows = painter.with_clip_rect(backdrop);
                    paint_drift_glows(&glows, backdrop, theme, wash, bg_phase);
                }
            } else if !theme.flat_bg && theme.classic.ambient_cover_sync {
                let wash = attenuate_wash_color(
                    step.accent,
                    theme.dim_bright,
                    theme.bg_brightness,
                    theme.is_light,
                );
                painter.add(Shape::mesh(now_playing_wash_mesh(backdrop, wash)));
            }

            let drag_left = if theme.classic_titlebar {
                let close_center = pos2(panel_rect.left() + 34.0, panel_rect.top() + 28.0);
                let close_rect = Rect::from_center_size(close_center, vec2(34.0, 34.0));
                let close_id = ui.make_persistent_id("bong_np_classic_close");
                let close_resp = ui.interact(close_rect, close_id, Sense::click());
                let close_hovered = close_resp.hovered();
                if close_hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = anim_bool_timed(
                    ctx,
                    close_id.with("hov"),
                    close_hovered,
                    theme.scaled_anim_secs(0.15),
                );
                painter.circle_filled(
                    close_center,
                    17.0,
                    unorm_ink(theme.is_light, 0.06 + 0.09 * h),
                );
                icons::paint_chevron_up_down_icon(
                    painter,
                    close_center,
                    16.0,
                    true,
                    lerp_color(theme.on_surface_variant, theme.on_surface, h),
                );
                if close_resp.on_hover_text("Thu gọn (Esc)").clicked() {
                    close_requested = true;
                }
                close_rect.right() + 10.0
            } else {
                let notch_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("bong_np_start_notch_gfx"),
                ));
                let notch_body = paint_start_notch(
                    &notch_painter,
                    pos2(screen.left(), screen.top()),
                    1.0 / ctx.pixels_per_point(),
                );
                let close_pill_rect = Rect::from_min_size(
                    pos2(screen.left() + 3.0, screen.top() + 3.0),
                    vec2(30.0, 24.0),
                );
                let close_id = ui.make_persistent_id("bong_np_top_left_close");
                let close_resp = ui.interact(close_pill_rect, close_id, Sense::click());
                let close_hovered = close_resp.hovered();
                if close_hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = anim_bool_timed(
                    ctx,
                    close_id.with("hov"),
                    close_hovered,
                    theme.scaled_anim_secs(0.15),
                );
                notch_painter.rect_filled(
                    close_pill_rect,
                    CornerRadius::same(7),
                    unorm_white(0.14 * h),
                );
                icons::paint_chevron_up_down_icon(
                    &notch_painter,
                    close_pill_rect.center(),
                    16.0,
                    true,
                    lerp_color(theme.on_surface_variant, Color32::WHITE, h),
                );
                if close_resp.on_hover_text("Thu gọn (Esc)").clicked() {
                    close_requested = true;
                }
                notch_body.right() + 8.0
            };

            let right_reserve = if theme.classic_titlebar {
                CLASSIC_BTN_W * 3.0 + 8.0
            } else {
                NOTCH_TOTAL_W + 8.0
            };
            let drag_right = (panel_rect.right() - right_reserve).max(drag_left);
            if drag_right > drag_left + 8.0 {
                let drag_strip = Rect::from_min_max(
                    pos2(drag_left, panel_rect.top()),
                    pos2(
                        drag_right,
                        (panel_rect.top() + NOW_PLAYING_TOP_STRIP_H).min(panel_rect.bottom()),
                    ),
                );
                let drag_resp = ui.interact(
                    drag_strip,
                    ui.make_persistent_id("bong_np_top_drag_strip"),
                    Sense::click_and_drag(),
                );
                handle_drag_response(&drag_resp, win_actions);
            }

            let inner_rect = Rect::from_min_max(
                pos2(
                    panel_rect.left() + NP_CONTENT_INSET_X,
                    (panel_rect.top() + 48.0).min(panel_rect.bottom()),
                ),
                pos2(
                    (panel_rect.right() - NP_CONTENT_INSET_X).max(panel_rect.left() + NP_CONTENT_INSET_X),
                    (panel_rect.bottom() - 16.0).max(panel_rect.top() + 48.0),
                ),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let content_h = ui.available_height().max(120.0);
                    if wide {
                        let gap = NP_COL_GAP;
                        let left_w = np_col_width(inner_rect.width());
                        let right_w = (inner_rect.width() - left_w - gap).max(0.0);
                        let glide = ease_out_cubic(p);
                        let panel_vis = np_panel_visibility(p, np_queue_open);

                        let col_panel =
                            Rect::from_min_size(inner_rect.min, vec2(left_w, content_h));
                        let col_art = Rect::from_center_size(
                            pos2(inner_rect.center().x, inner_rect.top() + content_h * 0.5),
                            vec2(left_w, content_h),
                        );
                        let stage_rect = Rect::from_min_max(
                            col_art.min.lerp(col_panel.min, glide),
                            col_art.max.lerp(col_panel.max, glide),
                        );

                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(stage_rect)
                                .layout(Layout::top_down(Align::Center)),
                            |lui| {
                                render_now_playing_stage(
                                    lui,
                                    theme,
                                    state,
                                    cur_tex,
                                    prev_tex,
                                    step.accent_blend,
                                    stage_rect.width(),
                                    content_h,
                                    &mut actions,
                                    &mut close_requested,
                                );
                            },
                        );

                        if panel_vis > 0.001 {
                            let right_base = Rect::from_min_size(
                                pos2(col_panel.right() + gap, inner_rect.top()),
                                vec2(right_w, content_h),
                            );
                            let right_rect =
                                right_base.translate(vec2(28.0 * (1.0 - panel_vis), 0.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(right_rect)
                                    .layout(Layout::top_down(Align::Min)),
                                |rui| {
                                    rui.multiply_opacity(panel_vis);
                                    render_up_next_panel(
                                        rui,
                                        theme,
                                        state,
                                        liked_ids,
                                        artwork,
                                        right_w,
                                        content_h,
                                        &mut actions,
                                    );
                                },
                            );
                        }
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("now_playing_compact_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    render_now_playing_stage(
                                        ui,
                                        theme,
                                        state,
                                        cur_tex,
                                        prev_tex,
                                        step.accent_blend,
                                        inner_rect.width().min(560.0),
                                        content_h,
                                        &mut actions,
                                        &mut close_requested,
                                    );
                                });
                            });
                    }
                },
            );
        });

    (
        actions,
        close_requested,
        np_panel_animating || np_bd_animating,
    )
}

/// Renders Now Playing artwork + title/artist cleanly with ZERO redundant circular buttons below artist.
#[allow(clippy::too_many_arguments)]
fn render_now_playing_stage(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cur_tex: Option<egui::TextureId>,
    prev_tex: Option<egui::TextureId>,
    blend: f32,
    stage_w: f32,
    stage_h: f32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let track_opt = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());

    let est_art = (stage_w * 0.82).clamp(96.0, 440.0);
    let est_text_w = if theme.classic.title_align == TitleAlign::Left {
        est_art
    } else {
        (est_art + 48.0).min((stage_w - 24.0).max(200.0))
    };
    let two_line_title = track_opt.is_some_and(|t| {
        let tf = if theme.classic.title_bold || theme.classic.all_bold {
            theme.bold(theme.classic.title_px)
        } else {
            theme.semibold(theme.classic.title_px)
        };
        ui.painter()
            .layout_no_wrap(t.title.clone(), tf, theme.on_surface)
            .size()
            .x
            > est_text_w
    });
    let stage_layout =
        compute_now_playing_stage_layout(stage_w, stage_h, &theme.classic, two_line_title);
    let art_dim = stage_layout.art_dim;
    ui.add_space(stage_layout.top_pad);

    let shadow_idx = ui.painter().add(Shape::Noop);
    let art_size = vec2(art_dim, art_dim);
    let art_rounding = CornerRadius::same(theme.classic.cover_radius);
    let (art_rect, art_resp) = ui.allocate_exact_size(
        art_size,
        if track_opt.is_some() {
            Sense::click()
        } else {
            Sense::empty()
        },
    );
    let base_tint = Color32::WHITE;

    if blend < 1.0 {
        if let Some(prev_id) = prev_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(prev_id, art_size))
                .corner_radius(art_rounding)
                .tint(base_tint)
                .paint_at(ui, art_rect);
        } else {
            ui.painter()
                .rect_filled(art_rect, art_rounding, theme.surface_container_high);
        }
        let tint = base_tint.gamma_multiply(blend);
        if let Some(cur_id) = cur_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, art_size))
                .corner_radius(art_rounding)
                .tint(tint)
                .paint_at(ui, art_rect);
        } else {
            paint_cover_fallback(
                ui.painter(),
                art_rect,
                art_rounding,
                track_opt.and_then(|t| t.title.chars().next()),
                theme,
                blend,
            );
        }
    } else if let Some(cur_id) = cur_tex {
        egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, art_size))
            .corner_radius(art_rounding)
            .tint(base_tint)
            .paint_at(ui, art_rect);
    } else {
        paint_cover_fallback(
            ui.painter(),
            art_rect,
            art_rounding,
            track_opt.and_then(|t| t.title.chars().next()),
            theme,
            1.0,
        );
    }

    ui.painter().set(
        shadow_idx,
        egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if theme.is_light { 54 } else { 110 }),
        }
        .as_shape(art_rect, art_rounding),
    );

    if track_opt.is_some() {
        let mut transport_clicked = false;
        let cover_hovered = art_resp.hovered() || ui.rect_contains_pointer(art_rect);
        if cover_hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let h = anim_bool_timed(
            ui.ctx(),
            Id::new("bong_np_cover_hover"),
            cover_hovered,
            theme.scaled_anim_secs(0.16),
        );
        if h > 0.005 {
            let scrim_col = unorm_black(theme.classic.cover_hover_dim * h);
            ui.painter().rect_filled(art_rect, art_rounding, scrim_col);

            let center = art_rect.center();
            let play_sz = theme.classic.cover_play_px * 0.49 * (0.92 + 0.08 * h);
            if !theme.classic.cover_play_bare {
                ui.painter().circle_filled(
                    center,
                    theme.classic.cover_play_px * 0.5,
                    unorm_black(0.45 * h),
                );
            }
            let play_fg = Color32::WHITE.gamma_multiply(h);
            if state.is_playing {
                icons::paint_lucide_pause_icon(ui.painter(), center, play_sz, play_fg);
            } else {
                icons::paint_lucide_play_icon(ui.painter(), center, play_sz, play_fg);
            }

            if theme.classic.cover_controls {
                let [btn_px, btn_a, btn_grow] = theme.classic.cover_buttons;
                for (dx, is_next, tip) in [
                    (-74.0_f32, false, "Bài trước"),
                    (74.0_f32, true, "Bài tiếp"),
                ] {
                    let c = pos2(center.x + dx, center.y);
                    let btn_rect = Rect::from_center_size(c, vec2(btn_px, btn_px));
                    let btn_id = ui.make_persistent_id(("bong_np_cover_btn", is_next));
                    let resp = ui.interact(btn_rect, btn_id, Sense::click());
                    let b_hov = resp.hovered();
                    if b_hov {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let bh = anim_bool_timed(
                        ui.ctx(),
                        btn_id.with("h"),
                        b_hov,
                        theme.scaled_anim_secs(0.12),
                    );
                    let b_scale = if resp.is_pointer_button_down_on() {
                        0.94
                    } else {
                        1.0 + (btn_grow - 1.0) * bh
                    };
                    let r = btn_px * 0.5 * b_scale;
                    let fill_a = (btn_a + 0.14 * bh).min(0.85) * h;
                    if fill_a > 0.002 {
                        ui.painter().circle_filled(c, r, unorm_black(fill_a));
                    }
                    let icon_sz = 20.0 * b_scale;
                    let fg = Color32::WHITE.gamma_multiply(h);
                    if is_next {
                        icons::paint_next_icon(ui.painter(), c, icon_sz, fg);
                    } else {
                        icons::paint_prev_icon(ui.painter(), c, icon_sz, fg);
                    }
                    if resp.on_hover_text(tip).clicked() {
                        transport_clicked = true;
                        if is_next {
                            actions.next = true;
                        } else {
                            actions.prev = true;
                        }
                    }
                }
            }

            if theme.classic.cover_progress && state.duration_ms > 0 {
                let prog = (state.position_ms as f32 / state.duration_ms as f32).clamp(0.0, 1.0);
                let pad_x = (f32::from(theme.classic.cover_radius) + 8.0).min(art_dim * 0.2);
                let bar_y = art_rect.bottom() - 12.0;
                let bar_left = art_rect.left() + pad_x;
                let bar_right = (art_rect.right() - pad_x).max(bar_left + 1.0);
                let track_rect = Rect::from_min_max(
                    pos2(bar_left, bar_y - 1.5),
                    pos2(bar_right, bar_y + 1.5),
                );
                ui.painter().rect_filled(
                    track_rect,
                    CornerRadius::same(2),
                    unorm_white(0.22 * h),
                );
                let fill_w = track_rect.width() * prog;
                if fill_w > 0.5 {
                    let fill_rect = Rect::from_min_size(track_rect.min, vec2(fill_w, 3.0));
                    ui.painter().rect_filled(
                        fill_rect,
                        CornerRadius::same(2),
                        Color32::WHITE.gamma_multiply(0.92 * h),
                    );
                }
            }
        }
        if !transport_clicked && art_resp.clicked() {
            actions.toggle_pause = true;
        }
    }

    ui.add_space(stage_layout.gap_after_art);

    if let Some(track) = track_opt {
        let left_title = theme.classic.title_align == TitleAlign::Left;
        let max_text_w = if left_title {
            art_dim
        } else {
            (art_dim + 48.0).min((stage_w - 24.0).max(200.0))
        };
        render_now_playing_title_and_artist(
            ui,
            theme,
            &track.title,
            &track.artist,
            &track.permalink_url,
            max_text_w,
            actions,
            close_requested,
        );
    } else {
        ui.label(
            RichText::new("Chưa có bài hát đang phát")
                .font(theme.semibold(20.0))
                .color(theme.on_surface_variant),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_now_playing_title_and_artist(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    title: &str,
    artist: &str,
    permalink_url: &str,
    max_text_w: f32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let center = theme.classic.title_align == TitleAlign::Center;
    let title_px = theme.classic.title_px;
    let artist_px = theme.classic.artist_px;
    let title_font = if theme.classic.title_bold || theme.classic.all_bold {
        theme.bold(title_px)
    } else {
        theme.semibold(title_px)
    };
    let mut title_job = egui::text::LayoutJob {
        halign: if center { Align::Center } else { Align::LEFT },
        wrap: egui::text::TextWrapping {
            max_width: max_text_w,
            max_rows: 2,
            break_anywhere: false,
            overflow_character: Some('…'),
        },
        ..Default::default()
    };
    title_job.append(
        title,
        0.0,
        egui::text::TextFormat {
            font_id: title_font,
            color: theme.on_surface,
            ..Default::default()
        },
    );
    let title_galley = ui.painter().layout_job(title_job);

    let artist_base = theme
        .classic
        .artist_alpha
        .map_or(theme.on_surface_variant, |a| theme.on_surface.gamma_multiply(a));
    let mut artist_job = egui::text::LayoutJob::simple_singleline(
        artist.to_owned(),
        theme.body_font(artist_px),
        artist_base,
    );
    artist_job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let artist_galley = ui.painter().layout_job(artist_job);

    let artist_offset_y = if title_galley.rows.len() <= 1 {
        title_px * 1.4
    } else {
        (title_galley.size().y + 6.0).max(title_px * 1.4)
    };
    let artist_h = artist_galley.size().y.max(artist_px + 2.5);
    let block_h = artist_offset_y + artist_h;
    let (block_rect, _) = ui.allocate_exact_size(vec2(max_text_w, block_h), Sense::empty());

    let title_x = if center {
        block_rect.center().x
    } else {
        block_rect.left()
    };
    ui.painter()
        .galley(pos2(title_x, block_rect.top()), title_galley, theme.on_surface);

    let artist_w = artist_galley.size().x.min(max_text_w).max(1.0);
    let artist_left = if center {
        block_rect.center().x - artist_w * 0.5
    } else {
        block_rect.left()
    };
    let artist_rect = Rect::from_min_size(
        pos2(artist_left, block_rect.top() + artist_offset_y),
        vec2(artist_w, artist_h),
    );
    let artist_resp = ui.interact(
        artist_rect,
        ui.make_persistent_id(("np_stage_artist", artist)),
        Sense::click(),
    );
    let artist_hovered = artist_resp.hovered();
    if artist_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let artist_fg = if artist_hovered {
        theme.on_surface
    } else {
        artist_base
    };
    ui.painter().galley(
        pos2(
            artist_rect.left(),
            artist_rect.center().y - artist_galley.size().y * 0.5,
        ),
        artist_galley,
        artist_fg,
    );
    if artist_hovered {
        let ul_y = (artist_rect.bottom() - 1.0).min(artist_rect.center().y + 8.5);
        ui.painter().line_segment(
            [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
        );
    }
    if artist_resp.clicked() {
        actions.open_artist_by_name = Some((artist.to_owned(), permalink_url.to_owned()));
        *close_requested = true;
    }
}

fn paint_cover_fallback(
    painter: &egui::Painter,
    rect: Rect,
    rounding: CornerRadius,
    fallback_char: Option<char>,
    theme: &BongTheme,
    alpha: f32,
) {
    painter.rect_filled(
        rect,
        rounding,
        theme.surface_container_high.gamma_multiply(alpha),
    );
    let fg = theme.on_surface_variant.gamma_multiply(alpha);
    if let Some(ch) = fallback_char.filter(|c| !c.is_whitespace()) {
        let glyph: String = ch.to_uppercase().collect();
        let font_sz = (rect.height() * 0.40).clamp(13.0, 26.0);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            theme.display(font_sz),
            fg,
        );
    } else {
        icons::paint_music_note_icon(painter, rect.center(), rect.height() * 0.44, fg);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_up_next_panel(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    panel_w: f32,
    panel_h: f32,
    actions: &mut ViewsActions,
) {
    ui.set_width(panel_w.max(200.0));
    ui.set_height(panel_h.max(120.0));

    let pill_rest = unorm_ink(theme.is_light, 0.07);

    Frame::NONE
        .inner_margin(Margin {
            left: 0,
            right: 14,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Tiếp theo")
                        .font(theme.display(17.0))
                        .color(theme.on_surface),
                );
                Frame::new()
                    .fill(pill_rest)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(state.queue.len().to_string())
                                .font(theme.mono(11.0))
                                .color(theme.on_surface_variant),
                        );
                    });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let vibe_on = state.auto_radio_enabled;
                    let vibe_id = ui.make_persistent_id("np_up_next_auto_vibe");
                    let sw_t = anim_bool_timed(
                        ui.ctx(),
                        vibe_id.with("sw"),
                        vibe_on,
                        theme.scaled_anim_secs(0.14),
                    );
                    let label_fg = if vibe_on {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    let label_galley = ui.painter().layout_no_wrap(
                        "Auto-Vibe".to_owned(),
                        theme.medium(12.0),
                        label_fg,
                    );
                    let row_w = label_galley.size().x + 8.0 + 28.0 + 8.0;
                    let (row_rect, row_resp) =
                        ui.allocate_exact_size(vec2(row_w, 26.0), Sense::click());
                    let hov = row_resp.hovered();
                    if hov {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter().rect_filled(
                            row_rect,
                            CornerRadius::same(13),
                            unorm_ink(theme.is_light, 0.08),
                        );
                    }
                    ui.painter().galley(
                        pos2(
                            row_rect.left() + 6.0,
                            row_rect.center().y - label_galley.size().y * 0.5,
                        ),
                        label_galley,
                        label_fg,
                    );
                    let sw_rect = Rect::from_center_size(
                        pos2(row_rect.right() - 18.0, row_rect.center().y),
                        vec2(26.0, 15.0),
                    );
                    let sw_track = lerp_color(unorm_ink(theme.is_light, 0.18), theme.primary, sw_t);
                    ui.painter()
                        .rect_filled(sw_rect, CornerRadius::same(8), sw_track);
                    let thumb_x = egui::lerp((sw_rect.left() + 7.5)..=(sw_rect.right() - 7.5), sw_t);
                    let thumb_col = lerp_color(theme.on_surface_variant, theme.on_primary, sw_t);
                    ui.painter()
                        .circle_filled(pos2(thumb_x, sw_rect.center().y), 5.0, thumb_col);
                    if row_resp
                        .on_hover_text("Tự động thêm nhạc cùng vibe khi sắp hết hàng đợi")
                        .clicked()
                    {
                        actions.set_auto_radio_enabled = Some(!vibe_on);
                    }
                });
            });
        });

    ui.add_space(10.0);

    if state.queue.is_empty() {
        Frame::new()
            .fill(unorm_ink(theme.is_light, 0.04))
            .corner_radius(CornerRadius::same(theme.classic.queue_look.radius))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 14.0).max(120.0));
                ui.label(
                    RichText::new("Chưa có bài tiếp theo trong hàng đợi.")
                        .font(theme.body_font(13.0))
                        .color(theme.on_surface_variant),
                );
            });
    } else {
        let uses_fade = queue_uses_bottom_fade(theme);
        let autoscroll = should_autoscroll_queue(ui.ctx(), "now_playing_up_next_scroll", state);
        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("now_playing_up_next_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                        let row_w = ui.available_width();
                        for (idx, track) in state.queue.iter().enumerate() {
                            let is_cur = state.queue_index == Some(idx);
                            let row_outcome = render_queue_track_row(
                                ui,
                                theme,
                                artwork,
                                ("np_up_next_row", idx, track.id),
                                track,
                                row_w,
                                is_cur,
                                state.is_playing,
                                liked_ids.contains(&track.id),
                                false,
                            );
                            if autoscroll && is_cur {
                                ui.scroll_to_rect(row_outcome.rect, Some(Align::Center));
                            }
                            apply_queue_row_outcome(
                                row_outcome,
                                track,
                                idx,
                                state.queue_index,
                                actions,
                            );
                        }
                        if uses_fade {
                            ui.add_space(QUEUE_BOTTOM_FADE_H + 12.0);
                        }
                    });
            });
        if uses_fade && scroll_out.inner_rect.height() > QUEUE_BOTTOM_FADE_H {
            let vp = scroll_out.inner_rect;
            let fade_rect = Rect::from_min_max(
                pos2(vp.left(), vp.bottom() - QUEUE_BOTTOM_FADE_H),
                vp.max,
            );
            paint_queue_bottom_fade(ui.painter(), fade_rect, theme.surface);
        }
    }
}

pub fn np_backdrop_rect(panel_rect: Rect, player_bar_h: f32) -> Rect {
    Rect::from_min_max(
        panel_rect.min,
        pos2(panel_rect.right(), panel_rect.bottom() + player_bar_h),
    )
}

pub fn now_playing_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
    let top_l = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 102);
    let top_r = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 46);
    let bot_l = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 20);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_l);
    mesh.colored_vertex(rect.right_top(), top_r);
    mesh.colored_vertex(rect.right_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(rect.left_bottom(), bot_l);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

#[cfg(test)]
mod tests {
    use bong::models::{CrossfadeStyle, RepeatMode, Track};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, YTM_IDLE_ACCENT};
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn now_playing_renders_zero_circular_action_buttons_under_artist_across_all_5_presets() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 10_000,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 1,
                title: "Clean Stage Track".into(),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/test/1".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        };

        let liked = HashSet::new();
        for preset in PresetId::ALL {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let cfg = AppearanceConfig {
                preset,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
            theme.apply(&ctx);
            let mut trans = NowPlayingTransition::default();
            let mut np_bd = CoverBackdrop::new("np_test");
            let mut win_actions = WindowActions::default();

            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))),
                    ..Default::default()
                },
                |ctx| {
                    let step = step_now_playing_state(
                        ctx,
                        &theme,
                        &state,
                        None,
                        YTM_IDLE_ACCENT,
                        true,
                        &mut trans,
                    );
                    let _ = render_now_playing_sheet(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        true,
                        72.0,
                        &trans,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                    );
                },
            );

            // None of the removed 3 circular 36px (radius 18px) buttons may be painted.
            let has_36px_circle_btn = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Circle(c) => (c.radius - 18.0).abs() < 0.2,
                _ => false,
            });
            assert!(
                !has_36px_circle_btn,
                "{preset:?} must not render the 3 circular action buttons under artist"
            );
        }
    }

    #[test]
    fn now_playing_cover_hover_reveals_scrim_play_pause_and_preset_transport_buttons() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 45_000,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 9,
                title: "Hover Transport".into(),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/test/9".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        };
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let hover_center = pos2(screen.center().x, screen.center().y - 40.0);

        let liked = HashSet::new();
        for (preset, expect_controls) in [
            (PresetId::BetterYtm, true),
            (PresetId::Spicy, true),
            (PresetId::Fluent, false),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let cfg = AppearanceConfig {
                preset,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
            theme.apply(&ctx);
            let mut trans = NowPlayingTransition::default();
            let mut np_bd = CoverBackdrop::new("np_hover_test");
            let mut win_actions = WindowActions::default();
            let mut out = egui::FullOutput::default();
            for step_i in 0..3 {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(step_i as f64 * 0.25),
                        events: vec![egui::Event::PointerMoved(hover_center)],
                        ..Default::default()
                    },
                    |ctx| {
                        let step = step_now_playing_state(
                            ctx,
                            &theme,
                            &state,
                            None,
                            YTM_IDLE_ACCENT,
                            true,
                            &mut trans,
                        );
                        let _ = render_now_playing_sheet(
                            ctx,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            step,
                            false,
                            72.0,
                            &trans,
                            &mut np_bd,
                            &mut win_actions,
                            0.0,
                        );
                    },
                );
            }
            let scrim_col = unorm_black(theme.classic.cover_hover_dim);
            let scrim_rect = out
                .shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r) if r.fill == scrim_col => Some(r.rect),
                    _ => None,
                })
                .expect("cover hover scrim");
            let art_center = scrim_rect.center();
            let has_side_transport = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => {
                    (t.pos.x - (art_center.x - 74.0)).abs() < 24.0
                        && (t.pos.y - art_center.y).abs() < 24.0
                }
                _ => false,
            });
            assert_eq!(
                has_side_transport, expect_controls,
                "{preset:?} cover_controls transport expectation"
            );
            let expected_pause_sz = theme.classic.cover_play_px * 0.49;
            let has_hollow_pause = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => {
                    t.galley.job.text == "\u{e12e}"
                        && t.galley
                            .job
                            .sections
                            .first()
                            .is_some_and(|s| s.format.font_id.size >= expected_pause_sz * 0.95)
                }
                _ => false,
            });
            assert!(
                has_hollow_pause,
                "{preset:?} cover hover must render hollow Lucide PAUSE glyph at ~{expected_pause_sz}px"
            );
            if preset == PresetId::BetterYtm {
                let expected_btn_r = theme.classic.cover_buttons[0] * 0.5;
                assert!(out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Circle(c) => {
                        (c.radius - expected_btn_r).abs() < 0.8
                            && (c.center.x - art_center.x).abs() > 60.0
                    }
                    _ => false,
                }));
            }
        }
    }

    #[test]
    fn now_playing_split_and_panel_glide_formulae_hold() {
        assert_eq!(np_col_width(1000.0), 1000.0_f32 * 0.42);
        assert_eq!(
            np_art_side(500.0, 700.0),
            (500.0_f32 * 0.82).min(700.0 - 120.0).clamp(180.0, 440.0)
        );
        assert_eq!(np_backdrop_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)), 72.0).bottom(), 672.0);
        assert_eq!(np_panel_visibility(0.0, false), 0.0);
        assert_eq!(np_panel_visibility(0.18, true), 0.0);
        assert_eq!(np_panel_visibility(1.0, true), 1.0);
    }

    #[test]
    fn now_playing_vertical_clamp_prevents_overlap_at_compact_heights_across_all_5_presets() {
        for preset in PresetId::ALL {
            let spec = preset.spec();
            for stage_h in [340.0_f32, 420.0, 560.0] {
                for two_line in [false, true] {
                    let layout = compute_now_playing_stage_layout(460.0, stage_h, &spec, two_line);
                    let content_bottom = layout.top_pad
                        + layout.art_dim
                        + layout.gap_after_art
                        + layout.text_h
                        + layout.extra_controls_h;
                    assert!(
                        layout.art_dim >= 96.0,
                        "{preset:?} stage_h={stage_h} art_dim={}",
                        layout.art_dim
                    );
                    assert!(
                        content_bottom <= stage_h + 0.5,
                        "{preset:?} stage_h={stage_h} two_line={two_line} overflowed: {content_bottom} > {stage_h}"
                    );
                }
            }
        }
    }
}
