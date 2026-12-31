use std::collections::HashSet;
use std::time::Duration;

use bong::audio::AudioState;
use bong::models::Track;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Mesh, Order, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::backdrop::{
    CoverBackdrop, KAWARP_DEFAULT_DITHER, KawarpUniforms, kawarp_beat_pulse, paint_kawarp_frame,
};
use crate::ui::classic::chrome::{
    CLASSIC_BTN_W, NOTCH_ACTION_SLOT_W, NOTCH_AREA_ID, NOTCH_BUTTON_RADIUS, NOTCH_BUTTON_SIZE,
    NOTCH_FLARE, NOTCH_H, NOTCH_TOTAL_W, START_NOTCH_W, notch_action_slot_rect,
    notch_items_center_y, notch_items_right, notch_width, paint_start_notch,
    set_notch_items_w, titlebar_right_gap,
};
use crate::ui::classic::icons;
use crate::ui::classic::preset::{ClassicPreset, PresetId, TitleAlign};
use crate::ui::classic::queue::{
    QUEUE_DISSOLVE_H, apply_queue_row_outcome, queue_effective_cutoff_y, queue_row_dissolve_alpha,
    queue_uses_bottom_fade, render_queue_track_row, should_autoscroll_queue,
};
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT, ThemePreset};
use crate::ui::classic::widgets::{
    TRACK_ROW_GAP, render_auto_vibe_row, render_skeleton_track_rows, show_vertical_scroll,
};
use crate::ui::color::{
    anim_bool_timed, attenuate_wash_color, ease_out_cubic, lerp_color, mix_rgb, unorm_black,
    unorm_ink, unorm_tint, unorm_white,
};
use crate::ui::row_drag::{self, RowDrag, Rows};
use crate::ui::state::{ViewsActions, WindowActions};
use crate::ui::volume_wheel::VolumeWheel;
use crate::ui::window_frame::handle_drag_response;

