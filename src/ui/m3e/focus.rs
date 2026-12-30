//! Material 3 Expressive (M3E) Focus View & shared Up Next queue body (Wave UI-2a / UI-2b).
//!
//! - Focus controls (`v` collapse, background selection, draggable titlebar)
//! - Main Split Stage (Left: centered artwork + title/artist, Right: Autoplay similar + Up Next)
//! - Uses the shared persistent bottom player bar rendered by `shell.rs`
//! - Strictly D3D11 UNORM-safe (`unorm_*`), zero blur, zero-idle settle (`needs_repaint == false`).

use std::collections::HashSet;
use std::sync::Arc;

use bong::config::{AppLanguage, M3eConfig, M3eMotionPreset, PlayerSurfaceBgMode};
use bong::models::Track;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect,
    Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

#[cfg(test)]
use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::now_playing::compute_now_playing_stage_layout;
use crate::ui::classic::preset::ClassicPreset;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    ExpressiveSwitchState, NavIndicatorSpring, concentric_corner_radius, concentric_radius,
    m3e_expressive_switch_alpha, m3e_skeleton_rect_alpha, m3e_state_layer_alpha,
};
use crate::ui::m3e::layers::M3eLayer;
use crate::ui::m3e::motion::{FAST_SPATIAL, PANEL_SLIDE, SHEET_SLIDE, Spring1D, SpringSpec};
use crate::ui::m3e::queue_list::{
    QUEUE_ROW_GAP, QUEUE_ROW_H, QueueScrollFade, paint_queue_track_row, queue_row_responses,
    queue_row_rounding, queue_scroll_area,
};
use crate::ui::m3e::shapes;
use crate::ui::row_drag::{self, Rows};
use crate::ui::state::ViewsActions;
use crate::ui::window_frame::handle_drag_response;

use super::action_island;
use super::shell::{
    CachedGalley, CountedLabel, TOP_BAR_H, card_corner_radius, font_body, font_display, font_medium,
    font_semibold, render_m3e_track_context_menu,
};

pub const FOCUS_BOTTOM_BAR_H: f32 = 84.0;
const FOCUS_SUBHEADER_H: f32 = 32.0;
const FOCUS_SUBHEADER_GAP: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusPanelTab {
    #[default]
    UpNext,
    Related,
}

pub struct FocusViewState {
    auto_vibe_switch: ExpressiveSwitchState,
    art_hover_spring: Spring1D,
    pub disc_motion: shapes::ExpressiveDiscMotion,
    pub up_next_spring: Spring1D,
    pub up_next_open: bool,
    pub panel_tab: FocusPanelTab,
    panel_tab_indicator: NavIndicatorSpring,
    panel_tab_t: Spring1D,
    related_rows: FocusRelatedRows,
    up_next_label: CountedLabel,
    related_label: CountedLabel,
    pub bg_popover_open: bool,
    bg_popover_config: Option<M3eConfig>,
    bg_label: CachedGalley<(AppLanguage, PlayerSurfaceBgMode, egui::FontId)>,
    backdrop_cache: super::backdrop_cache::M3eBackdropCache,
}

fn focus_tab_body(
    tab: FocusPanelTab,
    active_tab: FocusPanelTab,
    tab_t: f32,
    bounds: Rect,
) -> (Rect, f32) {
    let opacity = match tab {
        FocusPanelTab::UpNext => 1.0 - 2.0 * tab_t,
        FocusPanelTab::Related => 2.0 * tab_t - 1.0,
    };
    let opacity = opacity.clamp(0.0, 1.0);
    let offset = if tab == active_tab { 10.0 } else { -6.0 };
    (bounds.translate(vec2(0.0, offset * (1.0 - opacity))), opacity)
}

fn focus_subheader(ui: &mut Ui) -> Rect {
    let item_spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOCUS_SUBHEADER_H), Sense::empty());
    ui.spacing_mut().item_spacing.y = item_spacing;
    ui.add_space(FOCUS_SUBHEADER_GAP);
    rect
}

fn focus_tab_content(ui: &mut Ui, offset_y: f32) -> Ui {
    let viewport = ui.available_rect_before_wrap();
    let mut content = ui.new_child(
        UiBuilder::new()
            .id_salt("focus_tab_content")
            .max_rect(viewport.translate(vec2(0.0, offset_y))),
    );
    content.set_clip_rect(viewport.intersect(ui.clip_rect()));
    content
}

#[inline]
pub(super) fn focus_backdrop_zoom(open_progress: f32) -> f32 {
    (1.0 + 0.05 * open_progress.max(0.0)).clamp(1.0, 1.06)
}

impl Default for FocusViewState {
    fn default() -> Self {
        Self {
            auto_vibe_switch: ExpressiveSwitchState::default(),
            art_hover_spring: Spring1D::new(0.0, FAST_SPATIAL),
            disc_motion: shapes::ExpressiveDiscMotion::default(),
            up_next_spring: Spring1D::new(1.0, SHEET_SLIDE),
            up_next_open: true,
            panel_tab: FocusPanelTab::UpNext,
            panel_tab_indicator: NavIndicatorSpring::default(),
            panel_tab_t: Spring1D::new(0.0, PANEL_SLIDE),
            related_rows: FocusRelatedRows::default(),
            up_next_label: CountedLabel::default(),
            related_label: CountedLabel::default(),
            bg_popover_open: false,
            bg_popover_config: None,
            bg_label: CachedGalley::default(),
            backdrop_cache: super::backdrop_cache::M3eBackdropCache::default(),
        }
    }
}

/// Smooth monotonic opacity for the Focus right panel so closing fades cleanly to zero as `p -> 0`
/// without snapping out mid-spring.
#[inline]
pub(super) fn focus_panel_alpha(p: f32, open: bool) -> f32 {
    let p = p.clamp(0.0, 1.0);
    let t = if open {
        ((p - 0.12) / 0.88).clamp(0.0, 1.0)
    } else {
        ((p - 0.02) / 0.94).clamp(0.0, 1.0)
    };
    t * t * (3.0 - 2.0 * t)
}

fn tinted_panel_palette(p: &M3ePalette, alpha: f32) -> M3ePalette {
    let a = alpha.clamp(0.0, 1.0);
    if a >= 0.995 {
        return *p;
    }
    M3ePalette {
        surface_dim: unorm_tint(p.surface_dim, a),
        surface: unorm_tint(p.surface, a),
        surface_container_lowest: unorm_tint(p.surface_container_lowest, a),
        surface_container_low: unorm_tint(p.surface_container_low, a),
        surface_container: unorm_tint(p.surface_container, a),
        surface_container_high: unorm_tint(p.surface_container_high, a),
        surface_container_highest: unorm_tint(p.surface_container_highest, a),
        surface_bright: unorm_tint(p.surface_bright, a),
        primary: unorm_tint(p.primary, a),
        on_primary: unorm_tint(p.on_primary, a),
        primary_container: unorm_tint(p.primary_container, a),
        on_primary_container: unorm_tint(p.on_primary_container, a),
        secondary: unorm_tint(p.secondary, a),
        on_secondary: unorm_tint(p.on_secondary, a),
        secondary_container: unorm_tint(p.secondary_container, a),
        on_secondary_container: unorm_tint(p.on_secondary_container, a),
        tertiary: unorm_tint(p.tertiary, a),
        on_tertiary: unorm_tint(p.on_tertiary, a),
        tertiary_container: unorm_tint(p.tertiary_container, a),
        on_tertiary_container: unorm_tint(p.on_tertiary_container, a),
        error: unorm_tint(p.error, a),
        on_error: unorm_tint(p.on_error, a),
        error_container: unorm_tint(p.error_container, a),
        on_error_container: unorm_tint(p.on_error_container, a),
        on_surface: unorm_tint(p.on_surface, a),
        on_surface_variant: unorm_tint(p.on_surface_variant, a),
        outline: unorm_tint(p.outline, a),
        outline_variant: unorm_tint(p.outline_variant, a),
        inverse_surface: unorm_tint(p.inverse_surface, a),
        inverse_on_surface: unorm_tint(p.inverse_on_surface, a),
        inverse_primary: unorm_tint(p.inverse_primary, a),
        scrim: unorm_tint(p.scrim, a),
        ..*p
    }
}

impl FocusViewState {
    pub(super) fn set_up_next_open_snapped(&mut self, open: bool) {
        self.up_next_open = open;
        self.up_next_spring.snap(if open { 1.0 } else { 0.0 });
    }

    #[cfg(test)]
    pub fn panel_tab_spring_value(&self) -> f32 {
        self.panel_tab_t.value
    }
}

#[derive(Default)]
pub struct FocusViewOutput {
    pub close_requested: bool,
    pub needs_repaint: bool,
    pub drag_remove_queue: Option<(usize, u64)>,
    pub updated_m3e_config: Option<M3eConfig>,
}

/// Builds an elevated M3E tonal `BongTheme` for `row_drag::ghost` so drag previews match M3E
/// surfaces (`surface_container_highest`) instead of Classic's pitch-black dark menu fill.
pub(super) fn m3e_drag_theme(
    base: &BongTheme,
    palette: &M3ePalette,
    is_dark: bool,
) -> BongTheme {
    let mut t = *base;
    t.is_light = !is_dark;
    t.surface = palette.surface;
    t.surface_container_low = palette.surface_container_low;
    t.surface_container = palette.surface_container;
    t.surface_container_high = palette.surface_container_high;
    t.surface_container_highest = palette.surface_container_highest;
    t.primary = palette.primary;
    t.on_primary = palette.on_primary;
    t.primary_container = palette.primary_container;
    t.on_primary_container = palette.on_primary_container;
    t.secondary_container = palette.secondary_container;
    t.on_secondary_container = palette.on_secondary_container;
    t.on_surface = palette.on_surface;
    t.on_surface_variant = palette.on_surface_variant;
    t.error = palette.error;
    t.error_container = palette.error_container;
    t.classic.menu_color = Some(palette.surface_container_highest);
    t.classic.panel_radius = 16;
    t.classic.thumb_radius = concentric_radius(16.0, 8.0).round() as u8;
    t
}