pub const NOW_PLAYING_ANIM_SECS: f32 = 0.4;
pub const NOW_PLAYING_PANEL_ANIM_SECS: f32 = 0.6;
pub const NOW_PLAYING_TAB_ANIM_SECS: f32 = 0.45;
pub const NOW_PLAYING_CROSSFADE_SECS: f32 = crate::ui::classic::preset::BACKDROP_CROSSFADE_SECS;
const NOW_PLAYING_TOP_STRIP_H: f32 = 44.0;
const NP_CONTENT_INSET_X: f32 = 36.0;
const NP_COL_GAP: f32 = 28.0;
pub const NP_WIDE_MIN_W: f32 = 960.0;
pub const NP_MEDIUM_MIN_W: f32 = 640.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NowPlayingLayoutMode {
    Wide,
    Medium,
    Narrow,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NowPlayingResponsiveLayout {
    pub mode: NowPlayingLayoutMode,
    pub inset_x: f32,
    pub col_gap: f32,
    pub left_w: f32,
    pub right_w: f32,
    pub art_max_side: f32,
    pub compact_header_h: f32,
    pub list_h: f32,
}

/// Computes responsive breakpoints for Now Playing:
/// - `Wide` (`>= 960px`): preserves existing 42%/58% fullscreen 2-column layout.
/// - `Medium` (`640..960px`): scales cover column (`170..230px` square art) so Queue/Related stays visible side-by-side.
/// - `Narrow` (`< 640px`): compact horizontal header on top + full remaining height dedicated to Queue/Related.
pub fn compute_now_playing_responsive_layout(
    avail_w: f32,
    content_h: f32,
) -> NowPlayingResponsiveLayout {
    if avail_w >= NP_WIDE_MIN_W {
        let inset_x = NP_CONTENT_INSET_X;
        let inner_w = (avail_w - inset_x * 2.0).max(0.0);
        let left_w = np_col_width(inner_w);
        let right_w = (inner_w - left_w - NP_COL_GAP).max(0.0);
        NowPlayingResponsiveLayout {
            mode: NowPlayingLayoutMode::Wide,
            inset_x,
            col_gap: NP_COL_GAP,
            left_w,
            right_w,
            art_max_side: 440.0,
            compact_header_h: 0.0,
            list_h: content_h,
        }
    } else if avail_w >= NP_MEDIUM_MIN_W {
        let inset_x = 20.0;
        let col_gap = 18.0;
        let inner_w = (avail_w - inset_x * 2.0).max(0.0);
        let t = ((avail_w - NP_MEDIUM_MIN_W) / (NP_WIDE_MIN_W - NP_MEDIUM_MIN_W)).clamp(0.0, 1.0);
        let art_max_side = 170.0 + t * 60.0;
        let left_w = (210.0 + t * 85.0).min(inner_w * 0.40);
        let right_w = (inner_w - left_w - col_gap).max(260.0);
        NowPlayingResponsiveLayout {
            mode: NowPlayingLayoutMode::Medium,
            inset_x,
            col_gap,
            left_w,
            right_w,
            art_max_side,
            compact_header_h: 0.0,
            list_h: content_h,
        }
    } else {
        let inset_x = 16.0;
        let inner_w = (avail_w - inset_x * 2.0).max(240.0);
        let compact_header_h = 74.0;
        let list_h = (content_h - compact_header_h - 12.0).max(120.0);
        NowPlayingResponsiveLayout {
            mode: NowPlayingLayoutMode::Narrow,
            inset_x,
            col_gap: 0.0,
            left_w: inner_w,
            right_w: inner_w,
            art_max_side: 56.0,
            compact_header_h,
            list_h,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NpTab {
    Art,
    #[default]
    UpNext,
    Related,
}

impl NpTab {
    pub const fn is_panel_open(self) -> bool {
        !matches!(self, Self::Art)
    }

    pub const fn toggle(self, target: Self) -> Self {
        if matches!(
            (self, target),
            (Self::UpNext, Self::UpNext)
                | (Self::Related, Self::Related)
                | (Self::Art, Self::Art)
        ) {
            Self::Art
        } else {
            target
        }
    }
}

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

pub fn np_tab_transition_frame(w: f32, active: bool) -> (f32, f32) {
    let w = w.clamp(0.0, 1.0);
    if active {
        let vis = ease_out_cubic(((w - 0.35) / 0.65).clamp(0.0, 1.0));
        (vis, 18.0 * (1.0 - vis))
    } else {
        let x = ((w - 0.45) / 0.55).clamp(0.0, 1.0);
        (x * x * (3.0 - 2.0 * x), 0.0)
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
    /// Phase 1 (`np_t < 0.5`): `1 -> 0` fade-out for shell notch Avatar (`0.0` for `np_t >= 0.5`).
    pub avatar_alpha: f32,
    /// Phase 2 (`np_t >= 0.5`): `0 -> 1` fade-in for Now Playing `⋯` and `∨` (`0.0` for `np_t < 0.5`).
    pub ctrl_alpha: f32,
}

/// Phase 1 (`np_t < 0.5`): shell Avatar fades out (`1 -> 0`); strictly `0.0` for `np_t >= 0.5`.
pub fn np_avatar_alpha(np_t: f32) -> f32 {
    if np_t >= 0.5 {
        0.0
    } else {
        (1.0 - np_t * 2.0).clamp(0.0, 1.0)
    }
}

/// Phase 2 (`np_t >= 0.5`): Now Playing `⋯` and top-left `∨` fade in (`0 -> 1`); strictly `0.0` for `np_t < 0.5`.
pub fn np_ctrl_alpha(np_t: f32) -> f32 {
    if np_t < 0.5 {
        0.0
    } else {
        ((np_t - 0.5) * 2.0).clamp(0.0, 1.0)
    }
}

/// The sheet fully hides the page only once the slide has finished (`ytm-rs`: `np >= 1.0`).
pub fn np_covers_page(np_t: f32) -> bool {
    np_t >= 1.0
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
        avatar_alpha: np_avatar_alpha(slide_t),
        ctrl_alpha: np_ctrl_alpha(slide_t),
    }
}

/// Renders the slide-up Now Playing sheet when `step.sheet_visible` is true.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_sheet(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    step: NowPlayingStep,
    np_tab: &mut NpTab,
    related_tracks: &[Track],
    artist_tracks: &[Track],
    related_loading: bool,
    window_fullscreen: bool,
    player_bar_h: f32,
    transition: &NowPlayingTransition,
    np_backdrop: &mut CoverBackdrop,
    win_actions: &mut WindowActions,
    bg_time: f64,
) -> (ViewsActions, bool, bool) {
    let (actions, close, ui_anim, bd_anim) = render_now_playing_sheet_ex(
        ctx,
        theme,
        state,
        liked_ids,
        artwork,
        step,
        np_tab,
        related_tracks,
        artist_tracks,
        related_loading,
        window_fullscreen,
        player_bar_h,
        transition,
        np_backdrop,
        win_actions,
        bg_time,
        0.0,
    );
    (actions, close, ui_anim || bd_anim)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_sheet_ex(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    step: NowPlayingStep,
    np_tab: &mut NpTab,
    related_tracks: &[Track],
    artist_tracks: &[Track],
    related_loading: bool,
    window_fullscreen: bool,
    player_bar_h: f32,
    transition: &NowPlayingTransition,
    np_backdrop: &mut CoverBackdrop,
    win_actions: &mut WindowActions,
    bg_time: f64,
    audio_level: f32,
) -> (ViewsActions, bool, bool, bool) {
    render_now_playing_sheet_full(
        ctx,
        theme,
        state,
        liked_ids,
        artwork,
        step,
        np_tab,
        related_tracks,
        artist_tracks,
        related_loading,
        window_fullscreen,
        player_bar_h,
        transition,
        np_backdrop,
        win_actions,
        bg_time,
        audio_level,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_sheet_full(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    step: NowPlayingStep,
    np_tab: &mut NpTab,
    related_tracks: &[Track],
    artist_tracks: &[Track],
    related_loading: bool,
    window_fullscreen: bool,
    player_bar_h: f32,
    transition: &NowPlayingTransition,
    np_backdrop: &mut CoverBackdrop,
    win_actions: &mut WindowActions,
    bg_time: f64,
    audio_level: f32,
    mut volume_wheel: Option<&mut VolumeWheel>,
    mut row_drag: Option<&mut Option<RowDrag>>,
) -> (ViewsActions, bool, bool, bool) {
    if !step.sheet_visible {
        return (ViewsActions::default(), false, false, false);
    }

    let np_theme = theme.dark_for_now_playing();
    let theme = &np_theme;

    let display_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let cur_url = display_track.and_then(|tr| tr.artwork_url.as_deref());

    let panel_open = np_tab.is_panel_open();
    let p = ctx
        .animate_bool_with_time(
            Id::new("np-panel"),
            panel_open,
            theme.scaled_anim_secs(NOW_PLAYING_PANEL_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let np_panel_animating = p > 0.0 && p < 1.0;
    if np_panel_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    let last_open_tab_id = Id::new("bong_np_last_open_tab");
    if panel_open {
        ctx.data_mut(|d| d.insert_temp(last_open_tab_id, *np_tab));
    }
    let display_panel_tab = if panel_open {
        *np_tab
    } else {
        ctx.data(|d| d.get_temp::<NpTab>(last_open_tab_id))
            .unwrap_or(NpTab::UpNext)
    };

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
    let mut pill_animating = false;
    let mut np_tab_animating = false;

    let screen = ctx.screen_rect();
    let top = screen.top();
    let bottom = (screen.bottom() - player_bar_h).max(top + 120.0);
    let avail_h = bottom - top;
    let avail_w = screen.width().max(320.0);
    let y_offset = (1.0 - step.slide_t) * avail_h;
    let overlay_rect = Rect::from_min_size(pos2(screen.left(), top + y_offset), vec2(avail_w, avail_h));
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), screen.bottom()));
    let resp_layout = compute_now_playing_responsive_layout(avail_w, (avail_h - 64.0).max(120.0));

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
                unorm_tint(theme.surface, 242.0 / 255.0)
            } else {
                theme.surface
            };
            let painter = ui.painter();
            let backdrop = np_backdrop_rect(panel_rect, player_bar_h);
            let cover_luma = small_img.as_ref().map_or(0.0, crate::ui::classic::backdrop::mean_luma);
            let scrim_a = crate::ui::classic::backdrop::np_scrim_alpha(
                theme.classic.np_dim,
                cover_luma,
                theme.dim_bright,
                theme.bg_brightness,
            );
            let scrim = unorm_tint(theme.surface, scrim_a);
            let raw_tint = cur_url.and_then(|u| artwork.accent_color(u));
            let bd_frame = np_backdrop.step(
                ctx,
                theme.classic.id,
                !theme.flat_bg,
                cur_url,
                small_img.as_ref(),
                raw_tint,
                theme.classic.bg_saturation,
                false, // readable_dim in the scrim replaces the legacy per-pixel cap
                base_fill,
                scrim,
                1.0,
                now_secs,
                theme.scaled_anim_secs(theme.classic.crossfade_secs),
            );
            np_bd_animating = bd_frame.animating;
            if np_bd_animating {
                ctx.request_repaint_after(Duration::from_millis(33));
            }

            let drifting = theme.anim_bg && theme.bg_speed > 0.0;
            let animated_kawarp = drifting && !theme.flat_bg;
            let pulse = if animated_kawarp && state.is_playing {
                kawarp_beat_pulse(audio_level, 0.0, 1.0)
            } else {
                0.0
            };
            paint_kawarp_frame(
                painter,
                backdrop,
                bd_frame,
                KawarpUniforms {
                    time: bg_time as f32,
                    intensity: if animated_kawarp { 1.0 } else { 0.0 },
                    scale: 1.2 + pulse,
                    saturation: theme.classic.bg_saturation,
                    contrast: 1.0,
                    dither: KAWARP_DEFAULT_DITHER,
                    rotate: 0.0,
                },
            );

            if !(!theme.flat_bg && bd_frame.cur.tex.is_some())
                && !theme.flat_bg
                && theme.classic.ambient_cover_sync
            {
                let wash = attenuate_wash_color(
                    step.accent,
                    theme.dim_bright,
                    theme.bg_brightness,
                    theme.is_light,
                );
                painter.add(Shape::mesh(now_playing_wash_mesh(backdrop, wash)));
            }

            let drag_left = if step.ctrl_alpha > 0.0 {
                if theme.classic_titlebar {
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
                        unorm_ink(theme.is_light, (0.06 + 0.09 * h) * step.ctrl_alpha),
                    );
                    let chev_fg = unorm_tint(
                        mix_rgb(theme.on_surface_variant, theme.on_surface, h),
                        step.ctrl_alpha,
                    );
                    icons::paint_chevron_up_down_icon(painter, close_center, 19.0, true, chev_fg);
                    if close_resp
                        .on_hover_text(theme.tr("Thu gọn (Esc)", "Collapse (Esc)"))
                        .clicked()
                        && step.ctrl_alpha >= 0.5
                    {
                        close_requested = true;
                    }
                    close_rect.right() + 10.0
                } else {
                    let start_area_rect = Rect::from_min_size(
                        screen.left_top(),
                        vec2(START_NOTCH_W + NOTCH_FLARE + 2.0, NOTCH_H),
                    );
                    let gfx = ctx.layer_painter(egui::LayerId::new(
                        Order::Foreground,
                        Id::new("bong_np_start_notch_gfx"),
                    ));
                    let notch_body = paint_start_notch(
                        &gfx,
                        screen.left_top(),
                        1.0 / ctx.pixels_per_point().max(1.0),
                        step.ctrl_alpha,
                    );
                    let close_pill_rect = Rect::from_min_size(
                        pos2(screen.left() + 3.0, screen.top() + 3.0),
                        NOTCH_BUTTON_SIZE,
                    );
                    let mut close_hovered = false;
                    let mut close_clicked = false;
                    let close_id = ui.make_persistent_id("bong_np_top_left_close");
                    egui::Area::new(Id::new("bong_np_start_notch"))
                        .order(Order::Foreground)
                        .movable(false)
                        .constrain(false)
                        .fade_in(false)
                        .fixed_pos(start_area_rect.min)
                        .default_size(start_area_rect.size())
                        .show(ctx, |nui| {
                            nui.set_clip_rect(start_area_rect);
                            let _ = nui.allocate_exact_size(start_area_rect.size(), Sense::empty());
                            let close_resp = nui.interact(close_pill_rect, close_id, Sense::click());
                            close_hovered = close_resp.hovered();
                            if close_hovered {
                                nui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            close_clicked = close_resp
                                .on_hover_text(theme.tr("Thu gọn (Esc)", "Collapse (Esc)"))
                                .clicked();
                        });
                    let h = anim_bool_timed(
                        ctx,
                        close_id.with("hov"),
                        close_hovered,
                        theme.scaled_anim_secs(0.15),
                    );
                    if h > 0.001 {
                        gfx.rect_filled(
                            close_pill_rect,
                            CornerRadius::same(7),
                            unorm_white(0.14 * h * step.ctrl_alpha),
                        );
                    }
                    let chev_fg = unorm_tint(
                        mix_rgb(theme.on_surface_variant, Color32::WHITE, h),
                        step.ctrl_alpha,
                    );
                    icons::paint_chevron_up_down_icon(
                        &gfx,
                        close_pill_rect.center(),
                        18.0,
                        true,
                        chev_fg,
                    );
                    if close_clicked && step.ctrl_alpha >= 0.5 {
                        close_requested = true;
                    }
                    notch_body.right() + 8.0
                }
            } else {
                panel_rect.left()
            };

            let right_reserve = if theme.classic_titlebar {
                CLASSIC_BTN_W * 3.0 + 8.0
            } else {
                NOTCH_TOTAL_W + 8.0
            };
            let (pill_left_limit, p_anim) = if step.ctrl_alpha > 0.0 {
                render_np_top_right_pill(
                    ui,
                    theme,
                    screen,
                    panel_rect,
                    drag_left,
                    np_tab,
                    window_fullscreen,
                    step.slide_t,
                    step.ctrl_alpha,
                    win_actions,
                )
            } else {
                (panel_rect.right() - right_reserve, false)
            };
            pill_animating = p_anim;
            let drag_right = (panel_rect.right() - right_reserve)
                .min(pill_left_limit)
                .max(drag_left);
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
                    panel_rect.left() + resp_layout.inset_x,
                    (panel_rect.top() + 48.0).min(panel_rect.bottom()),
                ),
                pos2(
                    (panel_rect.right() - resp_layout.inset_x)
                        .max(panel_rect.left() + resp_layout.inset_x),
                    (panel_rect.bottom() - 16.0).max(panel_rect.top() + 48.0),
                ),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let content_h = ui.available_height().max(120.0);
                    let resp_layout = compute_now_playing_responsive_layout(avail_w, content_h);
                    match resp_layout.mode {
                        NowPlayingLayoutMode::Wide | NowPlayingLayoutMode::Medium => {
                            let gap = resp_layout.col_gap;
                            let left_w = resp_layout.left_w;
                            let right_w = resp_layout.right_w;
                            let glide = ease_out_cubic(p);
                            let panel_vis = np_panel_visibility(p, panel_open);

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
                                        resp_layout.art_max_side,
                                        volume_wheel.as_deref_mut(),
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
                                let tab_secs = theme.scaled_anim_secs(NOW_PLAYING_TAB_ANIM_SECS);
                                let parent_clip = ui.clip_rect();
                                for (tab, key) in [
                                    (NpTab::UpNext, "np-tab-upnext"),
                                    (NpTab::Related, "np-tab-related"),
                                ] {
                                    let is_active = display_panel_tab == tab;
                                    let w = ctx
                                        .animate_bool_with_time(Id::new(key), is_active, tab_secs)
                                        .clamp(0.0, 1.0);
                                    if w > 0.0 && w < 1.0 {
                                        np_tab_animating = true;
                                        ctx.request_repaint_after(Duration::from_millis(16));
                                    }
                                    let (vis, rise) = np_tab_transition_frame(w, is_active);
                                    if vis <= 0.001 {
                                        continue;
                                    }
                                    let r = right_rect.translate(vec2(0.0, rise));
                                    let mut rui = ui.new_child(
                                        UiBuilder::new()
                                            .max_rect(r)
                                            .layout(Layout::top_down(Align::Min)),
                                    );
                                    rui.set_clip_rect(right_rect.intersect(parent_clip));
                                    rui.multiply_opacity(panel_vis * vis);
                                    match tab {
                                        NpTab::Related => render_related_panel(
                                            &mut rui,
                                            theme,
                                            state,
                                            related_tracks,
                                            artist_tracks,
                                            related_loading,
                                            liked_ids,
                                            artwork,
                                            right_w,
                                            content_h,
                                            &mut actions,
                                        ),
                                        NpTab::UpNext | NpTab::Art => render_up_next_panel(
                                            &mut rui,
                                            theme,
                                            state,
                                            liked_ids,
                                            artwork,
                                            right_w,
                                            content_h,
                                            row_drag.as_deref_mut(),
                                            &mut actions,
                                        ),
                                    }
                                }
                            } else if !panel_open {
                                for key in ["np-tab-upnext", "np-tab-related"] {
                                    ctx.animate_bool_with_time(Id::new(key), false, 0.0);
                                }
                            }
                        }
                        NowPlayingLayoutMode::Narrow => {
                            let panel_vis = np_panel_visibility(p, panel_open);
                            if panel_open || panel_vis > 0.001 {
                                render_now_playing_compact_header(
                                    ui,
                                    theme,
                                    state,
                                    cur_tex,
                                    prev_tex,
                                    step.accent_blend,
                                    inner_rect.width(),
                                    resp_layout.compact_header_h,
                                    np_tab,
                                    volume_wheel.as_deref_mut(),
                                    &mut actions,
                                    &mut close_requested,
                                );
                                ui.add_space(10.0);
                                let list_top = ui.cursor().min.y;
                                let list_h = (inner_rect.bottom() - list_top).max(120.0);
                                let list_rect = Rect::from_min_size(
                                    pos2(inner_rect.left(), list_top),
                                    vec2(resp_layout.right_w, list_h),
                                );
                                let mut lui = ui.new_child(
                                    UiBuilder::new()
                                        .max_rect(list_rect)
                                        .layout(Layout::top_down(Align::Min)),
                                );
                                match display_panel_tab {
                                    NpTab::Related => render_related_panel(
                                        &mut lui,
                                        theme,
                                        state,
                                        related_tracks,
                                        artist_tracks,
                                        related_loading,
                                        liked_ids,
                                        artwork,
                                        resp_layout.right_w,
                                        list_h,
                                        &mut actions,
                                    ),
                                    NpTab::UpNext | NpTab::Art => render_up_next_panel(
                                        &mut lui,
                                        theme,
                                        state,
                                        liked_ids,
                                        artwork,
                                        resp_layout.right_w,
                                        list_h,
                                        row_drag,
                                        &mut actions,
                                    ),
                                }
                            } else {
                                for key in ["np-tab-upnext", "np-tab-related"] {
                                    ctx.animate_bool_with_time(Id::new(key), false, 0.0);
                                }
                                let _ = show_vertical_scroll(
                                    ui,
                                    "now_playing_compact_scroll",
                                    false,
                                    |ui| {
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
                                                440.0,
                                                volume_wheel,
                                                &mut actions,
                                                &mut close_requested,
                                            );
                                        });
                                    },
                                );
                            }
                        }
                    }
                },
            );
        });

    (
        actions,
        close_requested,
        np_panel_animating || pill_animating || np_tab_animating,
        np_bd_animating,
    )
}

#[derive(Clone, Copy)]
struct NpPillStyle {
    pill_radius: u8,
    chip_radius: u8,
    pill_bg: Color32,
    pill_stroke: Stroke,
    active_bg: Color32,
    active_fg: Color32,
    chip_hover_bg: Color32,
}

fn np_pill_style(theme: &BongTheme) -> NpPillStyle {
    match theme.classic.id {
        PresetId::BetterYtm => NpPillStyle {
            pill_radius: 6,
            chip_radius: 6,
            pill_bg: unorm_black(0.45),
            pill_stroke: Stroke::new(1.0_f32, unorm_white(0.10)),
            active_bg: Color32::WHITE,
            active_fg: TEXT_LIGHT,
            chip_hover_bg: unorm_white(0.10),
        },
        PresetId::Spicy => NpPillStyle {
            pill_radius: 16,
            chip_radius: 12,
            pill_bg: unorm_black(0.38),
            pill_stroke: Stroke::new(1.0_f32, unorm_white(0.14)),
            active_bg: unorm_white(0.22),
            active_fg: Color32::WHITE,
            chip_hover_bg: unorm_white(0.12),
        },
        PresetId::AppleMusicRefine => NpPillStyle {
            pill_radius: 17,
            chip_radius: 14,
            pill_bg: unorm_tint(Color32::from_rgb(0x1E, 0x1E, 0x1E), 0.72),
            pill_stroke: Stroke::new(1.0_f32, unorm_white(0.10)),
            active_bg: Color32::from_rgb(0xFF, 0x30, 0x48),
            active_fg: Color32::WHITE,
            chip_hover_bg: unorm_white(0.12),
        },
        PresetId::Clarity => NpPillStyle {
            pill_radius: 17,
            chip_radius: 14,
            pill_bg: unorm_tint(Color32::from_rgb(0x0E, 0x0E, 0x12), 0.82),
            pill_stroke: Stroke::new(1.0_f32, unorm_white(0.12)),
            active_bg: theme.primary,
            active_fg: theme.on_primary,
            chip_hover_bg: unorm_white(0.12),
        },
        PresetId::Fluent => NpPillStyle {
            pill_radius: 4,
            chip_radius: 4,
            pill_bg: unorm_tint(Color32::from_rgb(0x28, 0x28, 0x28), 0.88),
            pill_stroke: Stroke::new(1.0_f32, unorm_white(0.12)),
            active_bg: theme.primary,
            active_fg: theme.on_primary,
            chip_hover_bg: unorm_white(0.08),
        },
    }
}

fn step_np_notch_extras_targets(
    can_expand: bool,
    want: bool,
    prev_shown: f32,
    cur_t: f32,
) -> (bool, bool) {
    let t_target = can_expand && (want || prev_shown > 0.0);
    let shown_target = can_expand && want && cur_t >= 1.0;
    (t_target, shown_target)
}