/// Shared M3E Up Next queue list + `Autoplay similar songs` toggle used by both
/// Focus View's right panel and the Global Queue Drawer.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_m3e_queue_panel_body(
    ui: &mut Ui,
    list_id: Id,
    scroll_id: &str,
    panel_rect: Rect,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    motion: M3eMotionPreset,
    outer_radius: f32,
    outer_pad: f32,
    bottom_inset: f32,
    panel_alpha: f32,
    content_offset_y: f32,
    interactive: bool,
    classic: &ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    auto_vibe_switch: &mut ExpressiveSwitchState,
    actions: &mut ViewsActions,
    drag_remove_queue: &mut Option<(usize, u64)>,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    let panel_alpha = panel_alpha.clamp(0.0, 1.0);
    let interactive = interactive && panel_alpha > 0.25;
    let pal = tinted_panel_palette(palette, panel_alpha);
    let inner_r = concentric_corner_radius(outer_radius, outer_pad);
    let window_active = input.window_visible && !input.window_minimized;

    let auto_on = input.state.auto_radio_enabled;
    let subheader = focus_subheader(ui);
    let mut header = ui.new_child(
        UiBuilder::new()
            .id_salt("focus_autoplay")
            .max_rect(subheader)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let (sw_resp, sw_rep) =
        m3e_expressive_switch_alpha(&mut header, auto_on, palette, panel_alpha, motion, auto_vibe_switch);
    needs_repaint |= sw_rep;
    if interactive && sw_resp.clicked() {
        actions.set_auto_radio_enabled = Some(!auto_on);
    }
    let label_rect = Rect::from_min_max(subheader.min, pos2(sw_resp.rect.left() - 8.0, subheader.bottom()));
    let label = ui.painter().with_clip_rect(label_rect.intersect(ui.clip_rect()));
    label.text(
        label_rect.left_center(),
        Align2::LEFT_CENTER,
        i18n::m3e_text(lang, M3eTextKey::AutoplaySimilar),
        font_medium(ui.ctx(), 12.5),
        pal.on_surface_variant,
    );

    let mut content = focus_tab_content(ui, content_offset_y);
    let ui = &mut content;
    // 2) Bounded scrollable Up Next list strictly clipped inside remaining vertical space.
    if input.state.queue.is_empty() {
        let box_rect = Frame::new()
            .fill(unorm_tint(palette.surface_container, 0.65 * panel_alpha))
            .corner_radius(inner_r)
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::m3e_text(lang, M3eTextKey::EmptyQueue))
                        .font(font_body(ui.ctx(), 13.0))
                        .color(pal.on_surface_variant),
                );
            })
            .response
            .rect;

        let rows = Rows {
            top: box_rect.top(),
            first: 0,
            lowest: 0,
            end: 0,
            row_stride: QUEUE_ROW_H + QUEUE_ROW_GAP,
            item_spacing_y: QUEUE_ROW_GAP,
            accent: palette.primary,
            spaced: None,
        };
        if !interactive {
            return needs_repaint;
        }
        if let Some((gap, track)) = row_drag::receive(ui, input.row_drag, list_id, rows) {
            actions.insert_queue_at = Some((gap, track));
        }
        return needs_repaint;
    }

    let avail_rect = ui.available_rect_before_wrap();
    let scroll_h = (avail_rect.height() - bottom_inset).max(0.0);
    if scroll_h <= 0.0 {
        return needs_repaint;
    }
    let scroll_w = avail_rect.width().max(60.0);
    let scroll_bounds = Rect::from_min_size(avail_rect.min, vec2(scroll_w, scroll_h));
    let drag_theme = m3e_drag_theme(&classic.theme, palette, is_dark);

    ui.allocate_ui_with_layout(
        scroll_bounds.size(),
        Layout::top_down(Align::LEFT),
        |ui| {
            queue_scroll_area(
                ui,
                scroll_id,
                QueueScrollFade::new(pal.surface_container_low, inner_r),
                0.0,
                interactive,
                |ui, row_w| {
                    let list_top = ui.cursor().min.y;
                    let queue_len = input.state.queue.len();

                    for (idx, track) in input.state.queue.iter().enumerate() {
                        let is_active = input.state.queue_index == Some(idx);
                        ui.scope(|ui| {
                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());
                            if !ui.is_rect_visible(row_rect) {
                                return;
                            }
                            if interactive {
                                row_drag::grip_rect(ui, input.row_drag, list_id, idx, track, row_rect);
                            }

                            let (row_resp, remove_resp) = queue_row_responses(
                                ui,
                                row_rect,
                                ui.id().with((list_id, "row", idx)),
                                is_active,
                                interactive,
                            );
                            if interactive && remove_resp.as_ref().is_some_and(Response::clicked) {
                                actions.remove_queue_index = Some(idx);
                            }

                            let row_hovered = interactive
                                && (row_resp.hovered()
                                    || remove_resp.as_ref().is_some_and(Response::hovered));

                            let artist_clicked = paint_queue_track_row(
                                ui,
                                row_rect,
                                track,
                                is_active,
                                row_hovered,
                                queue_row_rounding(idx, queue_len, is_active),
                                remove_resp.as_ref(),
                                input.state.is_playing,
                                window_active,
                                interactive,
                                panel_alpha,
                                input.artwork,
                                palette,
                                ui.id().with((list_id, "txt", idx)),
                            );

                            let menu_active = if interactive {
                                render_m3e_track_context_menu(
                                    ui.ctx(),
                                    ui.id().with((list_id, "menu", idx, track.id)),
                                    &row_resp,
                                    None,
                                    track,
                                    palette,
                                    lang,
                                    input.liked_ids,
                                    input.downloads,
                                    actions,
                                    open_external_url,
                                )
                            } else {
                                false
                            };
                            if interactive && artist_clicked {
                                actions.open_artist_by_name =
                                    Some((track.artist.clone(), track.permalink_url.clone()));
                            } else if interactive && row_resp.clicked() && !menu_active {
                                if is_active {
                                    actions.toggle_pause = true;
                                } else {
                                    actions.play_queue_index = Some(idx);
                                }
                            }
                        });
                    }

                    if !interactive {
                        return;
                    }
                    let rows = Rows {
                        top: list_top,
                        first: 0,
                        lowest: 0,
                        end: queue_len,
                        row_stride: QUEUE_ROW_H + QUEUE_ROW_GAP,
                        item_spacing_y: QUEUE_ROW_GAP,
                        accent: palette.primary,
                        spaced: None,
                    };
                    match row_drag::feedback_with_remove(
                        ui,
                        input.row_drag,
                        list_id,
                        rows,
                        panel_rect,
                        i18n::m3e_text(lang, M3eTextKey::DropToRemove),
                        &drag_theme,
                        input.artwork,
                    ) {
                        Some(row_drag::QueueDragOutcome::Reordered(dropped)) => {
                            actions.reorder_queue =
                                Some((dropped.from, dropped.gap, dropped.track_id));
                        }
                        Some(row_drag::QueueDragOutcome::RemoveOutside { index, track_id }) => {
                            *drag_remove_queue = Some((index, track_id));
                        }
                        None => {}
                    }
                    if let Some((gap, track)) = row_drag::receive(ui, input.row_drag, list_id, rows)
                    {
                        actions.insert_queue_at = Some((gap, track));
                    }
                },
            );
        },
    );

    needs_repaint
}

#[derive(Default)]
struct FocusRelatedRows {
    related_ids: Vec<u64>,
    queue: Option<Arc<[Track]>>,
    queued_ids: HashSet<u64>,
    indices: Vec<usize>,
}

impl FocusRelatedRows {
    fn update(&mut self, related: &[Track], queue: &Arc<[Track]>) -> &[usize] {
        let related_changed = self.related_ids.iter().copied().ne(related.iter().map(|t| t.id));
        let queue_changed = self
            .queue
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, queue));
        if related_changed {
            self.related_ids.clear();
            self.related_ids.extend(related.iter().map(|track| track.id));
        }
        if queue_changed {
            self.queued_ids.clear();
            self.queued_ids.extend(queue.iter().map(|track| track.id));
            self.queue = Some(Arc::clone(queue));
        }
        if related_changed || queue_changed {
            self.indices.clear();
            self.indices.extend(
                self.related_ids
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, id)| (!self.queued_ids.contains(id)).then_some(idx)),
            );
        }
        &self.indices
    }
}