#[allow(clippy::too_many_arguments)]
fn render_np_top_right_pill(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    screen: Rect,
    panel_rect: Rect,
    drag_left: f32,
    np_tab: &mut NpTab,
    window_fullscreen: bool,
    slide_t: f32,
    ctrl_alpha: f32,
    win_actions: &mut WindowActions,
) -> (f32, bool) {
    let in_notch = !theme.classic_titlebar;
    let pill_right = if in_notch {
        notch_items_right(screen)
    } else {
        let right_gap = titlebar_right_gap(screen, theme.classic_titlebar);
        (panel_rect.right() - right_gap).max(drag_left + 44.0)
    };
    let pill_cy = if in_notch {
        notch_items_center_y(screen)
    } else {
        panel_rect.top() + 22.0
    };
    let trigger_size = if in_notch { NOTCH_ACTION_SLOT_W } else { 30.0 };
    let trigger_rect = if in_notch {
        notch_action_slot_rect(screen)
    } else {
        Rect::from_center_size(
            pos2(pill_right - trigger_size * 0.5, pill_cy),
            vec2(30.0, 30.0),
        )
    };
    // In the notch the items sit on a sublayer above it (no detached pill); classic
    // title bars have no notch and keep the floating pill.
    let items_layer = egui::LayerId::new(Order::Foreground, Id::new("bong_np_notch_items"));
    let mut builder = UiBuilder::new().id_salt("bong_np_pill").max_rect(screen);
    if in_notch {
        let notch = egui::LayerId::new(Order::Foreground, Id::new(NOTCH_AREA_ID));
        ui.ctx().set_sublayer(notch, items_layer);
        builder = builder.layer_id(items_layer);
    }
    let mut items_ui = ui.new_child(builder);
    if in_notch {
        items_ui.set_clip_rect(screen);
    }
    let ui = &mut items_ui;
    let near = |ui: &egui::Ui, r: Rect| {
        ui.ctx()
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| r.contains(p))
    };
    let style = np_pill_style(theme);
    let chip_r = if in_notch { NOTCH_BUTTON_RADIUS } else { style.chip_radius };

    let strip_font = if theme.classic.id == PresetId::AppleMusicRefine {
        theme.semibold(12.5)
    } else {
        theme.medium(12.5)
    };
    let up_galley = ui.painter().layout_no_wrap(
        theme.tr("Tiếp theo", "Up Next").to_owned(),
        strip_font.clone(),
        Color32::PLACEHOLDER,
    );
    let rel_galley = ui.painter().layout_no_wrap(
        theme.tr("Liên quan", "Related").to_owned(),
        strip_font,
        Color32::PLACEHOLDER,
    );
    let chip_h = if in_notch { NOTCH_BUTTON_SIZE.y - 2.0 } else { 26.0_f32 };
    let chip_pad_x = 10.0_f32;
    let up_w = up_galley.size().x.ceil() + chip_pad_x * 2.0;
    let rel_w = rel_galley.size().x.ceil() + chip_pad_x * 2.0;
    let fs_w = 26.0_f32;
    let gap = 4.0_f32;
    let pad_l = 4.0_f32;
    let expanded_w = (pad_l + fs_w + gap + up_w + gap + rel_w + gap + trigger_size + 2.0)
        .min((pill_right - drag_left).max(trigger_size));

    let state_id = Id::new("bong_np_pill_state");
    let (prev_open, prev_focus, prev_shown) = ui
        .ctx()
        .data(|d| d.get_temp::<(bool, bool, f32)>(state_id))
        .unwrap_or((false, false, 0.0));

    let expanded_near_rect = Rect::from_min_max(
        pos2((pill_right - expanded_w - 8.0).max(drag_left), pill_cy - 20.0),
        pos2(pill_right + if in_notch { 2.0 } else { 6.0 }, pill_cy + 20.0),
    );
    // Tight in the notch: a wider margin would reach the minimize button.
    let rest_near_rect = trigger_rect.expand2(if in_notch { vec2(2.0, 4.0) } else { vec2(14.0, 10.0) });
    let can_expand = np_covers_page(slide_t);
    let pointer_near = if can_expand {
        if prev_open {
            near(ui, expanded_near_rect)
        } else {
            near(ui, rest_near_rect)
        }
    } else {
        false
    };
    let want = can_expand && (pointer_near || prev_focus);
    let (t_target, _) = step_np_notch_extras_targets(can_expand, want, prev_shown, 0.0);
    let raw_t = ui
        .ctx()
        .animate_bool_with_time(
            Id::new("bong_np_pill_open"),
            t_target,
            if can_expand {
                theme.scaled_anim_secs(0.16)
            } else {
                0.0
            },
        )
        .clamp(0.0, 1.0);
    let (_, shown_target) = step_np_notch_extras_targets(can_expand, want, prev_shown, raw_t);
    let raw_shown = ui
        .ctx()
        .animate_bool_with_time(
            Id::new("bong_np_pill_shown"),
            shown_target,
            if can_expand {
                theme.scaled_anim_secs(0.12)
            } else {
                0.0
            },
        )
        .clamp(0.0, 1.0);
    let t = if can_expand { raw_t } else { 0.0 };
    let shown = if can_expand { raw_shown } else { 0.0 };
    let open_t = if can_expand { ease_out_cubic(t) } else { 0.0 };
    let anim = can_expand
        && ((raw_t > 0.0 && raw_t < 1.0)
            || (shown > 0.0 && shown < 1.0)
            || (t_target != (raw_t >= 1.0))
            || ((want || shown > 0.0) != (raw_t >= 1.0))
            || ((want && raw_t >= 1.0) != (shown >= 1.0)));
    if anim {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    let cur_w = trigger_size + (expanded_w - trigger_size) * open_t;
    if in_notch {
        set_notch_items_w(ui.ctx(), cur_w);
    }
    // Left edge for the drag strip: the notch's curve in the notch, else the pill itself.
    let drag_limit = |pill_left: f32| {
        if in_notch {
            screen.right() - notch_width(cur_w) - NOTCH_FLARE - 8.0
        } else {
            pill_left - 8.0
        }
    };
    let pill_h = if in_notch { NOTCH_BUTTON_SIZE.y } else { 34.0_f32 };
    let pill_rect = Rect::from_min_max(
        pos2(pill_right - cur_w, pill_cy - pill_h * 0.5),
        pos2(pill_right, pill_cy + pill_h * 0.5),
    );

    let mut any_focus = false;
    if t <= 0.005 {
        let trig_resp = ui.interact(
            trigger_rect,
            ui.make_persistent_id("bong_np_more_pill_trigger"),
            Sense::click(),
        );
        if trig_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        any_focus |= trig_resp.has_focus();
        if in_notch {
            if trig_resp.hovered() {
                ui.painter().rect_filled(
                    trigger_rect,
                    CornerRadius::same(NOTCH_BUTTON_RADIUS),
                    unorm_white(0.14 * ctrl_alpha),
                );
            }
        } else {
            ui.painter().rect(
                trigger_rect,
                CornerRadius::same(style.pill_radius),
                unorm_tint(style.pill_bg, ctrl_alpha),
                Stroke::new(style.pill_stroke.width, unorm_white(0.12 * ctrl_alpha)),
                StrokeKind::Inside,
            );
        }
        let icon_fg = unorm_tint(
            if trig_resp.hovered() {
                Color32::WHITE
            } else {
                theme.on_surface_variant
            },
            ctrl_alpha,
        );
        icons::paint_more_horiz_icon(ui.painter(), trigger_rect.center(), 18.0, icon_fg);
        ui.ctx().data_mut(|d| {
            d.insert_temp(state_id, (false, any_focus, shown));
        });
        return (drag_limit(trigger_rect.left()), anim);
    }

    if !in_notch {
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(style.pill_radius),
            style.pill_bg,
            style.pill_stroke,
            StrokeKind::Inside,
        );
    }

    if shown > 0.005 {
        let strip_rect = Rect::from_min_max(
            pos2(pill_rect.left() + pad_l, pill_rect.top()),
            pos2((trigger_rect.left() - gap).max(pill_rect.left() + pad_l), pill_rect.bottom()),
        );
        let mut strip_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(strip_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        strip_ui.set_clip_rect(pill_rect);
        strip_ui.multiply_opacity(shown);
        strip_ui.spacing_mut().item_spacing.x = gap;

        let (fs_rect, fs_resp) = strip_ui.allocate_exact_size(vec2(fs_w, chip_h), Sense::click());
        if fs_resp.hovered() {
            strip_ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            strip_ui.painter().rect_filled(
                fs_rect,
                CornerRadius::same(chip_r),
                style.chip_hover_bg,
            );
        }
        any_focus |= fs_resp.has_focus();
        let fs_fg = if fs_resp.hovered() || window_fullscreen {
            Color32::WHITE
        } else {
            theme.on_surface_variant
        };
        icons::paint_fullscreen_icon(
            strip_ui.painter(),
            fs_rect.center(),
            if in_notch { 16.5 } else { 18.0 },
            window_fullscreen,
            fs_fg,
        );
        let fs_tip = if window_fullscreen {
            theme.tr("Thoát toàn màn hình", "Exit fullscreen")
        } else {
            theme.tr("Toàn màn hình", "Fullscreen")
        };
        if fs_resp.on_hover_text(fs_tip).clicked() {
            win_actions.toggle_fullscreen = true;
        }

        let mut render_tab_chip = |sui: &mut egui::Ui,
                                   chip_w: f32,
                                   galley: std::sync::Arc<egui::Galley>,
                                   target: NpTab| {
            let selected = *np_tab == target;
            let (r, resp) = sui.allocate_exact_size(vec2(chip_w, chip_h), Sense::click());
            if resp.hovered() {
                sui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            any_focus |= resp.has_focus();
            let fill = if selected {
                style.active_bg
            } else if resp.hovered() {
                style.chip_hover_bg
            } else {
                Color32::TRANSPARENT
            };
            if fill != Color32::TRANSPARENT {
                sui.painter()
                    .rect_filled(r, CornerRadius::same(chip_r), fill);
            }
            let fg = if selected {
                style.active_fg
            } else if resp.hovered() {
                Color32::WHITE
            } else {
                theme.on_surface_variant
            };
            sui.painter()
                .galley(r.center() - galley.size() * 0.5, galley, fg);
            if resp.clicked() {
                *np_tab = np_tab.toggle(target);
            }
        };

        render_tab_chip(
            &mut strip_ui,
            rel_w,
            rel_galley,
            NpTab::Related,
        );
        render_tab_chip(
            &mut strip_ui,
            up_w,
            up_galley,
            NpTab::UpNext,
        );
    }

    let trig_resp = ui.interact(
        trigger_rect,
        ui.make_persistent_id("bong_np_more_pill_trigger"),
        Sense::click(),
    );
    if trig_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    any_focus |= trig_resp.has_focus();
    icons::paint_more_horiz_icon(
        ui.painter(),
        trigger_rect.center(),
        18.0,
        if trig_resp.hovered() {
            Color32::WHITE
        } else {
            theme.on_surface_variant
        },
    );

    ui.ctx().data_mut(|d| {
        d.insert_temp(state_id, (true, any_focus, shown));
    });
    (drag_limit(pill_rect.left()), anim)
}

/// Compact horizontal track header for very narrow (`< 640px`) Now Playing windows so
/// Queue / Related stays visible underneath with zero wasted space.
#[allow(clippy::too_many_arguments)]
fn render_now_playing_compact_header(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cur_tex: Option<egui::TextureId>,
    prev_tex: Option<egui::TextureId>,
    blend: f32,
    header_w: f32,
    header_h: f32,
    np_tab: &mut NpTab,
    volume_wheel: Option<&mut VolumeWheel>,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let track_opt = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let (hdr_rect, _) = ui.allocate_exact_size(vec2(header_w, header_h), Sense::empty());
    let thumb_side = 56.0_f32.min(header_h - 10.0);
    let thumb_rect = Rect::from_min_size(
        pos2(hdr_rect.left(), hdr_rect.center().y - thumb_side * 0.5),
        vec2(thumb_side, thumb_side),
    );
    let thumb_r = CornerRadius::same(theme.classic.cover_radius.min(10));
    let thumb_size = vec2(thumb_side, thumb_side);
    if blend < 1.0 {
        if let Some(prev_id) = prev_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(prev_id, thumb_size))
                .corner_radius(thumb_r)
                .tint(unorm_white(1.0))
                .paint_at(ui, thumb_rect);
        }
        if let Some(cur_id) = cur_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, thumb_size))
                .corner_radius(thumb_r)
                .tint(unorm_white(blend))
                .paint_at(ui, thumb_rect);
        } else {
            paint_cover_fallback(
                ui.painter(),
                thumb_rect,
                thumb_r,
                track_opt.and_then(|t| t.title.chars().next()),
                theme,
                blend,
            );
        }
    } else if let Some(cur_id) = cur_tex {
        egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, thumb_size))
            .corner_radius(thumb_r)
            .tint(unorm_white(1.0))
            .paint_at(ui, thumb_rect);
    } else {
        paint_cover_fallback(
            ui.painter(),
            thumb_rect,
            thumb_r,
            track_opt.and_then(|t| t.title.chars().next()),
            theme,
            1.0,
        );
    }
    if let Some(vw) = volume_wheel {
        vw.cover(ui, thumb_rect, false);
    }

    let chip_h = 26.0_f32;
    let chip_gap = 6.0_f32;
    let chip_font = theme.medium(11.5);
    let up_galley = ui.painter().layout_no_wrap(
        theme.tr("Tiếp theo", "Up Next").to_owned(),
        chip_font.clone(),
        unorm_white(0.96),
    );
    let rel_galley = ui.painter().layout_no_wrap(
        theme.tr("Liên quan", "Related").to_owned(),
        chip_font,
        unorm_white(0.96),
    );
    let up_w = (up_galley.size().x + 16.0).ceil();
    let rel_w = (rel_galley.size().x + 16.0).ceil();
    let chips_total_w = up_w + chip_gap + rel_w;

    let text_left = thumb_rect.right() + 12.0;
    let text_right = (hdr_rect.right() - chips_total_w - 10.0).max(text_left + 40.0);
    let text_w = (text_right - text_left).max(40.0);

    let title = track_opt.map_or(theme.tr("Chưa phát bài hát", "Nothing playing"), |t| {
        t.title.as_str()
    });
    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        theme.semibold(14.5),
        theme.on_surface,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter().galley(
        pos2(text_left, thumb_rect.top() + 6.0),
        title_galley,
        theme.on_surface,
    );

    if let Some(tr) = track_opt.filter(|t| !t.artist.trim().is_empty()) {
        let mut artist_job = egui::text::LayoutJob::simple_singleline(
            tr.artist.clone(),
            theme.body_font(12.5),
            unorm_white(0.68),
        );
        artist_job.wrap = egui::text::TextWrapping {
            max_width: text_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let artist_galley = ui.painter().layout_job(artist_job);
        let artist_w = artist_galley.size().x.min(text_w).max(1.0);
        let artist_h = artist_galley.size().y.max(16.0);
        let artist_rect =
            Rect::from_min_size(pos2(text_left, thumb_rect.top() + 28.0), vec2(artist_w, artist_h));
        let artist_resp = ui.interact(
            artist_rect,
            ui.make_persistent_id(("np_compact_artist", tr.id)),
            Sense::click(),
        );
        let hovered = artist_resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui.painter().galley(
            artist_rect.min,
            artist_galley,
            if hovered {
                unorm_white(0.95)
            } else {
                unorm_white(0.68)
            },
        );
        if hovered {
            let ul_y = (artist_rect.bottom() - 1.0).min(artist_rect.center().y + 7.5);
            ui.painter().line_segment(
                [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
                Stroke::new(1.0_f32, unorm_white(0.75)),
            );
        }
        if artist_resp.clicked() {
            actions.open_artist_by_name = Some((tr.artist.clone(), tr.permalink_url.clone()));
            *close_requested = true;
        }
    }

    let cy = hdr_rect.center().y;
    let rel_rect = Rect::from_min_size(
        pos2(hdr_rect.right() - rel_w, cy - chip_h * 0.5),
        vec2(rel_w, chip_h),
    );
    let up_rect = Rect::from_min_size(
        pos2(rel_rect.left() - chip_gap - up_w, cy - chip_h * 0.5),
        vec2(up_w, chip_h),
    );
    for (tab, rect, galley, id_salt) in [
        (NpTab::UpNext, up_rect, up_galley, "np_compact_upnext_tab"),
        (NpTab::Related, rel_rect, rel_galley, "np_compact_related_tab"),
    ] {
        let resp = ui.interact(rect, ui.make_persistent_id(id_salt), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let active = *np_tab == tab;
        let bg = if active {
            unorm_white(0.16)
        } else if resp.hovered() {
            unorm_white(0.08)
        } else {
            unorm_white(0.03)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(13),
            bg,
            Stroke::new(1.0_f32, unorm_white(if active { 0.20 } else { 0.08 })),
            StrokeKind::Inside,
        );
        let fg = if active {
            unorm_white(0.98)
        } else {
            unorm_white(0.68)
        };
        ui.painter().galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
        if resp.clicked() {
            *np_tab = tab;
        }
    }

    ui.painter().line_segment(
        [
            pos2(hdr_rect.left(), hdr_rect.bottom() - 0.5),
            pos2(hdr_rect.right(), hdr_rect.bottom() - 0.5),
        ],
        Stroke::new(1.0_f32, unorm_white(0.10)),
    );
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
    art_max_side: f32,
    volume_wheel: Option<&mut VolumeWheel>,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let track_opt = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());

    let est_art = (stage_w * 0.82).clamp(96.0, art_max_side.max(96.0));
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
    let mut stage_layout =
        compute_now_playing_stage_layout(stage_w, stage_h, &theme.classic, two_line_title);
    let art_cap = art_max_side.max(96.0);
    if stage_layout.art_dim > art_cap {
        stage_layout.art_dim = art_cap;
        let reserved = stage_layout.gap_after_art
            + stage_layout.text_h
            + stage_layout.extra_controls_h
            + 12.0;
        stage_layout.top_pad = ((stage_h - (stage_layout.art_dim + reserved)) * 0.38).max(8.0);
    }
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
        let base_tint = unorm_white(1.0);
        if let Some(prev_id) = prev_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(prev_id, art_size))
                .corner_radius(art_rounding)
                .tint(base_tint)
                .paint_at(ui, art_rect);
        } else {
            ui.painter()
                .rect_filled(art_rect, art_rounding, theme.surface_container_high);
        }
        let tint = unorm_white(blend);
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
            color: unorm_black(if theme.is_light { 54.0 / 255.0 } else { 110.0 / 255.0 }),
        }
        .as_shape(art_rect, art_rounding),
    );

    if let Some(vw) = volume_wheel {
        let round = f32::from(theme.classic.cover_radius) >= art_dim * 0.49;
        vw.cover(ui, art_rect, round);
    }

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
            let play_hit = Rect::from_center_size(
                center,
                vec2(theme.classic.cover_play_px, theme.classic.cover_play_px),
            );
            let play_hov = ui.rect_contains_pointer(play_hit);
            let cph = anim_bool_timed(
                ui.ctx(),
                Id::new("bong_np_cover_play_hov"),
                play_hov,
                theme.scaled_anim_secs(0.12),
            );
            let play_scale = 1.0 + (theme.classic.controls.cover_play_hover - 1.0) * cph;
            let play_sz = theme.classic.cover_play_px * 0.49 * (0.92 + 0.08 * h) * play_scale;
            if !theme.classic.cover_play_bare {
                ui.painter().circle_filled(
                    center,
                    theme.classic.cover_play_px * 0.5 * play_scale,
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
                    (-74.0_f32, false, theme.tr("Bài trước", "Previous")),
                    (74.0_f32, true, theme.tr("Bài tiếp", "Next")),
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
                    let icon_sz = 22.0 * b_scale;
                    let fg = Color32::WHITE.gamma_multiply(h);
                    if is_next {
                        icons::paint_next_icon_for_preset(
                            ui.painter(),
                            theme.classic.id,
                            c,
                            icon_sz,
                            fg,
                        );
                    } else {
                        icons::paint_prev_icon_for_preset(
                            ui.painter(),
                            theme.classic.id,
                            c,
                            icon_sz,
                            fg,
                        );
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
            RichText::new(theme.tr("Chưa có bài hát đang phát", "No track currently playing"))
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

    if !artist.trim().is_empty() {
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
    mut row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    ui.set_width(panel_w.max(200.0));
    ui.set_height(panel_h.max(120.0));

    Frame::NONE
        .inner_margin(Margin {
            left: 0,
            right: 14,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            if render_auto_vibe_row(
                ui,
                "np_up_next_auto_vibe",
                None,
                state.auto_radio_enabled,
                None,
                theme,
            ) {
                actions.set_auto_radio_enabled = Some(!state.auto_radio_enabled);
            }
        });

    ui.add_space(10.0);

    let list_id = Id::new("bong_np_up_next_list");
    let row_h = theme.classic.row_look.height;
    if state.queue.is_empty() {
        let box_rect = Frame::new()
            .fill(unorm_ink(theme.is_light, 0.04))
            .corner_radius(CornerRadius::same(theme.classic.queue_look.radius))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 14.0).max(120.0));
                ui.label(
                    RichText::new(theme.tr(
                        "Chưa có bài tiếp theo trong hàng đợi.",
                        "No upcoming tracks in queue.",
                    ))
                    .font(theme.body_font(13.0))
                    .color(theme.on_surface_variant),
                );
            })
            .response
            .rect;
        if let Some(drag) = row_drag {
            let rows = Rows {
                top: box_rect.top(),
                first: 0,
                lowest: 0,
                end: 0,
                row_stride: row_h + TRACK_ROW_GAP,
                item_spacing_y: TRACK_ROW_GAP,
                accent: theme.primary,
                spaced: None,
            };
            if let Some((gap, track)) = row_drag::receive(ui, drag, list_id, rows) {
                actions.insert_queue_at = Some((gap, track));
            }
        }
    } else {
        let uses_fade = queue_uses_bottom_fade(theme);
        let screen = ui.ctx().screen_rect();
        let avail_rect = ui.available_rect_before_wrap();
        let cutoff_y = if uses_fade {
            let bar_cap = queue_effective_cutoff_y(screen, avail_rect, theme);
            Some(bar_cap.map_or(avail_rect.bottom(), |b| avail_rect.bottom().min(b)))
        } else {
            None
        };
        let clip_bounds = Rect::from_min_max(
            avail_rect.min,
            pos2(avail_rect.right(), cutoff_y.unwrap_or(avail_rect.bottom())),
        );
        let autoscroll = should_autoscroll_queue(ui.ctx(), "now_playing_up_next_scroll", state);
        let _ = show_vertical_scroll(ui, "now_playing_up_next_scroll", false, |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(clip_bounds));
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
                            let list_top = ui.cursor().min.y;
                            for (idx, track) in state.queue.iter().enumerate() {
                                let is_cur = state.queue_index == Some(idx);
                                let row_top = ui.cursor().min.y;
                                let row_alpha = cutoff_y
                                    .map_or(1.0, |cy| queue_row_dissolve_alpha(row_top, row_h, cy));
                                let row_rect =
                                    Rect::from_min_size(ui.cursor().min, vec2(row_w, row_h));
                                if row_alpha <= 0.004 || !ui.is_rect_visible(row_rect) {
                                    let (skipped_rect, _) =
                                        ui.allocate_exact_size(vec2(row_w, row_h), Sense::empty());
                                    if autoscroll && is_cur {
                                        ui.scroll_to_rect(skipped_rect, Some(Align::Center));
                                    }
                                    continue;
                                }
                                ui.scope(|ui| {
                                    if row_alpha < 0.999 {
                                        ui.multiply_opacity(row_alpha);
                                    }
                                    if let Some(drag) = row_drag.as_deref_mut() {
                                        row_drag::grip(ui, drag, list_id, idx, track, row_h);
                                    }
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
                                        !is_cur,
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
                                });
                            }
                            if let Some(drag) = row_drag {
                                let rows = Rows {
                                    top: list_top,
                                    first: 0,
                                    lowest: 0,
                                    end: state.queue.len(),
                                    row_stride: row_h + TRACK_ROW_GAP,
                                    item_spacing_y: TRACK_ROW_GAP,
                                    accent: theme.primary,
                                    spaced: None,
                                };
                                if let Some(dropped) =
                                    row_drag::feedback(ui, drag, list_id, rows, theme, artwork)
                                {
                                    actions.reorder_queue =
                                        Some((dropped.from, dropped.gap, dropped.track_id));
                                }
                                if let Some((gap, track)) =
                                    row_drag::receive(ui, drag, list_id, rows)
                                {
                                    actions.insert_queue_at = Some((gap, track));
                                }
                            }
                            if uses_fade {
                                ui.add_space(QUEUE_DISSOLVE_H + 12.0);
                            }
                        });
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_np_track_list_rows(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    tracks: &[Track],
    id_salt: &str,
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    cutoff_y: Option<f32>,
    actions: &mut ViewsActions,
) {
    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
    let row_w = ui.available_width();
    let row_h = theme.classic.row_look.height;
    for (idx, track) in tracks.iter().enumerate() {
        let is_cur = active_id == Some(track.id);
        let row_top = ui.cursor().min.y;
        let row_alpha = cutoff_y.map_or(1.0, |cy| queue_row_dissolve_alpha(row_top, row_h, cy));
        let row_rect = Rect::from_min_size(ui.cursor().min, vec2(row_w, row_h));
        if row_alpha <= 0.004 || !ui.is_rect_visible(row_rect) {
            ui.allocate_exact_size(vec2(row_w, row_h), Sense::empty());
            continue;
        }
        ui.scope(|ui| {
            if row_alpha < 0.999 {
                ui.multiply_opacity(row_alpha);
            }
            let outcome = render_queue_track_row(
                ui,
                theme,
                artwork,
                (id_salt, idx, track.id),
                track,
                row_w,
                is_cur,
                is_playing,
                liked_ids.contains(&track.id),
                false,
            );
            if outcome.artist_clicked {
                actions.open_artist_by_name =
                    Some((track.artist.clone(), track.permalink_url.clone()));
            }
            if outcome.like_clicked {
                actions.toggle_like = Some(track.clone());
            }
            if outcome.play_next_clicked {
                actions.play_next = Some(track.clone());
            }
            if outcome.enqueue_clicked {
                actions.enqueue = Some(track.clone());
            }
            if outcome.copy_url_clicked {
                actions.copy_url = Some(track.permalink_url.clone());
            }
            if outcome.row_clicked {
                actions.set_queue_and_play = Some((tracks.to_vec(), idx));
            }
        });
    }
}

/// Related tracks minus those already listed in `Tiếp theo`, so the two tabs never show the same rows.
fn dedup_related(related: &[Track], queue: &[Track]) -> Vec<Track> {
    let queued: HashSet<u64> = queue.iter().map(|t| t.id).collect();
    related.iter().filter(|t| !queued.contains(&t.id)).cloned().collect()
}

#[allow(clippy::too_many_arguments)]
fn render_related_panel(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    related_tracks: &[Track],
    artist_tracks: &[Track],
    related_loading: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    panel_w: f32,
    panel_h: f32,
    actions: &mut ViewsActions,
) {
    ui.set_width(panel_w.max(200.0));
    ui.set_height(panel_h.max(120.0));

    let related_tracks = &dedup_related(related_tracks, &state.queue);
    let active_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let active_id = active_track.map(|t| t.id);
    let uses_fade = queue_uses_bottom_fade(theme);
    let screen = ui.ctx().screen_rect();
    let avail_rect = ui.available_rect_before_wrap();
    let cutoff_y = if uses_fade {
        let bar_cap = queue_effective_cutoff_y(screen, avail_rect, theme);
        Some(bar_cap.map_or(avail_rect.bottom(), |b| avail_rect.bottom().min(b)))
    } else {
        None
    };
    let clip_bounds = Rect::from_min_max(
        avail_rect.min,
        pos2(avail_rect.right(), cutoff_y.unwrap_or(avail_rect.bottom())),
    );

    let _ = show_vertical_scroll(ui, "now_playing_related_scroll", false, |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(clip_bounds));
            Frame::NONE
                .inner_margin(Margin {
                    left: 0,
                    right: 14,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(theme.tr("Có thể bạn cũng thích", "You might also like"))
                            .font(theme.display(16.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(8.0);

                    if related_loading && related_tracks.is_empty() {
                        render_skeleton_track_rows(ui, theme, 5);
                    } else if related_tracks.is_empty() {
                        Frame::new()
                            .fill(unorm_ink(theme.is_light, 0.04))
                            .corner_radius(CornerRadius::same(theme.classic.queue_look.radius))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.label(
                                    RichText::new(if active_track.is_some() {
                                        theme.tr(
                                            "Chưa tìm thấy bài hát liên quan.",
                                            "No related tracks found.",
                                        )
                                    } else {
                                        theme.tr(
                                            "Phát một bài hát để xem gợi ý liên quan.",
                                            "Play a track to see related suggestions.",
                                        )
                                    })
                                    .font(theme.body_font(13.0))
                                    .color(theme.on_surface_variant),
                                );
                            });
                    } else {
                        render_np_track_list_rows(
                            ui,
                            theme,
                            related_tracks,
                            "np_related_row",
                            active_id,
                            state.is_playing,
                            liked_ids,
                            artwork,
                            cutoff_y,
                            actions,
                        );
                    }

                    if !artist_tracks.is_empty() {
                        if let Some(active) = active_track {
                            ui.add_space(16.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    theme.tr("Thêm từ", "More from"),
                                    active.artist
                                ))
                                .font(theme.display(16.0))
                                .color(theme.on_surface),
                            );
                            ui.add_space(8.0);
                            render_np_track_list_rows(
                                ui,
                                theme,
                                artist_tracks,
                                "np_artist_row",
                                active_id,
                                state.is_playing,
                                liked_ids,
                                artwork,
                                cutoff_y,
                                actions,
                            );
                        }
                    }

                    if uses_fade {
                        ui.add_space(QUEUE_DISSOLVE_H + 12.0);
                    }
                });
        });
}

pub fn np_backdrop_rect(panel_rect: Rect, player_bar_h: f32) -> Rect {
    Rect::from_min_max(
        panel_rect.min,
        pos2(panel_rect.right(), panel_rect.bottom() + player_bar_h),
    )
}