/// Renders the Focus View `Related` (`Liên quan`) right panel body with loading skeleton,
/// empty state, related suggestions, and optional `"More from <artist>"` section.
#[allow(clippy::too_many_arguments)]
fn render_m3e_related_panel_body(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    outer_radius: f32,
    outer_pad: f32,
    bottom_inset: f32,
    panel_alpha: f32,
    content_offset_y: f32,
    interactive: bool,
    active_track: Option<&Track>,
    related_indices: &[usize],
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let panel_alpha = panel_alpha.clamp(0.0, 1.0);
    let interactive = interactive && panel_alpha > 0.25;
    let pal = tinted_panel_palette(palette, panel_alpha);
    let inner_r = concentric_corner_radius(outer_radius, outer_pad);
    let inner_radius_px = super::controls::concentric_radius(outer_radius, outer_pad);

    let related_tracks = input.np_related_tracks;
    let artist_tracks = input.np_artist_tracks;
    let active_id = active_track.map(|t| t.id);

    let subheader = focus_subheader(ui);
    let count = related_indices.len() + artist_tracks.len();
    let label = match lang {
        AppLanguage::Vi => format!("{count} bài tương tự"),
        AppLanguage::En if count == 1 => "1 similar track".to_owned(),
        AppLanguage::En => format!("{count} similar tracks"),
    };
    ui.painter().text(
        subheader.left_center(),
        Align2::LEFT_CENTER,
        label,
        font_medium(ui.ctx(), 12.5),
        pal.on_surface_variant,
    );

    let mut content = focus_tab_content(ui, content_offset_y);
    let ui = &mut content;
    if input.np_related_loading && related_indices.is_empty() && artist_tracks.is_empty() {
        let w = ui.available_width().max(100.0);
        ui.spacing_mut().item_spacing.y = QUEUE_ROW_GAP;
        for _ in 0..5 {
            let (row_rect, _) = ui.allocate_exact_size(vec2(w, QUEUE_ROW_H), Sense::empty());
            let thumb_r = Rect::from_center_size(
                pos2(row_rect.left() + 27.0, row_rect.center().y),
                vec2(40.0, 40.0),
            );
            m3e_skeleton_rect_alpha(
                ui,
                thumb_r,
                concentric_corner_radius(inner_radius_px, 6.0),
                true,
                palette,
                panel_alpha,
            );
            let tl = thumb_r.right() + 12.0;
            let tw = (row_rect.width() - 96.0).max(48.0);
            m3e_skeleton_rect_alpha(
                ui,
                Rect::from_min_size(pos2(tl, row_rect.center().y - 12.0), vec2(tw * 0.62, 12.0)),
                CornerRadius::same(6),
                true,
                palette,
                panel_alpha,
            );
            m3e_skeleton_rect_alpha(
                ui,
                Rect::from_min_size(pos2(tl, row_rect.center().y + 4.0), vec2(tw * 0.38, 10.0)),
                CornerRadius::same(5),
                true,
                palette,
                panel_alpha,
            );
        }
        return;
    }

    if related_indices.is_empty() && artist_tracks.is_empty() {
        Frame::new()
            .fill(unorm_tint(palette.surface_container, 0.65 * panel_alpha))
            .corner_radius(inner_r)
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(if active_track.is_some() {
                        i18n::tr(
                            lang,
                            "Chưa tìm thấy bài hát liên quan.",
                            "No related tracks found.",
                        )
                    } else {
                        i18n::tr(
                            lang,
                            "Phát một bài hát để xem gợi ý liên quan.",
                            "Play a track to see related suggestions.",
                        )
                    })
                    .font(font_body(ui.ctx(), 13.0))
                    .color(pal.on_surface_variant),
                );
            });
        return;
    }

    let avail_rect = ui.available_rect_before_wrap();
    let scroll_h = (avail_rect.height() - bottom_inset).max(0.0);
    if scroll_h <= 0.0 {
        return;
    }
    let scroll_w = avail_rect.width().max(60.0);
    let scroll_bounds = Rect::from_min_size(avail_rect.min, vec2(scroll_w, scroll_h));

    let window_active = input.window_visible && !input.window_minimized;
    ui.allocate_ui_with_layout(
        scroll_bounds.size(),
        Layout::top_down(Align::LEFT),
        |ui| {
            queue_scroll_area(
                ui,
                "m3e_focus_related_scroll",
                QueueScrollFade::new(pal.surface_container_low, inner_r),
                0.0,
                interactive,
                |ui, row_w| {
                    let mut render_rows = |ui: &mut Ui,
                                           list_salt: &str,
                                           tracks: &[Track],
                                           indices: Option<&[usize]>| {
                        let list_id = Id::new(list_salt);
                        let count = indices.map_or(tracks.len(), <[usize]>::len);
                        let track_at = |idx| &tracks[indices.map_or(idx, |rows| rows[idx])];
                        for (idx, track) in (0..count).map(track_at).enumerate() {
                            let is_active = active_id == Some(track.id);
                            ui.scope(|ui| {
                                let (row_rect, _) =
                                    ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());
                                if !ui.is_rect_visible(row_rect) {
                                    return;
                                }
                                let (row_resp, _) = queue_row_responses(
                                    ui,
                                    row_rect,
                                    ui.id().with((list_id, "row", idx)),
                                    true,
                                    interactive,
                                );
                                let row_hovered = interactive && row_resp.hovered();
                                let artist_clicked = paint_queue_track_row(
                                    ui,
                                    row_rect,
                                    track,
                                    is_active,
                                    row_hovered,
                                    queue_row_rounding(idx, count, is_active),
                                    None,
                                    input.state.is_playing,
                                    window_active,
                                    interactive,
                                    panel_alpha,
                                    input.artwork,
                                    palette,
                                    ui.id().with((list_id, "txt", idx)),
                                );
                                let menu_active = if interactive {
                                    render_m3e_track_context_menu(
                                        ui.ctx(),
                                        ui.id().with((list_id, "menu", idx, track.id)),
                                        &row_resp,
                                        None,
                                        track,
                                        palette,
                                        lang,
                                        input.liked_ids,
                                        input.downloads,
                                        actions,
                                        open_external_url,
                                    )
                                } else {
                                    false
                                };
                                if interactive && artist_clicked {
                                    actions.open_artist_by_name =
                                        Some((track.artist.clone(), track.permalink_url.clone()));
                                } else if interactive && row_resp.clicked() && !menu_active {
                                    if is_active {
                                        actions.toggle_pause = true;
                                    } else {
                                        let queue = (0..count).map(track_at).cloned().collect();
                                        actions.set_queue_and_play = Some((queue, idx));
                                    }
                                }
                            });
                        }
                    };

                    if !related_indices.is_empty() {
                        render_rows(
                            ui,
                            "m3e_focus_related_list",
                            related_tracks,
                            Some(related_indices),
                        );
                    }
                    if !artist_tracks.is_empty() {
                        if let Some(active) = active_track {
                            if !related_indices.is_empty() {
                                ui.add_space(10.0);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    i18n::tr(lang, "Thêm từ", "More from"),
                                    active.artist
                                ))
                                .font(font_semibold(ui.ctx(), 13.5))
                                .color(pal.on_surface_variant),
                            );
                            ui.add_space(4.0);
                            render_rows(ui, "m3e_focus_artist_related_list", artist_tracks, None);
                        }
                    }
                },
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_focus_top_bar_strip(
    ui: &mut Ui,
    top_bar_rect: Rect,
    palette: &M3ePalette,
    m3e_cfg: &M3eConfig,
    lang: AppLanguage,
    focus_t: f32,
    focus_state: &mut FocusViewState,
    out: &mut ClassicFrameOutput,
    focus_out: &mut FocusViewOutput,
) {
    let bg_drag_resp = ui.interact(
        top_bar_rect,
        ui.id().with("m3e_focus_top_bar_bg_drag"),
        Sense::click_and_drag(),
    );
    let ctrl_alpha = crate::ui::classic::now_playing::np_ctrl_alpha(focus_t);
    let side_pad = action_island::SIDE_PAD;

    // Top-left collapse pill button (`v` chevron, 2-phase fade).
    let collapse_rect = Rect::from_min_size(
        pos2(top_bar_rect.left() + side_pad, top_bar_rect.center().y - 19.0),
        vec2(38.0, 38.0),
    );
    crate::ui::classic::queue::child_no_advance(
        ui,
        UiBuilder::new()
            .id_salt("m3e_focus_collapse_slot")
            .max_rect(collapse_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            let (collapse_r, collapse_resp) = ui.allocate_exact_size(
                vec2(38.0, 38.0),
                if ctrl_alpha > 0.05 {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let collapse_resp = if ctrl_alpha > 0.05 {
                collapse_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(i18n::m3e_text(lang, M3eTextKey::CollapseFocus))
            } else {
                collapse_resp
            };
            if ctrl_alpha > 0.01 {
                let bg = if collapse_resp.is_pointer_button_down_on() {
                    unorm_tint(palette.surface_container_high, 0.96 * ctrl_alpha)
                } else if collapse_resp.hovered() && ctrl_alpha > 0.05 {
                    unorm_tint(palette.surface_container_high, ctrl_alpha)
                } else {
                    unorm_tint(palette.surface_container_low, 0.88 * ctrl_alpha)
                };
                ui.painter().circle_filled(collapse_r.center(), 19.0, bg);
                vector::paint_icon(
                    ui.painter(),
                    IconKey::ChevronDown,
                    collapse_r.center(),
                    17.0,
                    unorm_tint(palette.on_surface, ctrl_alpha),
                );
            }
            if ctrl_alpha > 0.05 && collapse_resp.clicked() {
                focus_out.close_requested = true;
            }
        },
    );

    // Compact inline 3-mode background quick-toggle pill (left-click cycles, right-click opens popover).
    let bg_mode = m3e_cfg.focus_bg_mode;
    let key = (lang, bg_mode, font_medium(ui.ctx(), 12.0));
    let bg_galley = focus_state.bg_label.layout(ui, |old, _| old == &key, || {
        let label = format!(
            "{}: {}",
            i18n::tr(lang, "Nền", "BG"),
            super::decor_system::bg_mode_short_label(lang, bg_mode)
        );
        let job = egui::text::LayoutJob::simple(
            label,
            key.2.clone(),
            Color32::PLACEHOLDER,
            f32::INFINITY,
        );
        (key.clone(), job)
    });
    let bg_pill_w = (bg_galley.size().x.ceil() + 24.0).max(86.0);
    let bg_pill_left = collapse_rect.right() + 10.0;
    let bg_pill_rect = if bg_pill_left + bg_pill_w + 10.0 < top_bar_rect.center().x {
        let rect = Rect::from_min_size(
            pos2(bg_pill_left, top_bar_rect.center().y - 17.0),
            vec2(bg_pill_w, 34.0),
        );
        crate::ui::classic::queue::child_no_advance(
            ui,
            UiBuilder::new()
                .id_salt("m3e_focus_bg_mode_pill_slot")
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let (pr, resp) = ui.allocate_exact_size(
                    rect.size(),
                    if ctrl_alpha > 0.05 {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let resp = if ctrl_alpha > 0.05 {
                    resp.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(i18n::tr(
                            lang,
                            "Nhấn trái: đổi nền • Nhấn phải: tùy chọn nền & họa tiết",
                            "Click: cycle background • Right-click: decor & surface options",
                        ))
                } else {
                    resp
                };
                if ctrl_alpha > 0.01 {
                    let active_pop = focus_state.bg_popover_open;
                    let base_bg = if active_pop {
                        palette.secondary_container
                    } else if resp.is_pointer_button_down_on() || (resp.hovered() && ctrl_alpha > 0.05) {
                        palette.surface_container_high
                    } else {
                        palette.surface_container_low
                    };
                    let alpha_mul = if active_pop { 0.96 } else { 0.88 };
                    ui.painter().rect_filled(
                        pr,
                        CornerRadius::same(17),
                        unorm_tint(base_bg, alpha_mul * ctrl_alpha),
                    );
                    let fg = if active_pop {
                        palette.on_secondary_container
                    } else {
                        palette.on_surface
                    };
                    ui.painter().galley(
                        pos2(
                            pr.center().x - bg_galley.size().x * 0.5,
                            pr.center().y - bg_galley.size().y * 0.5,
                        ),
                        bg_galley,
                        unorm_tint(fg, ctrl_alpha),
                    );
                }
                if ctrl_alpha > 0.05 {
                    if resp.secondary_clicked() {
                        focus_state.bg_popover_open = !focus_state.bg_popover_open;
                        focus_out.needs_repaint = true;
                    } else if resp.clicked() {
                        let mut next_cfg = m3e_cfg.clone();
                        next_cfg.focus_bg_mode = bg_mode.next();
                        focus_out.updated_m3e_config = Some(next_cfg);
                        focus_out.needs_repaint = true;
                    }
                }
            },
        );
        rect
    } else {
        focus_state.bg_popover_open = false;
        Rect::NOTHING
    };

    if focus_state.bg_popover_open && ctrl_alpha > 0.05 && bg_pill_rect.is_positive() {
        let pop_w = 320.0_f32;
        let screen = ui.ctx().screen_rect();
        let pop_x = bg_pill_rect
            .left()
            .clamp(screen.left() + 12.0, (screen.right() - pop_w - 12.0).max(screen.left() + 12.0));
        let pop_pos = pos2(pop_x, bg_pill_rect.bottom() + 8.0);
        let config = focus_out.updated_m3e_config.as_ref().unwrap_or(m3e_cfg);
        let draft = focus_state
            .bg_popover_config
            .get_or_insert_with(|| config.clone());
        if draft != config {
            draft.clone_from(config);
        }
        let area_resp = M3eLayer::PopoverAndMenu
            .area_with(Id::new("m3e_focus_bg_decor_popover"))
            .fixed_pos(pop_pos)
            .constrain_to(screen)
            .show(ui.ctx(), |ui| {
                ui.set_width(pop_w);
                super::studio_decor_controls::render_studio_decor_controls(
                    ui,
                    draft,
                    palette,
                    lang,
                    true,
                )
            });
        if area_resp.inner.config_changed {
            focus_out.updated_m3e_config = focus_state.bg_popover_config.take();
        }
        focus_out.needs_repaint |= area_resp.inner.needs_repaint;
        let clicked_outside = ui.ctx().input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !area_resp.response.rect.contains(p) && !bg_pill_rect.contains(p)
                })
        });
        if clicked_outside {
            focus_state.bg_popover_open = false;
            focus_out.needs_repaint = true;
        }
    }
    let pointer_in_island = bg_drag_resp
        .interact_pointer_pos()
        .is_some_and(|p| collapse_rect.contains(p) || bg_pill_rect.contains(p));
    if !pointer_in_island {
        handle_drag_response(&bg_drag_resp, &mut out.win_actions);
    }
}

#[inline]
pub(super) fn focus_unified_y_offset(screen_h: f32, focus_raw: f32) -> f32 {
    let t = focus_raw.clamp(0.0, 1.04);
    screen_h.max(0.0) * (1.0 - t)
}