pub fn now_playing_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
    let top_l = unorm_tint(accent, 102.0 / 255.0);
    let top_r = unorm_tint(accent, 46.0 / 255.0);
    let bot_l = unorm_tint(accent, 20.0 / 255.0);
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
    #[test]
    fn two_phase_sequential_alpha_has_zero_overlap_and_page_covers_at_one() {
        // Phase 1 (np_t < 0.5): Avatar fades out 1 -> 0; ctrl_alpha strictly 0.
        assert_eq!(np_avatar_alpha(0.0), 1.0);
        assert_eq!(np_ctrl_alpha(0.0), 0.0);
        assert!((np_avatar_alpha(0.25) - 0.5).abs() < 1e-5);
        assert_eq!(np_ctrl_alpha(0.25), 0.0);
        assert!(np_avatar_alpha(0.49) > 0.0);
        assert_eq!(np_ctrl_alpha(0.49), 0.0);

        // Midpoint (np_t == 0.5): neither visible.
        assert_eq!(np_avatar_alpha(0.5), 0.0);
        assert_eq!(np_ctrl_alpha(0.5), 0.0);

        // Phase 2 (np_t >= 0.5): ⋯ / ∨ fade in 0 -> 1; avatar_alpha strictly 0.
        assert_eq!(np_avatar_alpha(0.75), 0.0);
        assert!((np_ctrl_alpha(0.75) - 0.5).abs() < 1e-5);
        assert_eq!(np_avatar_alpha(1.0), 0.0);
        assert_eq!(np_ctrl_alpha(1.0), 1.0);

        for i in 0..=100 {
            let np_t = i as f32 / 100.0;
            let av = np_avatar_alpha(np_t);
            let ct = np_ctrl_alpha(np_t);
            assert!(
                !(av > 0.0 && ct > 0.0),
                "Avatar ({av}) and NP controls ({ct}) must never overlap at np_t={np_t}"
            );
        }

        assert!(!np_covers_page(0.999) && np_covers_page(1.0));
        assert_eq!(NOW_PLAYING_CROSSFADE_SECS, 1.5);
    }

    use bong::models::{CrossfadeStyle, RepeatMode, Track};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, YTM_IDLE_ACCENT};
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn related_excludes_tracks_already_in_upcoming_queue() {
        let mk = |id: u64| Track {
            id,
            title: String::new(),
            artist: String::new(),
            duration_ms: 0,
            artwork_url: None,
            waveform_url: None,
            permalink_url: String::new(),
            transcodings: Vec::new(),
        };
        let out = dedup_related(&[mk(1), mk(2), mk(3)], &[mk(2), mk(9)]);
        assert_eq!(out.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 3]);
    }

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
            queue: Vec::new().into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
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

            let mut out = egui::FullOutput::default();
            for f in 0..2 {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))),
                        time: Some(f as f64 * 0.25),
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
                        let mut tab = NpTab::UpNext;
                        let _ = render_now_playing_sheet(
                            ctx,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            step,
                            &mut tab,
                            &[],
                            &[],
                            false,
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

            // None of the removed 3 circular 36px (radius 18px) buttons may be painted.
            let has_36px_circle_btn = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Circle(c) => (c.radius - 18.0).abs() < 0.2,
                _ => false,
            });
            assert!(
                !has_36px_circle_btn,
                "{preset:?} must not render the 3 circular action buttons under artist"
            );
            assert!(
                out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => t.galley.job.text == "Auto-Vibe",
                    _ => false,
                }),
                "{preset:?} fullscreen queue must render Auto-Vibe row"
            );
            assert!(
                !out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => {
                        t.galley.job.text == "Tiếp theo" || t.galley.job.text == "1"
                    }
                    _ => false,
                }),
                "{preset:?} fullscreen queue must omit 'Tiếp theo' heading and count badge"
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
            queue: Vec::new().into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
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
                        let mut tab = NpTab::Art;
                        let _ = render_now_playing_sheet(
                            ctx,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            step,
                            &mut tab,
                            &[],
                            &[],
                            false,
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
                egui::Shape::Mesh(m) if m.vertices.len() == 4 => {
                    let b = m.calc_bounds();
                    let mc = b.center();
                    (mc.x - (art_center.x - 74.0)).abs() < 4.0
                        && (mc.y - art_center.y).abs() < 4.0
                        && b.width() >= 18.0
                }
                _ => false,
            });
            assert_eq!(
                has_side_transport, expect_controls,
                "{preset:?} cover_controls transport expectation"
            );
            let expected_pause_sz = theme.classic.cover_play_px * 0.49;
            let has_hollow_pause = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 => {
                    let b = m.calc_bounds();
                    let mc = b.center();
                    (mc.x - art_center.x).abs() < 2.0
                        && (mc.y - art_center.y).abs() < 2.0
                        && b.width() >= expected_pause_sz * 0.95
                        && b.height() >= expected_pause_sz * 0.95
                }
                _ => false,
            });
            assert!(
                has_hollow_pause,
                "{preset:?} cover hover must render SVG pause icon at ~{expected_pause_sz}px"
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

    #[test]
    fn np_tab_state_machine_and_collapsible_pill_work_across_all_5_presets() {
        assert_eq!(NpTab::default(), NpTab::UpNext);
        assert!(NpTab::UpNext.is_panel_open());
        assert!(NpTab::Related.is_panel_open());
        assert!(!NpTab::Art.is_panel_open());

        assert_eq!(NpTab::UpNext.toggle(NpTab::UpNext), NpTab::Art);
        assert_eq!(NpTab::Art.toggle(NpTab::UpNext), NpTab::UpNext);
        assert_eq!(NpTab::UpNext.toggle(NpTab::Related), NpTab::Related);
        assert_eq!(NpTab::Related.toggle(NpTab::Related), NpTab::Art);
        assert_eq!(NpTab::Related.toggle(NpTab::UpNext), NpTab::UpNext);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 55,
                title: "Main Track".into(),
                artist: "Artist A".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/a/main".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let related = vec![Track {
            id: 56,
            title: "Related Gem".into(),
            artist: "Artist B".into(),
            duration_ms: 190_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/b/gem".into(),
            transcodings: Vec::new(),
        }];
        let artist_more = vec![Track {
            id: 57,
            title: "Artist Second Track".into(),
            artist: "Artist A".into(),
            duration_ms: 210_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/a/second".into(),
            transcodings: Vec::new(),
        }];
        let liked = HashSet::new();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));

        for preset in PresetId::ALL {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            // Light mode theme must still render Now Playing dark and keep white/high-contrast text.
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    theme_mode: crate::ui::classic::preset::ThemeMode::Light,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                true,
            );
            let mut trans = NowPlayingTransition::default();
            let mut np_bd = CoverBackdrop::new("np_pill_test");
            let mut win_actions = WindowActions::default();
            let mut tab = NpTab::Related;

            // At rest: pill shows ONLY `⋯` (no "Tiếp theo" / "Liên quan" labels), while Related panel shows sections.
            let mut rest_out = egui::FullOutput::default();
            for f in 0..2 {
                rest_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(f as f64 * 0.1),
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
                            &mut tab,
                            &related,
                            &artist_more,
                            false,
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
            assert!(
                !rest_out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => {
                        t.galley.job.text == "Tiếp theo" || t.galley.job.text == "Liên quan"
                    }
                    _ => false,
                }),
                "{preset:?} pill must stay collapsed at rest"
            );
            assert!(rest_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text == "Có thể bạn cũng thích",
                _ => false,
            }));
            assert!(rest_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text == "Thêm từ Artist A",
                _ => false,
            }));
            assert!(rest_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text == "Related Gem",
                _ => false,
            }));

            // Hover on `⋯`: in the window-controls notch, or left of the classic buttons.
            let near_trigger = if theme.classic_titlebar {
                pos2(
                    screen.right() - titlebar_right_gap(screen, theme.classic_titlebar) - 15.0,
                    18.0,
                )
            } else {
                pos2(notch_items_right(screen) - 15.0, notch_items_center_y(screen))
            };
            let mut hov_out = egui::FullOutput::default();
            for f in 2..6 {
                hov_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(f as f64 * 0.12),
                        events: vec![egui::Event::PointerMoved(near_trigger)],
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
                            &mut tab,
                            &related,
                            &artist_more,
                            false,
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
            let x_of = |label: &str| {
                hov_out.shapes.iter().find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos.x),
                    _ => None,
                })
            };
            let up_x = x_of("Tiếp theo").expect("{preset:?}: 'Tiếp theo' missing");
            let rel_x = x_of("Liên quan").expect("{preset:?}: 'Liên quan' missing");
            assert!(
                up_x < rel_x,
                "{preset:?}: expected 'Tiếp theo' ({up_x}) left of 'Liên quan' ({rel_x})"
            );
        }
    }

    #[test]
    fn now_playing_queue_rows_have_6px_gap_borderless_hover_and_4px_bar() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mk = |id: u64, title: &str| Track {
            id,
            title: title.into(),
            artist: "Artist".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/{id}"),
            transcodings: Vec::new(),
        };
        let q0 = mk(1, "NP Queue 0");
        let q1 = mk(2, "NP Queue 1");
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 5_000,
            duration_ms: 180_000,
            active_track: Some(q0.clone()),
            loading_track: None,
            queue: vec![q0, q1].into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let liked = HashSet::new();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let mut trans = NowPlayingTransition::default();
        let mut np_bd = CoverBackdrop::new("np_row_test");
        let mut win_actions = WindowActions::default();
        let mut tab = NpTab::UpNext;

        let mut settle_out = egui::FullOutput::default();
        for f in 0..2 {
            settle_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.25),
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
                        &mut tab,
                        &[],
                        &[],
                        false,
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
        let pos_of = |out: &egui::FullOutput, label: &str| -> egui::Pos2 {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label && t.pos.x > 600.0 => {
                        Some(t.pos)
                    }
                    _ => None,
                })
                .expect(label)
        };
        let p0 = pos_of(&settle_out, "NP Queue 0");
        let p1 = pos_of(&settle_out, "NP Queue 1");
        assert!(
            ((p1.y - p0.y) - (64.0 + 6.0)).abs() < 0.5,
            "Now Playing queue rows must have 6px vertical gap (stride 70), got {}",
            p1.y - p0.y
        );

        let mut hov_out = egui::FullOutput::default();
        for f in 2..5 {
            hov_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.25),
                    events: vec![egui::Event::PointerMoved(p1)],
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
                        &mut tab,
                        &[],
                        &[],
                        false,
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
        assert!(
            !hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => r.stroke != Stroke::NONE && r.rect.height() >= 50.0,
                _ => false,
            }),
            "hovered Now Playing queue row must have zero border stroke"
        );
        assert!(
            hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    (r.rect.width() - 4.0).abs() < 0.1
                        && (r.rect.height() - 64.0).abs() < 0.5
                        && r.fill == Color32::WHITE
                }
                _ => false,
            }),
            "active Now Playing queue row must keep 4px white left bar"
        );
    }

    #[test]
    fn np_search_header_stays_strictly_below_now_playing_sheet_in_layer_order() {
        use crate::ui::classic::chrome::{
            render_floating_search_header, render_nav_rail, render_window_controls,
        };
        use crate::ui::classic::player_bar::{compute_floating_bar_rect, render_player_bar};
        use crate::ui::state::{MascotSlots, NavDestination, SearchBarState, SeekLatchState};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let liked = HashSet::new();
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let mut rail_expanded = false;
        let mut nav = NavDestination::Home;
        let mut mascot = MascotSlots::default();
        let mut search = SearchBarState::default();
        let mut win_actions = WindowActions::default();
        let mut seek_latch = SeekLatchState::default();
        let mut tab = NpTab::UpNext;
        let trans = NowPlayingTransition::default();
        let mut np_bd = CoverBackdrop::new("np_zorder_test");

        let mut run_frame = |time: f64, slide_t: f32, click_search: bool| {
            let events = if click_search {
                vec![
                    egui::Event::PointerMoved(pos2(640.0, 34.0)),
                    egui::Event::PointerButton {
                        pos: pos2(640.0, 34.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: pos2(640.0, 34.0),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ]
            } else {
                Vec::new()
            };
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let bar_rect = compute_floating_bar_rect(screen, &theme.classic);
                    egui::Area::new(Id::new("bong_player_bar_layer"))
                        .order(Order::Foreground)
                        .fixed_pos(bar_rect.min)
                        .default_size(bar_rect.size())
                        .constrain(false)
                        .fade_in(false)
                        .show(ctx, |ui| {
                            let _ = render_player_bar(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                false,
                                slide_t > 0.0,
                                64.0,
                                &mut mascot,
                                &mut seek_latch,
                            );
                        });
                    let mut central_rect = screen;
                    if !np_covers_page(slide_t) {
                        let _ = render_nav_rail(
                            ctx,
                            &theme,
                            64.0,
                            &mut rail_expanded,
                            &mut nav,
                            &mut mascot,
                            &mut win_actions,
                        );
                        egui::CentralPanel::default().show(ctx, |ui| {
                            central_rect = ui.max_rect();
                        });
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            central_rect,
                            &mut search,
                            false,
                            0.0,
                            &mut win_actions,
                        );
                    }
                    let step = NowPlayingStep {
                        slide_t,
                        sheet_visible: slide_t > 0.0,
                        slide_animating: slide_t > 0.0 && slide_t < 1.0,
                        accent: YTM_IDLE_ACCENT,
                        accent_blend: 1.0,
                        accent_animating: false,
                        avatar_alpha: np_avatar_alpha(slide_t),
                        ctrl_alpha: np_ctrl_alpha(slide_t),
                    };
                    let _ = render_now_playing_sheet(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        &mut tab,
                        &[],
                        &[],
                        false,
                        false,
                        72.0,
                        &trans,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                    );
                    render_window_controls(ctx, &theme, false, step.avatar_alpha, &mut win_actions);
                },
            )
        };

        // 1) Click search bar while NP is closed (triggers move_to_top on search header Area),
        // 2) open NP mid-slide, 3) settle at 1.0 (culls search header), 4) re-open search on close (0.75).
        let _ = run_frame(0.0, 0.0, true);
        let _ = run_frame(0.1, 0.65, false);
        let _ = run_frame(0.2, 1.0, false);
        let _ = run_frame(0.3, 0.75, false);

        let order: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
        let bg_id = egui::LayerId::background();
        let search_id = egui::LayerId::new(Order::Background, Id::new("bong_floating_search_header"));
        let np_id = egui::LayerId::new(Order::Middle, Id::new("bong_now_playing_overlay"));
        let bar_id = egui::LayerId::new(Order::Foreground, Id::new("bong_player_bar_layer"));
        let notch_id = egui::LayerId::new(Order::Foreground, Id::new(NOTCH_AREA_ID));
        let start_notch_id = egui::LayerId::new(Order::Foreground, Id::new("bong_np_start_notch"));

        let idx = |id: egui::LayerId| {
            order
                .iter()
                .position(|l| *l == id)
                .unwrap_or_else(|| panic!("missing layer {id:?} in {order:?}"))
        };
        assert!(idx(bg_id) < idx(search_id), "search header must sit above main page/sidebar");
        assert!(
            idx(search_id) < idx(np_id),
            "search header ({:?}) must stay strictly below Now Playing sheet ({:?})",
            idx(search_id),
            idx(np_id)
        );
        assert!(idx(np_id) < idx(bar_id), "Now Playing must sit below Player Bar");
        assert!(idx(bar_id) < idx(notch_id), "Player Bar <= Window Controls notch");
        assert!(idx(bar_id) < idx(start_notch_id), "Player Bar <= NP collapse pill");
    }

    #[test]
    fn np_notch_width_locked_and_two_phase_controls_never_overlap_across_transition() {
        use crate::ui::classic::chrome::{
            notch_action_slot_rect, render_window_controls,
        };

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let liked = HashSet::new();
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let slot_center = notch_action_slot_rect(screen).center();
        let mut tab = NpTab::UpNext;
        let trans = NowPlayingTransition::default();
        let mut np_bd = CoverBackdrop::new("np_notch_phase_test");
        let mut win_actions = WindowActions::default();

        let mut render_at = |t_idx: usize, slide_t: f32| -> egui::FullOutput {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t_idx as f64 * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    let step = NowPlayingStep {
                        slide_t,
                        sheet_visible: slide_t > 0.0,
                        slide_animating: slide_t > 0.0 && slide_t < 1.0,
                        accent: YTM_IDLE_ACCENT,
                        accent_blend: 1.0,
                        accent_animating: false,
                        avatar_alpha: np_avatar_alpha(slide_t),
                        ctrl_alpha: np_ctrl_alpha(slide_t),
                    };
                    let _ = render_now_playing_sheet(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        &mut tab,
                        &[],
                        &[],
                        false,
                        false,
                        72.0,
                        &trans,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                    );
                    render_window_controls(ctx, &theme, false, step.avatar_alpha, &mut win_actions);
                },
            )
        };

        // Warm up one frame so egui's initial Area sizing pass completes before inspecting shapes.
        let _ = render_at(0, 0.0);

        let mut expected_notch_w: Option<f32> = None;
        for (i, &slide_t) in [0.0_f32, 0.25, 0.49, 0.5, 0.75, 1.0].iter().enumerate() {
            let out = render_at(i + 1, slide_t);
            let notch_rect = ctx
                .memory(|m| m.area_rect(Id::new(NOTCH_AREA_ID)))
                .expect("notch area rect");
            if let Some(w) = expected_notch_w {
                assert!(
                    (notch_rect.width() - w).abs() < 0.01,
                    "notch width shifted at np_t={slide_t}: got {}, expected {w}",
                    notch_rect.width()
                );
            } else {
                expected_notch_w = Some(notch_rect.width());
            }

            let has_avatar_disc = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Circle(c) => {
                    (c.radius - 12.0).abs() < 0.1 && c.center.distance(slot_center) < 0.1
                }
                _ => false,
            });
            let has_collapse_chev = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.pos.x < 40.0 && t.pos.y < 32.0,
                egui::Shape::Mesh(m) => m
                    .vertices
                    .iter()
                    .all(|v| v.pos.x < 40.0 && v.pos.y < 32.0),
                _ => false,
            });
            let slot_rect = notch_action_slot_rect(screen);
            let has_more_icon = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => {
                    let center = t.pos + t.galley.size() * 0.5;
                    center.distance(slot_center) < 1.5
                }
                egui::Shape::Mesh(m) => {
                    m.vertices.iter().all(|v| slot_rect.expand(4.0).contains(v.pos))
                }
                _ => false,
            });

            if slide_t < 0.5 {
                assert!(has_avatar_disc, "Phase 1 (np_t={slide_t}) must draw Avatar at slot_center");
                assert!(!has_collapse_chev, "Phase 1 (np_t={slide_t}) must NOT draw top-left ∨");
                assert!(!has_more_icon, "Phase 1 (np_t={slide_t}) must NOT draw ⋯");
            } else if (slide_t - 0.5).abs() < 1e-6 {
                assert!(!has_avatar_disc, "midpoint 0.5 must NOT draw Avatar");
                assert!(!has_collapse_chev, "midpoint 0.5 must NOT draw top-left ∨");
                assert!(!has_more_icon, "midpoint 0.5 must NOT draw ⋯");
            } else {
                assert!(!has_avatar_disc, "Phase 2 (np_t={slide_t}) must NOT draw Avatar");
                assert!(has_collapse_chev, "Phase 2 (np_t={slide_t}) must draw top-left ∨");
                assert!(has_more_icon, "Phase 2 (np_t={slide_t}) must draw ⋯ at exact slot_center");
            }
        }
    }

    #[test]
    fn step_np_notch_extras_targets_enforces_two_stage_order() {
        // Blocked while Now Playing is not covering the page.
        assert_eq!(step_np_notch_extras_targets(false, true, 0.0, 1.0), (false, false));
        assert_eq!(step_np_notch_extras_targets(false, false, 1.0, 1.0), (false, false));

        // Opening: Stage 1 expands first; chips stay hidden until cur_t >= 1.0.
        assert_eq!(step_np_notch_extras_targets(true, true, 0.0, 0.0), (true, false));
        assert_eq!(step_np_notch_extras_targets(true, true, 0.0, 0.99), (true, false));
        assert_eq!(step_np_notch_extras_targets(true, true, 0.0, 1.0), (true, true));

        // Closing: chips fade out first while width stays expanded (prev_shown > 0.0).
        assert_eq!(step_np_notch_extras_targets(true, false, 0.5, 1.0), (true, false));
        // Once chips finish fading out (prev_shown == 0.0), Stage 1 collapses.
        assert_eq!(step_np_notch_extras_targets(true, false, 0.0, 1.0), (false, false));
    }

    #[test]
    fn np_notch_extras_two_stage_animation_and_locked_width_when_transitioning() {
        use crate::ui::classic::chrome::notch_action_slot_rect;

        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let trigger_center = notch_action_slot_rect(screen).center();
        let away_pos = pos2(120.0, 400.0);

        let mut tab = NpTab::UpNext;
        let mut win_actions = WindowActions::default();

        let mut last_pointer: Option<egui::Pos2> = None;
        let mut step_pill = |time: f64, pointer: egui::Pos2, slide_t: f32| -> (egui::FullOutput, f32, bool, f32) {
            let mut drag_limit = 0.0_f32;
            let mut anim = false;
            let mut items_w = 0.0_f32;
            let events = if last_pointer == Some(pointer) {
                Vec::new()
            } else {
                last_pointer = Some(pointer);
                vec![egui::Event::PointerMoved(pointer)]
            };
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let (dl, a) = render_np_top_right_pill(
                                ui,
                                &theme,
                                screen,
                                screen,
                                0.0,
                                &mut tab,
                                false,
                                slide_t,
                                1.0,
                                &mut win_actions,
                            );
                            drag_limit = dl;
                            anim = a;
                        });
                    items_w = ctx
                        .data(|d| d.get_temp::<f32>(Id::new("bong_notch_items_w")))
                        .unwrap_or(0.0);
                    crate::ui::classic::chrome::render_window_controls(
                        ctx,
                        &theme,
                        false,
                        0.0,
                        &mut win_actions,
                    );
                },
            );
            (out, drag_limit, anim, items_w)
        };

        let has_up_next_label = |out: &egui::FullOutput| -> bool {
            out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text == "Tiếp theo",
                _ => false,
            })
        };

        // 0. Settled closed (after egui initial layout warmup) -> zero repaints.
        let _ = step_pill(0.0, away_pos, 1.0);
        let _ = step_pill(0.03, away_pos, 1.0);
        let (out0, rest_drag, anim0, items_w0) = step_pill(0.06, away_pos, 1.0);
        assert!(!anim0);
        assert_eq!(
            out0.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
        assert!((items_w0 - NOTCH_ACTION_SLOT_W).abs() < 0.01);

        // 1. Hover trigger -> Stage 1 (0.16s) opens width first while chips remain hidden.
        let (_, _, anim1, _) = step_pill(0.10, trigger_center, 1.0);
        assert!(anim1);
        let (out_mid_open, mid_open_drag, anim_mid_open, mid_open_w) =
            step_pill(0.18, trigger_center, 1.0);
        assert!(anim_mid_open);
        assert!(mid_open_w > NOTCH_ACTION_SLOT_W + 10.0);
        assert!(mid_open_drag < rest_drag);
        assert!(
            !has_up_next_label(&out_mid_open),
            "chips must NOT appear during Stage 1 width expansion"
        );

        // 2. Stage 1 reaches 1.0 (at +0.16s, stepped smoothly) -> Stage 2 (0.12s) fades chips in.
        let _ = step_pill(0.24, trigger_center, 1.0);
        let (_, full_open_drag, anim_s1_done, _) = step_pill(0.26, trigger_center, 1.0);
        assert!(anim_s1_done);
        let (out_mid_fade_in, _, anim_mid_fade_in, _) = step_pill(0.32, trigger_center, 1.0);
        assert!(anim_mid_fade_in);
        assert!(
            has_up_next_label(&out_mid_fade_in),
            "chips must fade in during Stage 2 after width reaches 1.0"
        );

        // 3. Settled open (>0.16s + 0.12s) -> anim == false and zero repaints once layout settles.
        let (_, _, anim_settled_open, _) = step_pill(0.42, trigger_center, 1.0);
        assert!(!anim_settled_open);
        let (out_settled_open, _, anim_settled_open2, _) = step_pill(0.45, trigger_center, 1.0);
        assert!(!anim_settled_open2);
        assert_eq!(
            out_settled_open.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // 4. Leave hover -> Stage 2 (0.12s) fades chips out while width stays locked open.
        let (_, _, anim_close_start, _) = step_pill(0.50, away_pos, 1.0);
        assert!(anim_close_start);
        let (out_mid_fade_out, mid_fade_out_drag, anim_mid_fade_out, _) =
            step_pill(0.56, away_pos, 1.0);
        assert!(anim_mid_fade_out);
        assert!(has_up_next_label(&out_mid_fade_out));
        assert!(
            (mid_fade_out_drag - full_open_drag).abs() < 0.01,
            "width must stay fully expanded while chips fade out"
        );

        // 5. Stage 2 reaches 0.0 (>0.12s) -> Stage 1 (0.16s) shrinks width back.
        let (out_s2_done, _, anim_s2_done, _) = step_pill(0.63, away_pos, 1.0);
        assert!(anim_s2_done, "must keep animating into Stage 1 shrink");
        assert!(!has_up_next_label(&out_s2_done));
        let (_, _, anim_s1_close_start, _) = step_pill(0.65, away_pos, 1.0);
        assert!(anim_s1_close_start);
        let (out_mid_shrink, mid_shrink_drag, anim_mid_shrink, _) =
            step_pill(0.72, away_pos, 1.0);
        assert!(anim_mid_shrink);
        assert!(!has_up_next_label(&out_mid_shrink));
        assert!(mid_shrink_drag > full_open_drag && mid_shrink_drag < rest_drag);

        // 6. Settled closed (>0.12s + 0.16s) -> anim == false and zero repaints once layout settles.
        let (_, _, anim_settled_closed, _) = step_pill(0.84, away_pos, 1.0);
        assert!(!anim_settled_closed);
        let (out_settled_closed, settled_drag, anim_settled_closed2, settled_w) =
            step_pill(0.87, away_pos, 1.0);
        assert!(!anim_settled_closed2);
        assert_eq!(
            out_settled_closed.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
        assert!((settled_drag - rest_drag).abs() < 0.01);
        assert!((settled_w - NOTCH_ACTION_SLOT_W).abs() < 0.01);

        // 7. When !np_covers_page(slide_t), width stays locked to NOTCH_ACTION_SLOT_W even on hover.
        let _ = step_pill(0.90, trigger_center, 0.90);
        let _ = step_pill(0.93, trigger_center, 0.90);
        let (out_trans, trans_drag, anim_trans, trans_w) =
            step_pill(0.96, trigger_center, 0.90);
        assert!(!anim_trans);
        assert!(!has_up_next_label(&out_trans));
        assert!((trans_drag - rest_drag).abs() < 0.01);
        assert!((trans_w - NOTCH_ACTION_SLOT_W).abs() < 0.01);
        assert_eq!(
            out_trans.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
    }

    #[test]
    fn np_tab_transition_curve_matches_ytm_rs_and_settles_to_zero_idle_repaints() {
        // Incoming curve: delayed until w=0.35, then ease_out + 18px upward slide.
        assert_eq!(np_tab_transition_frame(0.0, true), (0.0, 18.0));
        assert_eq!(np_tab_transition_frame(0.35, true), (0.0, 18.0));
        let (mid_in_vis, mid_in_rise) = np_tab_transition_frame(0.675, true);
        assert!((mid_in_vis - 0.875).abs() < 1e-4);
        assert!((mid_in_rise - 18.0 * 0.125).abs() < 1e-3);
        assert_eq!(np_tab_transition_frame(1.0, true), (1.0, 0.0));

        // Outgoing curve: fades cleanly over the first 55% (w=1.0 -> 0.45) with zero rise.
        assert_eq!(np_tab_transition_frame(1.0, false), (1.0, 0.0));
        let (mid_out_vis, mid_out_rise) = np_tab_transition_frame(0.725, false);
        assert!((mid_out_vis - 0.5).abs() < 1e-4);
        assert_eq!(mid_out_rise, 0.0);
        assert_eq!(np_tab_transition_frame(0.45, false), (0.0, 0.0));
        assert_eq!(np_tab_transition_frame(0.0, false), (0.0, 0.0));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let track = Track {
            id: 77,
            title: "NP Tab Track".into(),
            artist: "Artist X".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/x/77".into(),
            transcodings: Vec::new(),
        };
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(track.clone()),
            loading_track: None,
            queue: vec![track].into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let related = vec![Track {
            id: 78,
            title: "Related Song".into(),
            artist: "Artist Y".into(),
            duration_ms: 200_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/y/78".into(),
            transcodings: Vec::new(),
        }];
        let liked = HashSet::new();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let mut trans = NowPlayingTransition::default();
        let mut np_bd = CoverBackdrop::new("np_tab_anim_test");
        let mut win_actions = WindowActions::default();
        let mut tab = NpTab::UpNext;

        let mut step_at = |t: f64, tab: &mut NpTab| {
            let mut anim = false;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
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
                    let (_, _, extra_anim) = render_now_playing_sheet(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        tab,
                        &related,
                        &[],
                        false,
                        false,
                        72.0,
                        &trans,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                    );
                    anim = step.slide_animating || step.accent_animating || extra_anim;
                },
            );
            (out, anim)
        };

        let y_of = |out: &egui::FullOutput, label: &str| -> Option<f32> {
            out.shapes.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == label && t.pos.x > 500.0 => {
                    Some(t.pos.y)
                }
                _ => None,
            })
        };

        // Settle initial Now Playing open + accent crossfade (1.5s) on UpNext.
        let _ = step_at(0.0, &mut tab);
        let _ = step_at(1.60, &mut tab);
        let (out_idle, anim_idle) = step_at(1.65, &mut tab);
        assert!(!anim_idle);
        assert_eq!(
            out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
        let settled_up_y = y_of(&out_idle, "NP Tab Track").expect("UpNext track row");

        // Switch UpNext -> Related: mid-transition (t + 0.25s) shows Related rising upward.
        tab = NpTab::Related;
        let (_, anim_sw) = step_at(1.80, &mut tab);
        assert!(anim_sw);
        let (out_mid_rel, anim_mid_rel) = step_at(2.05, &mut tab);
        assert!(anim_mid_rel);
        let mid_rel_y = y_of(&out_mid_rel, "Có thể bạn cũng thích").expect("Related heading mid");

        // Settle Related after 0.45s -> rise reaches 0 and repaints halt immediately.
        let (out_done_rel, anim_done_rel) = step_at(2.30, &mut tab);
        assert!(!anim_done_rel);
        let settled_rel_y =
            y_of(&out_done_rel, "Có thể bạn cũng thích").expect("Related heading settled");
        assert!(
            mid_rel_y > settled_rel_y + 0.5,
            "Related must slide upward during fade-in ({mid_rel_y} > {settled_rel_y})"
        );
        let (out_idle_rel, anim_idle_rel) = step_at(2.35, &mut tab);
        assert!(!anim_idle_rel);
        assert_eq!(
            out_idle_rel.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Switch Related -> UpNext: UpNext rises upward while Related fades out, then settles idle.
        tab = NpTab::UpNext;
        let (_, anim_back) = step_at(2.50, &mut tab);
        assert!(anim_back);
        let (out_mid_up, anim_mid_up) = step_at(2.75, &mut tab);
        assert!(anim_mid_up);
        let mid_up_y = y_of(&out_mid_up, "NP Tab Track").expect("UpNext track mid");
        assert!(
            mid_up_y > settled_up_y + 0.5,
            "UpNext must slide upward during fade-in ({mid_up_y} > {settled_up_y})"
        );
        let (_, anim_done_up) = step_at(3.00, &mut tab);
        assert!(!anim_done_up);
        let (out_idle_up, anim_idle_up) = step_at(3.05, &mut tab);
        assert!(!anim_idle_up);
        assert_eq!(
            out_idle_up.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Close to Art (none), settle, then open Related from none -> animates smoothly and halts.
        tab = NpTab::Art;
        let _ = step_at(3.15, &mut tab);
        let _ = step_at(3.80, &mut tab);
        let (out_art_idle, anim_art_idle) = step_at(3.85, &mut tab);
        assert!(!anim_art_idle);
        assert_eq!(
            out_art_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        tab = NpTab::Related;
        let _ = step_at(3.90, &mut tab);
        let (out_from_none_mid, anim_from_none_mid) = step_at(4.15, &mut tab);
        assert!(anim_from_none_mid);
        let mid_from_none_y = y_of(&out_from_none_mid, "Có thể bạn cũng thích")
            .expect("Related heading opening from Art");
        assert!(
            mid_from_none_y > settled_rel_y + 0.5,
            "Opening Related from Art must slide upward ({mid_from_none_y} > {settled_rel_y})"
        );
        let (_, anim_from_none_done) = step_at(4.55, &mut tab);
        assert!(!anim_from_none_done);
        let (out_from_none_idle, anim_from_none_idle) = step_at(4.60, &mut tab);
        assert!(!anim_from_none_idle);
        assert_eq!(
            out_from_none_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
    }

    #[test]
    fn narrow_and_medium_now_playing_layouts_keep_queue_and_related_visible() {
        let wide = compute_now_playing_responsive_layout(1280.0, 720.0);
        assert_eq!(wide.mode, NowPlayingLayoutMode::Wide);
        assert_eq!(wide.art_max_side, 440.0);

        let med = compute_now_playing_responsive_layout(760.0, 620.0);
        assert_eq!(med.mode, NowPlayingLayoutMode::Medium);
        assert!((170.0..=230.0).contains(&med.art_max_side));
        assert!(med.right_w >= 260.0);

        let narrow = compute_now_playing_responsive_layout(500.0, 620.0);
        assert_eq!(narrow.mode, NowPlayingLayoutMode::Narrow);
        assert!(narrow.compact_header_h > 0.0);
        assert!(narrow.list_h >= 120.0);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mk_track = |id: u64, title: &str| Track {
            id,
            title: title.to_owned(),
            artist: "Bông Artist".to_owned(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: Vec::new(),
        };
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 10_000,
            duration_ms: 180_000,
            active_track: Some(mk_track(1, "Active Track")),
            loading_track: None,
            queue: vec![
                mk_track(1, "Active Track"),
                mk_track(2, "Next Queue Track"),
            ]
            .into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let liked = HashSet::new();
        let cfg = AppearanceConfig {
            preset: PresetId::BetterYtm,
            ..AppearanceConfig::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);

        let has_text = |out: &egui::FullOutput, needle: &str| -> bool {
            out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text.contains(needle),
                _ => false,
            })
        };

        for width in [760.0_f32, 500.0_f32] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            theme.apply(&ctx);
            let mut np_tab = NpTab::UpNext;
            let mut transition = NowPlayingTransition::default();
            let mut np_bd = CoverBackdrop::new("np_narrow_test");
            let mut win_actions = WindowActions::default();

            let mut out = egui::FullOutput::default();
            for i in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 680.0))),
                    time: Some(i as f64 * 0.35),
                    ..Default::default()
                };
                out = ctx.run(raw, |ctx| {
                    let step = step_now_playing_state(
                        ctx,
                        &theme,
                        &state,
                        None,
                        YTM_IDLE_ACCENT,
                        true,
                        &mut transition,
                    );
                    let _ = render_now_playing_sheet_ex(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        &mut np_tab,
                        &[],
                        &[],
                        false,
                        false,
                        72.0,
                        &transition,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                        0.0,
                    );
                });
            }
            assert!(
                has_text(&out, "Next Queue Track"),
                "Up Next list must remain visible at width={width}"
            );

            // Also verify NpTab::Related stays visible at Medium and Narrow widths.
            np_tab = NpTab::Related;
            let related = vec![mk_track(10, "Related Vibe Track")];
            for i in 3..6 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 680.0))),
                    time: Some(i as f64 * 0.35),
                    ..Default::default()
                };
                out = ctx.run(raw, |ctx| {
                    let step = step_now_playing_state(
                        ctx,
                        &theme,
                        &state,
                        None,
                        YTM_IDLE_ACCENT,
                        true,
                        &mut transition,
                    );
                    let _ = render_now_playing_sheet_ex(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        step,
                        &mut np_tab,
                        &related,
                        &[],
                        false,
                        false,
                        72.0,
                        &transition,
                        &mut np_bd,
                        &mut win_actions,
                        0.0,
                        0.0,
                    );
                });
            }
            assert!(
                has_text(&out, "Related Vibe Track"),
                "Related list must remain visible at width={width}"
            );
        }
    }

    #[test]
    fn now_playing_up_next_hover_remove_button_appears_only_on_non_playing_rows_and_aligns_queue() {
        use bong::audio::AudioEngine;
        use bong::db::Db;
        use bong::models::{StreamProtocol, Transcoding};
        use bong::sc_api::ScClient;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("db");
        let sc = ScClient::new(db.clone()).expect("sc");
        let engine = AudioEngine::new(sc, db, rt.handle().clone());
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let mk_playable = |id: u64, title: &str| Track {
            id,
            title: title.to_owned(),
            artist: "Bông".to_owned(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: vec![Transcoding {
                url: format!("https://api-v2.soundcloud.com/media/{id}"),
                protocol: StreamProtocol::Progressive,
                mime_type: "audio/mpeg".into(),
                quality: "sq".into(),
                preset: None,
                snipped: false,
            }],
        };

        let tracks = vec![
            mk_playable(1, "Playing Track 0"),
            mk_playable(2, "Queued Track 1"),
            mk_playable(3, "Queued Track 2"),
        ];
        engine.set_queue_and_play(tracks, 0);
        let state = engine.snapshot();
        let liked = HashSet::new();
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..AppearanceConfig::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);

        let row_h = theme.classic.row_look.height;
        let panel_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 520.0));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(440.0, 540.0));

        // 1. Hover playing row 0: must NOT show a remove button (no error_container hover circle).
        let row0_hover = pos2(200.0, 44.0 + row_h * 0.5);
        let mut actions0 = ViewsActions::default();
        let out0 = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(row0_hover)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                            render_up_next_panel(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                420.0,
                                520.0,
                                None,
                                &mut actions0,
                            );
                        });
                    });
            },
        );
        assert!(actions0.remove_queue_index.is_none());
        let row0_has_rm_btn = out0.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Circle(c) => (c.radius - 14.0).abs() < 0.5 && c.fill == theme.error_container,
            _ => false,
        });
        assert!(!row0_has_rm_btn, "playing row 0 must not expose remove button");

        // 2. Hover non-playing row 1, then click its remove button (between Heart & More).
        // Row 1 right_to_left slot: right = 420 - 14(panel_margin) - 12(pad_x) = 394;
        // More is 28px wide (center 380), 3px gap, Remove is 28px wide (center 349).
        let row1_title_y = out0
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Queued Track 1" => Some(t.pos.y),
                _ => None,
            })
            .expect("Queued Track 1 label");
        let rm_pos = pos2(349.0, row1_title_y + 18.0);
        let mut rm_center_found = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.5),
                events: vec![egui::Event::PointerMoved(rm_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                            render_up_next_panel(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                420.0,
                                520.0,
                                None,
                                &mut ViewsActions::default(),
                            );
                        });
                    });
            },
        );
        let out_hover = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.6),
                events: vec![egui::Event::PointerMoved(rm_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                            render_up_next_panel(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                420.0,
                                520.0,
                                None,
                                &mut ViewsActions::default(),
                            );
                        });
                    });
            },
        );
        for cs in &out_hover.shapes {
            if let egui::Shape::Circle(c) = &cs.shape {
                if (c.radius - 14.0).abs() < 0.5 && c.fill == theme.error_container {
                    rm_center_found = Some(c.center);
                }
            }
        }
        let click_pos = rm_center_found.unwrap_or(rm_pos);
        assert!(
            rm_center_found.is_some(),
            "hovering non-playing row remove button must highlight error_container circle"
        );

        let mut actions1 = ViewsActions::default();
        for (t, pressed) in [(0.7, true), (0.75, false)] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                                render_up_next_panel(
                                    ui,
                                    &theme,
                                    &state,
                                    &liked,
                                    &mut artwork,
                                    420.0,
                                    520.0,
                                    None,
                                    &mut actions1,
                                );
                            });
                        });
                },
            );
        }
        assert_eq!(actions1.remove_queue_index, Some(1));

        // 3. Apply removal to AudioEngine: queue shrinks cleanly and active track stays uninterrupted.
        engine.remove_from_queue(1);
        let after = engine.snapshot();
        assert_eq!(after.queue.len(), 2);
        assert_eq!(after.queue[0].id, 1);
        assert_eq!(after.queue[1].id, 3);
        assert_eq!(after.queue_index, Some(0));
        assert_eq!(after.active_track.as_ref().map(|t| t.id), Some(1));
    }
}