/// Single unified 1-layer opaque vertical slide-up / slide-down Focus View sheet starting at `y = 0`
/// (`[screen.top(), screen.bottom()]`) so nothing ever bleeds through beneath or around rounded
/// floating playbars while `M3eLayer::Playbar` and `Order::Foreground` Settings remain topmost.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_focus_sheet_overlay(
    ctx: &egui::Context,
    palette: &M3ePalette,
    album_art_palette: Option<&M3ePalette>,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    dt: f32,
    focus_raw: f32,
    bottom_inset: f32,
    focus_state: &mut FocusViewState,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
) -> FocusViewOutput {
    let t = focus_raw.clamp(0.0, 1.0);
    if t <= 0.005 {
        focus_state.bg_popover_open = false;
        return FocusViewOutput::default();
    }
    let screen = ctx.screen_rect();
    if !screen.is_positive() {
        return FocusViewOutput::default();
    }
    let top = screen.top();
    let slide_offset = focus_unified_y_offset(screen.height(), focus_raw);
    let bottom_overscan = (-slide_offset).max(0.0);
    let full_sheet_rect = Rect::from_min_size(
        pos2(screen.left(), top + slide_offset),
        vec2(
            screen.width().max(320.0),
            screen.height().max(120.0) + bottom_overscan,
        ),
    );
    let visible_sheet = full_sheet_rect.intersect(screen);
    if !visible_sheet.is_positive() {
        return FocusViewOutput::default();
    }
    let stage_bottom = (full_sheet_rect.bottom() - bottom_inset.max(0.0))
        .max(full_sheet_rect.top() + TOP_BAR_H + 120.0);

    let track = input
        .state
        .active_track
        .as_ref()
        .or(input.state.loading_track.as_ref());
    let bg_mode = classic.appearance.m3e.focus_bg_mode;
    let effective_palette = if bg_mode == PlayerSurfaceBgMode::AlbumArtTonal {
        album_art_palette.unwrap_or(palette)
    } else {
        palette
    };
    let motion = classic.appearance.m3e.motion_preset;
    let card_r = card_corner_radius(&classic.appearance.m3e);
    let mut focus_out = FocusViewOutput::default();
    let interactive = t > 0.05;

    // Register Focus Sheet as a proper `egui::Area` on `M3eLayer::FocusSheet` so `layer_id_at`
    // resolves to this layer and child `ScrollArea`s receive mouse-wheel scroll deltas.
    M3eLayer::FocusSheet
        .fixed_area(ctx, visible_sheet)
        .constrain_to(visible_sheet)
        .show(ctx, |ui| {
            ui.set_min_size(visible_sheet.size());
            ui.set_max_size(visible_sheet.size());
            ui.set_clip_rect(visible_sheet);
            let bg_painter = ui.painter().with_clip_rect(visible_sheet);
            bg_painter.rect_filled(
                visible_sheet,
                CornerRadius::ZERO,
                effective_palette.surface,
            );
            focus_out.needs_repaint |= focus_state.backdrop_cache.paint_focus_surface(
                ctx,
                &bg_painter,
                screen,
                visible_sheet,
                effective_palette,
                bg_mode,
                classic.appearance.m3e.backdrop_preset,
                classic.appearance.m3e.backdrop_seed,
                is_dark,
                focus_backdrop_zoom(focus_raw),
                dt,
            );
            // Block pointer clicks only over the visible portion above the bottom player bar.
            let _ = ui.interact(
                visible_sheet,
                ui.id().with("m3e_focus_sheet_bg_block"),
                Sense::click(),
            );

            let top_bar_rect =
                Rect::from_min_size(full_sheet_rect.min, vec2(full_sheet_rect.width(), TOP_BAR_H));
            let chrome_clip = top_bar_rect.intersect(visible_sheet);
            if chrome_clip.is_positive() {
                crate::ui::classic::queue::child_no_advance(
                    ui,
                    UiBuilder::new().id_salt("m3e_focus_top_bar").max_rect(top_bar_rect),
                    |ui| {
                        ui.set_clip_rect(chrome_clip);
                        render_focus_top_bar_strip(
                            ui, top_bar_rect, effective_palette, &classic.appearance.m3e,
                            lang, t, focus_state, out, &mut focus_out,
                        );
                    },
                );
            }

            let stage_rect = Rect::from_min_max(
                pos2(full_sheet_rect.left(), top_bar_rect.bottom()),
                pos2(full_sheet_rect.right(), stage_bottom),
            );
            if stage_rect.is_positive() {
                crate::ui::classic::queue::child_no_advance(
                    ui,
                    UiBuilder::new()
                        .id_salt("m3e_focus_sheet_stage")
                        .max_rect(stage_rect),
                    |ui| {
                        ui.set_clip_rect(visible_sheet.intersect(ui.clip_rect()));
                        let panel_fill = effective_palette.surface_container_low;
                        render_focus_stage(
                            ui,
                            effective_palette,
                            panel_fill,
                            lang,
                            is_dark,
                            classic,
                            dt,
                            1.0,
                            interactive,
                            motion,
                            card_r,
                            track,
                            focus_state,
                            input,
                            out,
                            &mut focus_out,
                        );
                    },
                );
            }
        });

    focus_out
}

struct FocusStageLayout {
    left_w: f32,
    right_left: f32,
    right_w: f32,
    panel_alpha: f32,
    art_dim: f32,
    top_pad: f32,
    gap_after_art: f32,
    title_max_w: f32,
}

fn focus_stage_layout(
    w: f32,
    h: f32,
    classic: &ClassicPreset,
    spring: &Spring1D,
) -> FocusStageLayout {
    let p_raw = spring.value;
    let p_clamped = p_raw.clamp(0.0, 1.0);
    let overshoot = (p_raw - 1.0).max(0.0);
    let opening = spring.target > 0.5;
    let gap = 24.0;
    let open_left_w = ((w - gap) * 0.47).floor().max(180.0);
    let left_w = egui::lerp(w..=open_left_w, p_clamped);
    let open = compute_now_playing_stage_layout(open_left_w, h, classic, false);
    let closed = compute_now_playing_stage_layout(w, h, classic, false);
    let text_column_w = if opening || p_clamped > 0.01 {
        open_left_w
    } else {
        left_w
    };

    FocusStageLayout {
        left_w,
        // Continue the panel's travel past its open position with a fixed width.
        right_left: left_w + gap - overshoot * (w - open_left_w),
        right_w: (w - open_left_w - gap).max(180.0),
        panel_alpha: focus_panel_alpha(p_clamped, opening),
        art_dim: egui::lerp(closed.art_dim..=open.art_dim, p_clamped),
        top_pad: egui::lerp(closed.top_pad..=open.top_pad, p_clamped),
        gap_after_art: egui::lerp(closed.gap_after_art..=open.gap_after_art, p_clamped),
        title_max_w: (text_column_w - 24.0).max(120.0),
    }
}

fn focus_track_label(ui: &Ui, text: RichText, max_width: f32) -> egui::Label {
    // Resolve ellipsis before placing the label in the moving column.
    let text = egui::WidgetText::from(text);
    let mut job = text.into_layout_job(ui.style(), egui::FontSelection::Default, ui.text_valign());
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    egui::Label::new(ui.fonts(|fonts| fonts.layout_job(job)))
}

#[allow(clippy::too_many_arguments)]
fn render_focus_stage(
    ui: &mut Ui,
    palette: &M3ePalette,
    panel_fill: Color32,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    dt: f32,
    vis_t: f32,
    interactive: bool,
    motion: M3eMotionPreset,
    card_r: CornerRadius,
    track: Option<&Track>,
    focus_state: &mut FocusViewState,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
    focus_out: &mut FocusViewOutput,
) {
    let slide_y = (1.0 - vis_t) * 36.0;
    Frame::new()
        .inner_margin(Margin::symmetric(28, 10))
        .show(ui, |ui| {
            let base_stage = ui.available_rect_before_wrap();
            let stage = base_stage.translate(vec2(0.0, slide_y));
            let w = stage.width().max(320.0);
            let h = stage.height().max(220.0);

            let pass_dt = if ui.ctx().output(|o| o.num_completed_passes > 0) {
                0.0
            } else {
                dt
            };
            let wake_dt = ui.ctx().input(|i| i.predicted_dt).clamp(0.001, 1.0 / 60.0);
            focus_state.up_next_spring.set_spec(SHEET_SLIDE);
            focus_state
                .up_next_spring
                .set_target(if focus_state.up_next_open { 1.0 } else { 0.0 });
            focus_out.needs_repaint |= focus_state.up_next_spring.step_waking(pass_dt, wake_dt);
            let FocusStageLayout {
                left_w,
                right_left,
                right_w,
                panel_alpha,
                art_dim,
                top_pad,
                gap_after_art,
                title_max_w,
            } = focus_stage_layout(w, h, &classic.theme.classic, &focus_state.up_next_spring);
            let left_rect = Rect::from_min_size(stage.min, vec2(left_w, h));
            let panel_alpha = panel_alpha * vis_t;

            // Left stage: large centered artwork + title + artist.
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_focus_stage_left")
                    .max_rect(left_rect),
                |ui| {
                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    ui.vertical_centered(|ui| {
                        ui.add_space(top_pad);
                        let (art_base, art_resp) = ui.allocate_exact_size(
                            Vec2::splat(art_dim),
                            if interactive { Sense::click() } else { Sense::hover() },
                        );
                        let art_hovered = interactive && art_resp.hovered();
                        if interactive {
                            let art_resp = art_resp.on_hover_cursor(CursorIcon::PointingHand);
                            if art_resp.clicked() {
                                out.player_actions.toggle_pause = true;
                            }
                            focus_state
                                .art_hover_spring
                                .set_spec(SpringSpec::from_preset(motion));
                            focus_state
                                .art_hover_spring
                                .set_target(if art_hovered { 1.0 } else { 0.0 });
                            focus_out.needs_repaint |= focus_state.art_hover_spring.step(pass_dt);
                        }

                        let playing_disc = input.state.is_playing && interactive && vis_t > 0.01;
                        let (disc_poly, _disc_kind, disc_moving) = focus_state.disc_motion.step(
                            playing_disc,
                            track.map(|t| t.id),
                            art_hovered,
                            motion,
                            pass_dt,
                        );
                        if disc_moving {
                            focus_out.needs_repaint = true;
                        }

                        let hover_t = focus_state.art_hover_spring.value.clamp(0.0, 1.0);
                        let scale =
                            1.0 + 0.025 * focus_state.art_hover_spring.value.clamp(-0.05, 1.05);
                        let art_rect = Rect::from_center_size(
                            art_base.center(),
                            Vec2::splat(art_dim * scale),
                        );
                        if interactive {
                            input.volume_wheel.cover(ui, art_rect, false);
                        }

                        let art_cr =
                            CornerRadius::same((art_dim * 0.14).round().clamp(16.0, 40.0) as u8);
                        let tex_id = track
                            .and_then(|t| t.artwork_url.as_deref())
                            .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                        if art_dim >= 120.0 {
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                art_rect.translate(vec2(0.0, 12.0)),
                                &disc_poly,
                                None,
                                unorm_black(0.28 * vis_t),
                                Color32::WHITE,
                            );
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                art_rect,
                                &disc_poly,
                                tex_id,
                                unorm_tint(palette.primary_container, vis_t),
                                unorm_tint(Color32::WHITE, vis_t),
                            );
                        } else {
                            ui.painter().rect_filled(
                                art_rect.translate(vec2(0.0, 12.0)),
                                art_cr,
                                unorm_black(0.28 * vis_t),
                            );
                            shapes::paint_rounded_artwork(
                                ui.painter(),
                                art_rect,
                                art_cr,
                                tex_id,
                                unorm_tint(palette.primary_container, vis_t),
                                unorm_tint(Color32::WHITE, vis_t),
                            );
                        }
                        if tex_id.is_none() {
                            vector::paint_icon(
                                ui.painter(),
                                IconKey::MusicNote,
                                art_rect.center(),
                                (art_dim * 0.25).clamp(28.0, 72.0),
                                unorm_tint(palette.on_primary_container, vis_t),
                            );
                        }
                        if hover_t > 0.04 {
                            let r = (art_dim * 0.11).clamp(18.0, 32.0);
                            ui.painter().circle_filled(
                                art_rect.center(),
                                r,
                                unorm_tint(palette.scrim, 0.56 * hover_t * vis_t),
                            );
                            vector::paint_icon(
                                ui.painter(),
                                if input.state.is_playing {
                                    IconKey::Pause
                                } else {
                                    IconKey::Play
                                },
                                art_rect.center(),
                                r * 0.85,
                                unorm_tint(Color32::WHITE, hover_t * vis_t),
                            );
                        }

                        ui.add_space(gap_after_art);
                        let title_text = track
                            .map(|t| t.title.as_str())
                            .unwrap_or_else(|| i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying));
                        ui.allocate_ui_with_layout(
                            vec2(title_max_w, 34.0),
                            Layout::top_down(Align::Center),
                            |ui| {
                                let title = focus_track_label(
                                    ui,
                                    RichText::new(title_text)
                                        .font(font_display(ui.ctx(), 24.0))
                                        .color(unorm_tint(palette.on_surface, vis_t)),
                                    title_max_w,
                                );
                                ui.add(title);
                            },
                        );
                        if let Some(t) = track {
                            let artist = focus_track_label(
                                ui,
                                RichText::new(&t.artist)
                                    .font(font_medium(ui.ctx(), 15.0))
                                    .color(unorm_tint(palette.on_surface_variant, vis_t)),
                                title_max_w,
                            );
                            let art_lbl = ui.add(artist.sense(if interactive {
                                Sense::click()
                            } else {
                                Sense::hover()
                            }));
                            let art_lbl = if interactive {
                                art_lbl.on_hover_cursor(CursorIcon::PointingHand)
                            } else {
                                art_lbl
                            };
                            if interactive && art_lbl.clicked() {
                                focus_out.close_requested = true;
                                out.player_actions.open_artist =
                                    Some((t.artist.clone(), t.permalink_url.clone()));
                            }
                        }
                    });
                },
            );

            // Right stage: tonal Up Next / Related card smoothly faded by `panel_alpha`.
            if panel_alpha > 0.005 {
                let right_rect =
                    Rect::from_min_size(stage.min + vec2(right_left, 0.0), vec2(right_w, h));
                let outer_r_px = f32::from(card_r.nw);
                let panel_interactive = interactive && panel_alpha > 0.25;
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_focus_stage_right")
                        .max_rect(right_rect),
                    |ui| {
                        ui.set_clip_rect(right_rect.intersect(stage).intersect(ui.clip_rect()));
                        Frame::new()
                            .fill(unorm_tint(panel_fill, panel_alpha))
                            .corner_radius(card_r)
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                let card_inner_w = (right_w - 28.0).max(120.0);
                                let card_inner_h = (right_rect.height() - 28.0).max(120.0);
                                ui.set_min_size(vec2(card_inner_w, card_inner_h));
                                ui.set_max_size(vec2(card_inner_w, card_inner_h));
                                let related_indices = focus_state.related_rows.update(
                                    input.np_related_tracks,
                                    &input.state.queue,
                                );
                                let (header_rect, _) =
                                    ui.allocate_exact_size(vec2(card_inner_w, 42.0), Sense::empty());
                                let tab_font = font_semibold(ui.ctx(), if right_rect.width() < 360.0 {
                                    13.0
                                } else {
                                    13.5
                                });
                                let up_g = focus_state.up_next_label.counted(
                                    ui, i18n::m3e_text(lang, M3eTextKey::WidgetUpNext),
                                    input.state.queue.len(), tab_font.clone(), Color32::PLACEHOLDER,
                                );
                                let rel_g = focus_state.related_label.counted(
                                    ui, i18n::tr(lang, "Liên quan", "Related"),
                                    related_indices.len(), tab_font, Color32::PLACEHOLDER,
                                );
                                let min_w = 92.0;
                                let up_w = (up_g.size().x.ceil() + 28.0).max(min_w);
                                let rel_w = (rel_g.size().x.ceil() + 28.0).max(min_w);
                                let sw_pad = 4.0;
                                let sw_gap = 2.0;
                                let close_w = 32.0;
                                let close_r = Rect::from_center_size(
                                    pos2(header_rect.right() - close_w * 0.5, header_rect.center().y),
                                    Vec2::splat(close_w),
                                );
                                let tabs_avail = (close_r.left() - header_rect.left()
                                    - 8.0 - 2.0 * sw_pad - sw_gap).max(0.0);
                                let clear_icon_space = 32.0 + 6.0;
                                let tabs_avail = if !input.state.queue.is_empty()
                                    && tabs_avail >= 2.0 * min_w + clear_icon_space
                                {
                                    tabs_avail - clear_icon_space
                                } else {
                                    tabs_avail
                                };
                                let width_floor = min_w.min(tabs_avail * 0.5);
                                let extra_w = (up_w + rel_w - 2.0 * width_floor).max(1.0);
                                let text_scale = ((tabs_avail - 2.0 * width_floor) / extra_w).clamp(0.0, 1.0);
                                let up_w = width_floor + (up_w - width_floor) * text_scale;
                                let rel_w = width_floor + (rel_w - width_floor) * text_scale;
                                let sw_rect = Rect::from_min_size(
                                    header_rect.min,
                                    vec2(up_w + rel_w + 2.0 * sw_pad + sw_gap, header_rect.height()),
                                );
                                ui.painter().rect_filled(
                                    sw_rect,
                                    CornerRadius::same(21),
                                    unorm_tint(palette.surface_container_high, panel_alpha),
                                );
                                let sw_inner = sw_rect.shrink(sw_pad);
                                let up_r = Rect::from_min_size(sw_inner.min, vec2(up_w, 34.0));
                                let rel_r = Rect::from_min_size(
                                    pos2(up_r.right() + sw_gap, sw_inner.top()),
                                    vec2(rel_w, 34.0),
                                );
                                let target_r = match focus_state.panel_tab {
                                    FocusPanelTab::UpNext => up_r,
                                    FocusPanelTab::Related => rel_r,
                                };
                                let sw_origin_x = sw_rect.left();
                                focus_out.needs_repaint |= focus_state.panel_tab_indicator.step(
                                    Some((target_r.left() - sw_origin_x, target_r.right() - sw_origin_x)),
                                    motion,
                                    dt,
                                );
                                focus_state.panel_tab_t.set_target(f32::from(
                                    focus_state.panel_tab == FocusPanelTab::Related,
                                ));
                                focus_out.needs_repaint |= focus_state.panel_tab_t.step(dt);

                                let ind_left = (sw_origin_x + focus_state.panel_tab_indicator.left.value)
                                    .clamp(sw_inner.left(), sw_inner.right());
                                let ind_right = (sw_origin_x + focus_state.panel_tab_indicator.right.value)
                                    .clamp(ind_left, sw_inner.right());
                                let ind_rect = Rect::from_min_max(
                                    pos2(ind_left, sw_inner.top()),
                                    pos2(ind_right, sw_inner.bottom()),
                                );
                                if ind_rect.is_positive() {
                                    ui.painter().rect_filled(
                                        ind_rect,
                                        CornerRadius::same(17),
                                        unorm_tint(palette.primary, panel_alpha),
                                    );
                                }
                                let sense = if panel_interactive { Sense::click() } else { Sense::empty() };
                                for (tab, chip_rect, galley, salt) in [
                                    (FocusPanelTab::UpNext, up_r, up_g, "up_next"),
                                    (FocusPanelTab::Related, rel_r, rel_g, "related"),
                                ] {
                                    let resp = ui.interact(
                                        chip_rect,
                                        ui.id().with(("m3e_focus_card_tab", salt)),
                                        sense,
                                    ).on_hover_cursor(CursorIcon::PointingHand);
                                    let painter = ui.painter().with_clip_rect(chip_rect.intersect(ui.clip_rect()));
                                    let active = ind_rect.contains(chip_rect.center());
                                    if panel_interactive && resp.hovered() && !active {
                                        painter.rect_filled(
                                            chip_rect,
                                            CornerRadius::same(17),
                                            unorm_tint(palette.on_surface, 0.08 * panel_alpha),
                                        );
                                    }
                                    let fg = if active { palette.on_primary } else { palette.on_surface };
                                    painter.galley(
                                        chip_rect.center() - galley.size() * 0.5,
                                        galley,
                                        unorm_tint(fg, panel_alpha),
                                    );
                                    if panel_interactive && resp.clicked() {
                                        focus_state.panel_tab = tab;
                                        focus_out.needs_repaint = true;
                                    }
                                }

                                let close_resp = ui.interact(close_r, ui.id().with("focus_close_queue"), sense)
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(i18n::tr(lang, "Đóng", "Close"));
                                if panel_interactive && close_resp.hovered() {
                                    ui.painter().circle_filled(
                                        close_r.center(), 16.0, unorm_tint(palette.on_surface, 0.08 * panel_alpha),
                                    );
                                }
                                vector::paint_icon(
                                    ui.painter(), IconKey::Close, close_r.center(), 16.0,
                                    unorm_tint(palette.on_surface_variant, panel_alpha),
                                );
                                if panel_interactive && close_resp.clicked() {
                                    focus_state.up_next_open = false;
                                    focus_out.needs_repaint = true;
                                }
                                let tab_t = focus_state.panel_tab_t.value.clamp(0.0, 1.0);
                                let clear_alpha = panel_alpha * (1.0 - tab_t * 2.0).clamp(0.0, 1.0);
                                let right_avail = (header_rect.right() - sw_rect.right() - 8.0).max(0.0);
                                let clear_avail = right_avail - close_w - 6.0;
                                if !input.state.queue.is_empty() && clear_alpha > 0.0 && clear_avail >= 32.0 {
                                    let enabled = panel_interactive && focus_state.panel_tab == FocusPanelTab::UpNext;
                                    let label = i18n::m3e_text(lang, M3eTextKey::ClearQueue);
                                    let fg = unorm_tint(palette.on_surface_variant, clear_alpha);
                                    let text = ui.painter().layout_no_wrap(
                                        label.to_string(), font_medium(ui.ctx(), 12.5), fg,
                                    );
                                    let text_w = text.size().x + 26.0;
                                    let icon_only = text_w > clear_avail;
                                    let width = if icon_only { 32.0 } else { text_w };
                                    let rect = Rect::from_center_size(
                                        pos2(close_r.left() - 6.0 - width * 0.5, header_rect.center().y),
                                        vec2(width, 32.0),
                                    );
                                    let response = ui.interact(
                                        rect,
                                        ui.id().with("focus_clear_queue"),
                                        if enabled { Sense::click() } else { Sense::empty() },
                                    );
                                    let response = if enabled {
                                        response.on_hover_cursor(CursorIcon::PointingHand)
                                    } else {
                                        response
                                    };
                                    let response = if icon_only && enabled {
                                        response.on_hover_text(label)
                                    } else {
                                        response
                                    };
                                    let hover = if enabled { m3e_state_layer_alpha(&response) } else { 0.0 };
                                    let fill = mix_rgb(palette.surface_container_high, palette.on_surface, hover);
                                    ui.painter().rect_filled(rect, CornerRadius::same(16), unorm_tint(fill, clear_alpha));
                                    if icon_only {
                                        vector::paint_icon(ui.painter(), IconKey::Trash, rect.center(), 16.0, fg);
                                    } else {
                                        ui.painter().galley(rect.center() - text.size() * 0.5, text, fg);
                                    }
                                    if enabled && response.clicked() {
                                        out.view_actions.clear_queue = true;
                                    }
                                }
                                ui.add_space(6.0);
                                let body_rect = ui.available_rect_before_wrap();
                                let active_tab = focus_state.panel_tab;
                                let inactive_tab = if active_tab == FocusPanelTab::UpNext {
                                    FocusPanelTab::Related
                                } else {
                                    FocusPanelTab::UpNext
                                };
                                for tab in [inactive_tab, active_tab] {
                                    let (bounds, alpha) = focus_tab_body(tab, active_tab, tab_t, body_rect);
                                    let body_alpha = panel_alpha * alpha;
                                    if body_alpha <= 0.0 {
                                        continue;
                                    }
                                    let builder = UiBuilder::new()
                                        .id_salt(("m3e_focus_tab_body", tab == FocusPanelTab::Related))
                                        .max_rect(body_rect);
                                    let content_offset_y = bounds.top() - body_rect.top();
                                    let interactive = tab == active_tab && panel_interactive;
                                    let mut body = ui.new_child(builder);
                                    body.set_clip_rect(body_rect.intersect(ui.clip_rect()));
                                    let ui = &mut body;
                                    match tab {
                                            FocusPanelTab::UpNext => {
                                                focus_out.needs_repaint |= render_m3e_queue_panel_body(
                                                    ui,
                                                    Id::new("m3e_focus_up_next_list"),
                                                    "m3e_focus_up_next_scroll",
                                                    right_rect,
                                                    palette,
                                                    lang,
                                                    is_dark,
                                                    motion,
                                                    outer_r_px,
                                                    14.0,
                                                    4.0,
                                                    body_alpha,
                                                    content_offset_y,
                                                    interactive,
                                                    classic,
                                                    input,
                                                    &mut focus_state.auto_vibe_switch,
                                                    &mut out.view_actions,
                                                    &mut focus_out.drag_remove_queue,
                                                    &mut out.player_actions.open_external_url,
                                                );
                                            }
                                            FocusPanelTab::Related => {
                                                render_m3e_related_panel_body(
                                                    ui,
                                                    palette,
                                                    lang,
                                                    outer_r_px,
                                                    14.0,
                                                    4.0,
                                                    body_alpha,
                                                    content_offset_y,
                                                    interactive,
                                                    track,
                                                    related_indices,
                                                    input,
                                                    &mut out.view_actions,
                                                    &mut out.player_actions.open_external_url,
                                                );
                                            }
                                    }
                                }
                                if out.view_actions.open_artist_by_name.is_some() {
                                    focus_out.close_requested = true;
                                }
                            });
                    },
                );
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn related_rows_follow_queue_membership_and_source_order() {
        use super::*;

        let track = |id| Track {
            id,
            title: String::new(),
            artist: String::new(),
            duration_ms: 0,
            artwork_url: None,
            waveform_url: None,
            permalink_url: String::new(),
            transcodings: Vec::new(),
        };
        let mut cache = FocusRelatedRows::default();
        let queue: Arc<[Track]> = vec![track(2), track(2), track(1)].into();
        let mut related = [track(2), track(3), track(1), track(3)];
        assert_eq!(cache.update(&related, &queue), &[1, 3]);
        related[1].title = "Updated metadata".to_string();
        let visible = cache.update(&related, &queue);
        assert_eq!(related[visible[0]].title, "Updated metadata");

        let replacement = vec![track(2), track(2), track(3)].into();
        assert_eq!(cache.update(&related, &replacement), &[2]);
        related.swap(0, 2);
        assert_eq!(cache.update(&related, &replacement), &[0]);
        assert_eq!(cache.update(&related, &Arc::from([])), &[0, 1, 2, 3]);
    }

    #[test]
    fn focus_tabs_float_out_and_in_with_no_settled_shift() {
        use super::*;

        let body = Rect::from_min_size(pos2(30.0, 80.0), vec2(310.0, 380.0));
        let mut spring = FocusViewState::default().panel_tab_t;
        assert_eq!(spring.spec, PANEL_SLIDE);
        for (outgoing, incoming, target) in [
            (FocusPanelTab::UpNext, FocusPanelTab::Related, 1.0),
            (FocusPanelTab::Related, FocusPanelTab::UpNext, 0.0),
        ] {
            for (progress, exit_y, exit_alpha, entry_y, entry_alpha) in [
                (0.0, 0.0, 1.0, 10.0, 0.0),
                (0.25, -3.0, 0.5, 10.0, 0.0),
                (0.5, -6.0, 0.0, 10.0, 0.0),
                (0.75, -6.0, 0.0, 5.0, 0.5),
                (1.0, -6.0, 0.0, 0.0, 1.0),
            ] {
                let t = if target == 1.0 { progress } else { 1.0 - progress };
                assert_eq!(
                    focus_tab_body(outgoing, incoming, t, body),
                    (body.translate(vec2(0.0, exit_y)), exit_alpha),
                );
                assert_eq!(
                    focus_tab_body(incoming, incoming, t, body),
                    (body.translate(vec2(0.0, entry_y)), entry_alpha),
                );
            }
            spring.set_target(target);
            for _ in 0..144 {
                spring.step(1.0 / 144.0);
                let (_, exit_alpha) = focus_tab_body(outgoing, incoming, spring.value, body);
                let (_, entry_alpha) = focus_tab_body(incoming, incoming, spring.value, body);
                assert_eq!(exit_alpha * entry_alpha, 0.0);
            }
            assert!(!spring.step(1.0 / 144.0));
        }
    }

    #[test]
    fn focus_queue_tabs_reserve_the_same_subheader_offset() {
        use super::*;

        let ctx = egui::Context::default();
        let body = Rect::from_min_size(pos2(30.0, 80.0), vec2(310.0, 380.0));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            for (i, offset) in [-6.0, 0.0, 10.0].into_iter().enumerate() {
                let mut ui = Ui::new(
                    ctx.clone(),
                    Id::new(("test_focus_subheader", i)),
                    UiBuilder::new().max_rect(body),
                );
                let header = focus_subheader(&mut ui);
                assert_eq!(header.top(), body.top());
                assert_eq!(header.height(), 32.0);
                let viewport = ui.available_rect_before_wrap();
                assert_eq!(viewport.top(), body.top() + 38.0);
                let content = focus_tab_content(&mut ui, offset);
                assert_eq!(content.available_rect_before_wrap().top(), viewport.top() + offset);
                assert_eq!(content.clip_rect(), viewport);
            }
        });
    }

    #[test]
    fn focus_backdrop_zoom_curves_monotonically_and_never_shrinks_below_one() {
        assert_eq!(super::focus_backdrop_zoom(0.0), 1.0);
        assert!((super::focus_backdrop_zoom(1.0) - 1.05).abs() < 1e-6);
        let mut prev = super::focus_backdrop_zoom(0.0);
        for i in 1..=100 {
            let zoom = super::focus_backdrop_zoom(i as f32 / 100.0);
            assert!(zoom >= prev, "zoom must be monotonically increasing: {zoom} < {prev}");
            assert!(zoom >= 1.0);
            prev = zoom;
        }
        assert!((prev - 1.05).abs() < 1e-6);
        // Gentle overshoot zooms slightly past 1.05 and caps at 1.06; negative undershoot stays >= 1.0.
        assert!(super::focus_backdrop_zoom(1.015) > 1.05 && super::focus_backdrop_zoom(1.015) < 1.06);
        assert_eq!(super::focus_backdrop_zoom(2.0), 1.06);
        for neg in [-0.01, -0.05, -1.0, f32::NAN] {
            assert_eq!(super::focus_backdrop_zoom(neg), 1.0);
        }
    }

    use super::*;

    #[test]
    fn focus_view_state_up_next_spring_defaults_and_snaps() {
        let mut state = FocusViewState::default();
        assert_eq!(state.up_next_spring.spec, SHEET_SLIDE);
        assert!(state.up_next_open);
        assert!((state.up_next_spring.value - 1.0).abs() < 1e-6);
        assert!(!state.up_next_spring.step(1.0 / 60.0));

        state.set_up_next_open_snapped(false);
        assert!(!state.up_next_open);
        assert!((state.up_next_spring.value - 0.0).abs() < 1e-6);
        assert!(!state.up_next_spring.step(1.0 / 60.0));
        assert_eq!(state.panel_tab, FocusPanelTab::UpNext);
    }

    #[test]
    fn focus_sheet_covers_full_screen_without_bottom_gap_during_overshoot() {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        assert_eq!(focus_unified_y_offset(screen.height(), 0.0), screen.height());
        assert_eq!(focus_unified_y_offset(screen.height(), 1.0), 0.0);
        // Upward overshoot clamps at 1.04 and extends bottom_overscan so visible_sheet == screen.
        for raw in [1.015_f32, 1.04, 1.20] {
            let slide_offset = focus_unified_y_offset(screen.height(), raw);
            assert!(slide_offset < 0.0 && slide_offset >= -screen.height() * 0.04 - 1e-3);
            let bottom_overscan = (-slide_offset).max(0.0);
            let full_sheet_rect = Rect::from_min_size(
                pos2(screen.left(), screen.top() + slide_offset),
                vec2(screen.width(), screen.height() + bottom_overscan),
            );
            let visible_sheet = full_sheet_rect.intersect(screen);
            assert_eq!(visible_sheet, screen, "no bottom gap at raw={raw}");
            assert!((full_sheet_rect.bottom() - screen.bottom()).abs() < 1e-3);
        }
    }

    #[test]
    fn focus_panel_alpha_decays_smoothly_to_zero_without_mid_spring_snap() {
        assert!((focus_panel_alpha(1.0, false) - 1.0).abs() < 1e-5);
        let mid = focus_panel_alpha(0.5, false);
        assert!(mid > 0.35 && mid < 0.7, "expected smooth mid-close alpha, got {mid}");
        let near_end = focus_panel_alpha(0.15, false);
        assert!(near_end > 0.01 && near_end < mid, "expected gradual tail decay, got {near_end}");
        assert!(focus_panel_alpha(0.01, false) <= 1e-5);
    }

    #[test]
    fn focus_queue_overshoot_translates_only_the_panel_and_keeps_text_width_locked() {
        let classic = ClassicShell::new(None);
        let layout_at = |value, target| {
            let mut spring = Spring1D::new(value, SHEET_SLIDE);
            spring.set_target(target);
            focus_stage_layout(900.0, 600.0, &classic.theme.classic, &spring)
        };
        let open = layout_at(1.0, 1.0);
        let closed = layout_at(0.0, 0.0);
        assert!(closed.left_w > open.left_w);
        assert!(closed.art_dim > open.art_dim);
        assert!(closed.title_max_w > open.title_max_w);

        for (value, target) in [
            (0.0, 1.0),
            (0.25, 1.0),
            (0.75, 1.0),
            (0.75, 0.0),
            (0.011, 0.0),
        ] {
            assert_eq!(layout_at(value, target).title_max_w, open.title_max_w);
        }

        for value in [1.005, 1.01, 1.02] {
            let layout = layout_at(value, 1.0);
            assert_eq!(layout.left_w, open.left_w);
            assert_eq!(layout.art_dim, open.art_dim);
            assert_eq!(layout.top_pad, open.top_pad);
            assert_eq!(layout.gap_after_art, open.gap_after_art);
            assert_eq!(layout.panel_alpha, open.panel_alpha);
            assert_eq!(layout.right_w, open.right_w);
            assert_eq!(layout.title_max_w, open.title_max_w);
            let shift = open.right_left - layout.right_left;
            assert!(shift > 0.0);
            assert!((shift - (value - 1.0) * (closed.left_w - open.left_w)).abs() < 1e-4);
        }
    }

    #[test]
    fn focus_disc_runs_3_layer_motion_while_playing_and_settles_to_zero_idle_on_pause() {
        let mut state = FocusViewState::default();
        let mut moving = true;
        for _ in 0..90 {
            let (_poly, kind, m) = state.disc_motion.step(
                true,
                Some(42),
                false,
                M3eMotionPreset::Expressive,
                0.016,
            );
            moving = m;
            assert_eq!(kind, shapes::M3eShapeKind::Cookie9);
        }
        assert!(!moving, "calm playing must use shell ~30 FPS cadence, not high-freq repaint");
        let rot_playing = state.disc_motion.total_rotation_rad();
        assert!(rot_playing > 0.0);

        // Track change starts Phase 1 rotational wind-up BEFORE morphing, then fires SoftBurst at peak velocity.
        let (_poly, windup_kind, windup_moving) = state.disc_motion.step(
            true,
            Some(99),
            false,
            M3eMotionPreset::Expressive,
            0.05,
        );
        assert!(windup_moving);
        assert!(state.disc_motion.burst_active && state.disc_motion.windup_active);
        assert_eq!(windup_kind, shapes::M3eShapeKind::Cookie9);

        let mut next_kind = windup_kind;
        for _ in 0..6 {
            let (_poly, k, m) = state.disc_motion.step(
                true,
                Some(99),
                false,
                M3eMotionPreset::Expressive,
                0.05,
            );
            next_kind = k;
            assert!(m);
        }
        assert_eq!(next_kind, shapes::M3eShapeKind::SoftBurst);

        // Pausing settles back to Squircle, freezes rotation, and reports needs_repaint == false.
        let mut pause_moving = true;
        for _ in 0..90 {
            let (_poly, kind, m) = state.disc_motion.step(
                false,
                Some(99),
                false,
                M3eMotionPreset::Expressive,
                0.016,
            );
            pause_moving = m;
            assert_eq!(kind, shapes::M3eShapeKind::Squircle);
        }
        assert!(!pause_moving, "paused Focus Disc must settle to 0% idle");
        let rot_paused = state.disc_motion.total_rotation_rad();
        let (_poly, _, still_moving) = state.disc_motion.step(
            false,
            Some(99),
            false,
            M3eMotionPreset::Expressive,
            0.016,
        );
        assert!(!still_moving);
        assert_eq!(state.disc_motion.total_rotation_rad(), rot_paused);
    }

    #[test]
    fn focus_sheet_renders_all_three_bg_modes_with_opaque_sheet_and_bg_pill() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut row_drag = None;
        let mut volume_wheel = crate::ui::volume_wheel::VolumeWheel::default();
        let mut seek_wheel = crate::ui::seek_wheel::SeekWheel::default();
        let mut cache_storage = crate::cache::Storage::default();
        let mut wallpaper_backdrop = crate::ui::wallpaper::WallpaperBackdrop::default();
        let mut downloads = crate::ui::state::DownloadsUiState::default();
        let mut account = crate::ui::state::AccountUiState::default();
        let liked_ids = std::collections::HashSet::new();
        let history = Vec::new();
        let home_feed = crate::ui::state::HomeFeedState::default();
        let feed_state = crate::ui::state::FeedState::default();
        let explore_state = crate::ui::state::ExploreState::default();
        let search_state = crate::ui::state::SearchState::default();
        let state = bong::audio::AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 77,
                title: "Focus BG Test Track".into(),
                artist: "Bông".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/77".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 0,
            crossfade_style: bong::audio::CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };
        let app_pal = crate::ui::m3e::color::generate_palette(
            bong::config::DEFAULT_M3E_SEED,
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let art_pal = crate::ui::m3e::color::generate_palette(
            [220, 120, 60],
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));

        for mode in PlayerSurfaceBgMode::ALL {
            let mut classic = ClassicShell::new(None);
            classic.appearance.language = AppLanguage::En;
            classic.appearance.m3e.focus_bg_mode = mode;
            let mut focus_state = FocusViewState::default();
            let mut out = ClassicFrameOutput::default();
            let mut input = ClassicFrameInput {
                state: &state,
                account: &mut account,
                liked_ids: &liked_ids,
                liked_tracks: &[],
                history: &history,
                home_feed: &home_feed,
                feed_state: &feed_state,
                audio_level: 0.0,
                np_related_tracks: &[],
                np_artist_tracks: &[],
                np_related_loading: false,
                explore_state: &explore_state,
                search_state: &search_state,
                artist_page: None,
                playlist_page: None,
                is_searching: false,
                status_msg: "",
                error_msg: None,
                has_dismissable_error: false,
                ram: Default::default(),
                gpu_adapter_name: "",
                window_maximized: false,
                window_fullscreen: false,
                window_visible: true,
                window_minimized: false,
                theme_preset: crate::ui::classic::theme::ThemePreset::M3eTonal,
                wallpaper_path: None,
                wallpaper_backdrop: &mut wallpaper_backdrop,
                artwork: &mut artwork,
                row_drag: &mut row_drag,
                volume_wheel: &mut volume_wheel,
                seek_wheel: &mut seek_wheel,
                cache_storage: &mut cache_storage,
                data_dir: std::path::Path::new("."),
                downloads: &mut downloads,
            };
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(1.0),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_focus_sheet_overlay(
                        ctx,
                        &app_pal,
                        Some(&art_pal),
                        AppLanguage::En,
                        true,
                        &classic,
                        0.016,
                        1.0,
                        84.0,
                        &mut focus_state,
                        &mut input,
                        &mut out,
                    );
                },
            );
            let has_opaque_y0_sheet = full.shapes.iter().any(|cs| {
                fn walk(s: &egui::Shape) -> bool {
                    match s {
                        egui::Shape::Rect(rs)
                            if rs.rect.left() <= 1.0
                                && rs.rect.top() <= 0.5
                                && rs.rect.width() >= 1200.0
                                && rs.rect.height() >= 650.0
                                && rs.fill.a() == 255 =>
                        {
                            true
                        }
                        egui::Shape::Vec(v) => v.iter().any(walk),
                        _ => false,
                    }
                }
                walk(&cs.shape)
            });
            assert!(has_opaque_y0_sheet, "{mode:?}: expected opaque full-sheet base at y=0");
            let expected_pill = format!(
                "BG: {}",
                crate::ui::m3e::decor_system::bg_mode_short_label(AppLanguage::En, mode)
            );
            let has_pill = full.shapes.iter().any(|cs| {
                fn walk(s: &egui::Shape, needle: &str) -> bool {
                    match s {
                        egui::Shape::Text(t) => t.galley.job.text == needle,
                        egui::Shape::Vec(v) => v.iter().any(|x| walk(x, needle)),
                        _ => false,
                    }
                }
                walk(&cs.shape, &expected_pill)
            });
            assert!(has_pill, "{mode:?}: expected inline BG pill '{expected_pill}'");
        }
    }

    #[test]
    fn focus_top_left_controls_collapse_the_sheet() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let palette = crate::ui::m3e::color::generate_palette(
            bong::config::DEFAULT_M3E_SEED,
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let mut state = FocusViewState::default();
        let config = M3eConfig::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let top_bar = Rect::from_min_size(screen.min, vec2(screen.width(), TOP_BAR_H));
        let mut result = FocusViewOutput::default();
        let mut render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = FocusViewOutput::default();
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            render_focus_top_bar_strip(
                                ui,
                                top_bar,
                                &palette,
                                &config,
                                AppLanguage::En,
                                1.0,
                                &mut state,
                                &mut ClassicFrameOutput::default(),
                                &mut result,
                            );
                        });
                },
            )
        };
        let _ = render(Vec::new());
        let pos = pos2(action_island::SIDE_PAD + 19.0, TOP_BAR_H * 0.5);
        for pressed in [true, false] {
            let _ = render(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert!(result.close_requested);
    }

    #[test]
    fn focus_queue_paints_alpha_scaled_scroll_edge_fades_during_slide_in() {
        let ctx = egui::Context::default();
        let palette = super::super::color::generate_palette(
            [185, 216, 156],
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let classic = ClassicShell::new(None);
        let tracks: Vec<Track> = (0..12)
            .map(|i| Track {
                id: i + 1,
                title: format!("Track {i}"),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: String::new(),
                transcodings: Vec::new(),
            })
            .collect();
        let audio = bong::audio::AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: tracks.first().cloned(),
            loading_track: None,
            queue: tracks.into(),
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::audio::CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let liked_ids = std::collections::HashSet::new();
        let history = Vec::new();
        let explore_state = crate::ui::state::ExploreState::default();
        let search_state = crate::ui::state::SearchState::default();
        let feed_state = crate::ui::state::FeedState::default();
        let home_feed = crate::ui::state::HomeFeedState::default();
        let mut downloads = crate::ui::state::DownloadsUiState::default();
        let mut account = crate::ui::state::AccountUiState::default();
        let mut row_drag = None;
        let mut seek_wheel = crate::ui::seek_wheel::SeekWheel::default();
        let mut volume_wheel = crate::ui::volume_wheel::VolumeWheel::default();
        let mut cache_storage = crate::cache::Storage::default();
        let mut wp_backdrop = crate::ui::wallpaper::WallpaperBackdrop::default();
        let mut input = ClassicFrameInput {
            state: &audio,
            account: &mut account,
            liked_ids: &liked_ids,
            liked_tracks: &[],
            history: &history,
            home_feed: &home_feed,
            feed_state: &feed_state,
            audio_level: 0.0,
            np_related_tracks: &[],
            np_artist_tracks: &[],
            np_related_loading: false,
            explore_state: &explore_state,
            search_state: &search_state,
            artist_page: None,
            playlist_page: None,
            is_searching: false,
            status_msg: "",
            error_msg: None,
            has_dismissable_error: false,
            ram: Default::default(),
            gpu_adapter_name: "",
            window_maximized: false,
            window_fullscreen: false,
            window_visible: true,
            window_minimized: false,
            theme_preset: crate::ui::classic::theme::ThemePreset::M3eTonal,
            wallpaper_path: None,
            wallpaper_backdrop: &mut wp_backdrop,
            artwork: &mut artwork,
            row_drag: &mut row_drag,
            volume_wheel: &mut volume_wheel,
            seek_wheel: &mut seek_wheel,
            cache_storage: &mut cache_storage,
            data_dir: std::path::Path::new("."),
            downloads: &mut downloads,
        };
        let mut sw = ExpressiveSwitchState::default();
        let mut actions = ViewsActions::default();
        let mut drag_rm = None;
        let mut ext_url = None;
        let panel = Rect::from_min_size(pos2(20.0, 20.0), vec2(320.0, 260.0));
        let panel_alpha = 0.5_f32;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 320.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
                        let _ = render_m3e_queue_panel_body(
                            ui,
                            Id::new("test_focus_fade_list"),
                            "test_focus_fade_scroll",
                            panel,
                            &palette,
                            AppLanguage::En,
                            true,
                            M3eMotionPreset::Expressive,
                            24.0,
                            14.0,
                            4.0,
                            panel_alpha,
                            0.0,
                            true,
                            &classic,
                            &mut input,
                            &mut sw,
                            &mut actions,
                            &mut drag_rm,
                            &mut ext_url,
                        );
                    });
                });
            },
        );
        let expected_fade = unorm_tint(palette.surface_container_low, panel_alpha);
        let fade_mesh = out.shapes.iter().rev().find_map(|cs| match &cs.shape {
            egui::Shape::Mesh(m)
                if m.vertices.len() == 14 && m.vertices[12].color == Color32::TRANSPARENT =>
            {
                Some(m)
            }
            _ => None,
        });
        let mesh = fade_mesh.expect("Focus queue must paint edge fade when 0 < panel_alpha < 1");
        assert_eq!(mesh.vertices[0].color, expected_fade);
        assert_eq!(mesh.vertices[12].color, Color32::TRANSPARENT);
    }

    #[test]
    fn focus_option_a_card_header_switches_tabs_closes_and_uses_unified_related_list() {
        let ctx = egui::Context::default();
        let palette = super::super::color::generate_palette(
            [185, 216, 156],
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let classic = ClassicShell::new(None);
        let mk_track = |id, title: &str| Track {
            id,
            title: title.into(),
            artist: "Artist".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: String::new(),
            transcodings: Vec::new(),
        };
        let queue_tracks = vec![mk_track(1, "Q Track 1"), mk_track(2, "Q Track 2")];
        let related_tracks = vec![mk_track(10, "Rel Track A"), mk_track(11, "Rel Track B")];
        let audio = bong::audio::AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: queue_tracks.first().cloned(),
            loading_track: None,
            queue: queue_tracks.into(),
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::audio::CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let liked_ids = std::collections::HashSet::new();
        let history = Vec::new();
        let explore_state = crate::ui::state::ExploreState::default();
        let search_state = crate::ui::state::SearchState::default();
        let feed_state = crate::ui::state::FeedState::default();
        let home_feed = crate::ui::state::HomeFeedState::default();
        let mut downloads = crate::ui::state::DownloadsUiState::default();
        let mut account = crate::ui::state::AccountUiState::default();
        let mut row_drag = None;
        let mut seek_wheel = crate::ui::seek_wheel::SeekWheel::default();
        let mut volume_wheel = crate::ui::volume_wheel::VolumeWheel::default();
        let mut cache_storage = crate::cache::Storage::default();
        let mut wp_backdrop = crate::ui::wallpaper::WallpaperBackdrop::default();
        let mut focus_state = FocusViewState::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let mut out = ClassicFrameOutput::default();

        let find_text = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<egui::Pos2> {
            fn walk(s: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
                match s {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|x| walk(x, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        };

        let mut step = |focus_state: &mut FocusViewState, events: Vec<egui::Event>, time: f64| {
            let mut input = ClassicFrameInput {
                state: &audio,
                account: &mut account,
                liked_ids: &liked_ids,
                liked_tracks: &[],
                history: &history,
                home_feed: &home_feed,
                feed_state: &feed_state,
                audio_level: 0.0,
                np_related_tracks: &related_tracks,
                np_artist_tracks: &[],
                np_related_loading: false,
                explore_state: &explore_state,
                search_state: &search_state,
                artist_page: None,
                playlist_page: None,
                is_searching: false,
                status_msg: "",
                error_msg: None,
                has_dismissable_error: false,
                ram: Default::default(),
                gpu_adapter_name: "",
                window_maximized: false,
                window_fullscreen: false,
                window_visible: true,
                window_minimized: false,
                theme_preset: crate::ui::classic::theme::ThemePreset::M3eTonal,
                wallpaper_path: None,
                wallpaper_backdrop: &mut wp_backdrop,
                artwork: &mut artwork,
                row_drag: &mut row_drag,
                volume_wheel: &mut volume_wheel,
                seek_wheel: &mut seek_wheel,
                cache_storage: &mut cache_storage,
                data_dir: std::path::Path::new("."),
                downloads: &mut downloads,
            };
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_focus_sheet_overlay(
                        ctx,
                        &palette,
                        None,
                        AppLanguage::En,
                        true,
                        &classic,
                        0.016,
                        1.0,
                        84.0,
                        focus_state,
                        &mut input,
                        &mut out,
                    );
                },
            )
        };

        focus_state.up_next_spring.value = 1.04;
        let overshoot_frame = step(&mut focus_state, Vec::new(), 0.08);
        let overshoot = focus_state.up_next_spring.value;
        assert!(overshoot > 1.0);
        let overshoot_up_pt = find_text(&overshoot_frame.shapes, "Up Next (2)")
            .expect("Up Next tab during overshoot");
        assert_eq!(focus_panel_alpha(overshoot, true), 1.0);
        assert_eq!(focus_panel_alpha(-overshoot, false), 0.0);

        focus_state.up_next_spring.snap(1.0);
        let frame = step(&mut focus_state, Vec::new(), 0.1);
        let up_pt = find_text(&frame.shapes, "Up Next (2)").expect("Up Next (2) card tab");
        let rel_pt = find_text(&frame.shapes, "Related (2)").expect("Related (2) card tab");
        assert!(overshoot_up_pt.x < up_pt.x - 10.0, "the queue split must move past its resting position");
        assert!(up_pt.y > TOP_BAR_H, "Up Next tab must sit inside right card header, not top bar");
        assert!(rel_pt.y > TOP_BAR_H, "Related tab must sit inside right card header, not top bar");

        // Switch to Related and verify spring indicator glides smoothly and unified row renders.
        assert!((focus_state.panel_tab_spring_value() - 0.0).abs() < 0.01);
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let _ = step(
                &mut focus_state,
                vec![
                    egui::Event::PointerMoved(rel_pt),
                    egui::Event::PointerButton {
                        pos: rel_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                0.15 + i as f64 * 0.016,
            );
        }
        assert_eq!(focus_state.panel_tab, FocusPanelTab::Related);
        let mut rel_frame = step(&mut focus_state, Vec::new(), 0.2);
        for i in 1..=9 {
            rel_frame = step(&mut focus_state, Vec::new(), 0.2 + i as f64 * 0.016);
        }
        let mid_tab_t = focus_state.panel_tab_spring_value();
        assert!(
            mid_tab_t > 0.0 && mid_tab_t < 1.0,
            "expected smooth sliding tab spring transition, got {mid_tab_t}"
        );
        assert!(find_text(&rel_frame.shapes, "Rel Track A").is_some());
        for i in 0..60 {
            let _ = step(&mut focus_state, Vec::new(), 0.35 + i as f64 * 0.014);
        }
        assert!(
            (focus_state.panel_tab_spring_value() - 1.0).abs() < 0.02,
            "expected Related tab spring to settle at 1.0, got {}",
            focus_state.panel_tab_spring_value()
        );

        let studio_contours = rel_frame.shapes.iter().filter(|cs| {
            let egui::Shape::Mesh(mesh) = &cs.shape else { return false; };
            let bounds = mesh.calc_bounds();
            bounds.center().x > screen.width() * 0.65
                && bounds.top() >= 0.0
                && bounds.bottom() < TOP_BAR_H
                && bounds.width() < 18.0
                && mesh.vertices.iter().any(|v| v.color == palette.on_surface)
                && mesh.texture_id == egui::TextureId::default()
        }).count();
        assert_eq!(studio_contours, 0, "Focus Sheet has no Action Island contours");

        // Close button inside right card header closes panel.
        let close_pt = pos2(screen.right() - 28.0 - 14.0 - 14.0, rel_pt.y);
        let _ = step(&mut focus_state, vec![egui::Event::PointerMoved(close_pt)], 1.25);
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let _ = step(
                &mut focus_state,
                vec![egui::Event::PointerButton {
                    pos: close_pt,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
                1.28 + i as f64 * 0.016,
            );
        }
        assert!(!focus_state.up_next_open, "card header close button must close right panel");
    }

    #[test]
    fn focus_bg_decor_popover_uses_popover_and_menu_layer_above_window_chrome() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let classic = ClassicShell::new(None);
        let palette = crate::ui::m3e::color::generate_palette(
            crate::ui::m3e::color::DEFAULT_M3E_SEED,
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let track = Track {
            id: 1,
            title: "Layer Test Song".into(),
            artist: "Artist".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: String::new(),
            transcodings: Vec::new(),
        };
        let audio = bong::audio::AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(track.clone()),
            loading_track: None,
            queue: vec![track].into(),
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::audio::CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };
        let mut focus_state = FocusViewState {
            bg_popover_open: true,
            ..Default::default()
        };
        let liked_ids = std::collections::HashSet::new();
        let history = Vec::new();
        let explore_state = crate::ui::state::ExploreState::default();
        let search_state = crate::ui::state::SearchState::default();
        let feed_state = crate::ui::state::FeedState::default();
        let home_feed = crate::ui::state::HomeFeedState::default();
        let mut downloads = crate::ui::state::DownloadsUiState::default();
        let mut account = crate::ui::state::AccountUiState::default();
        let mut row_drag = None;
        let mut seek_wheel = crate::ui::seek_wheel::SeekWheel::default();
        let mut volume_wheel = crate::ui::volume_wheel::VolumeWheel::default();
        let mut cache_storage = crate::cache::Storage::default();
        let mut wp_backdrop = crate::ui::wallpaper::WallpaperBackdrop::default();
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));

        let mut layer_order = None;
        let mut input = ClassicFrameInput {
            state: &audio,
            account: &mut account,
            liked_ids: &liked_ids,
            liked_tracks: &[],
            history: &history,
            home_feed: &home_feed,
            feed_state: &feed_state,
            audio_level: 0.0,
            np_related_tracks: &[],
            np_artist_tracks: &[],
            np_related_loading: false,
            explore_state: &explore_state,
            search_state: &search_state,
            artist_page: None,
            playlist_page: None,
            is_searching: false,
            status_msg: "",
            error_msg: None,
            has_dismissable_error: false,
            ram: Default::default(),
            gpu_adapter_name: "",
            window_maximized: false,
            window_fullscreen: false,
            window_visible: true,
            window_minimized: false,
            theme_preset: crate::ui::classic::theme::ThemePreset::M3eTonal,
            wallpaper_path: None,
            wallpaper_backdrop: &mut wp_backdrop,
            artwork: &mut artwork,
            row_drag: &mut row_drag,
            volume_wheel: &mut volume_wheel,
            seek_wheel: &mut seek_wheel,
            cache_storage: &mut cache_storage,
            data_dir: std::path::Path::new("."),
            downloads: &mut downloads,
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.1),
                ..Default::default()
            },
            |ctx| {
                let mut out = ClassicFrameOutput::default();
                let _ = render_focus_sheet_overlay(
                    ctx,
                    &palette,
                    None,
                    AppLanguage::En,
                    true,
                    &classic,
                    0.016,
                    1.0,
                    96.0,
                    &mut focus_state,
                    &mut input,
                    &mut out,
                );
                let pop_id = Id::new("m3e_focus_bg_decor_popover");
                layer_order = ctx.memory(|m| {
                    m.areas()
                        .visible_layer_ids()
                        .into_iter()
                        .find(|lid| lid.id == pop_id)
                        .map(|lid| lid.order)
                });
            },
        );

        assert_eq!(
            layer_order,
            Some(egui::Order::Tooltip),
            "m3e_focus_bg_decor_popover must use M3eLayer::PopoverAndMenu (Order::Tooltip)"
        );
        assert!(
            M3eLayer::PopoverAndMenu.order() > M3eLayer::WindowChrome.order(),
            "PopoverAndMenu must sit above WindowChrome"
        );
    }
}
