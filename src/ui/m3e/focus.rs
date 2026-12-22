//! Material 3 Expressive (M3E) Focus View & shared Up Next queue body (Wave UI-2a / UI-2b).
//!
//! - Top Bar (`v` collapse, draggable titlebar, subtle Studio gear, Window Controls)
//! - Main Split Stage (Left: centered artwork + title/artist, Right: Autoplay similar + Up Next)
//! - Uses the shared persistent bottom player bar rendered by `shell.rs`
//! - Strictly D3D11 UNORM-safe (`unorm_*`), zero blur, zero-idle settle (`needs_repaint == false`).

use bong::config::{AppLanguage, M3eMotionPreset};
use bong::models::Track;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Painter, Rect,
    Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell, icons};
use crate::ui::color::{unorm_black, unorm_tint};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    ExpressiveSwitchState, concentric_corner_radius, concentric_radius, m3e_expressive_switch,
    m3e_pill_action_button, m3e_state_layer_alpha, m3e_vertical_scroll,
};
use crate::ui::m3e::motion::{FAST_SPATIAL, PANEL_SLIDE, Spring1D, SpringSpec};
use crate::ui::m3e::shapes;
use crate::ui::row_drag::{self, Rows};
use crate::ui::state::{ViewsActions, format_duration_ms};
use crate::ui::window_frame::handle_drag_response;

use super::shell::{
    TOP_BAR_H, WindowCtrlKind, card_corner_radius, font_body, font_display, font_medium,
    font_semibold, render_m3e_track_context_menu, render_window_ctrl_button,
};

pub const FOCUS_BOTTOM_BAR_H: f32 = 84.0;
pub const QUEUE_SCROLLBAR_GUTTER_PX: f32 = 14.0;
const QUEUE_ROW_H: f32 = 52.0;
const QUEUE_ROW_GAP: f32 = 4.0;

pub struct FocusViewState {
    auto_vibe_switch: ExpressiveSwitchState,
    art_hover_spring: Spring1D,
    pub up_next_spring: Spring1D,
    pub up_next_open: bool,
}

impl Default for FocusViewState {
    fn default() -> Self {
        Self {
            auto_vibe_switch: ExpressiveSwitchState::default(),
            art_hover_spring: Spring1D::new(0.0, FAST_SPATIAL),
            up_next_spring: Spring1D::new(1.0, PANEL_SLIDE),
            up_next_open: true,
        }
    }
}

impl FocusViewState {
    pub(super) fn set_up_next_open_snapped(&mut self, open: bool) {
        self.up_next_open = open;
        self.up_next_spring.snap(if open { 1.0 } else { 0.0 });
    }
}

/// Paints a UNORM-safe 4-vertex vertical linear fade gradient (`color -> TRANSPARENT` when
/// `fade_top`, or `TRANSPARENT -> color` when `!fade_top`). Zero Kawase blur.
pub fn paint_vertical_edge_fade(painter: &Painter, rect: Rect, color: Color32, fade_top: bool) {
    if !rect.is_positive() || color == Color32::TRANSPARENT {
        return;
    }
    let (top_col, bot_col) = if fade_top {
        (color, Color32::TRANSPARENT)
    } else {
        (Color32::TRANSPARENT, color)
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_col);
    mesh.colored_vertex(rect.right_top(), top_col);
    mesh.colored_vertex(rect.right_bottom(), bot_col);
    mesh.colored_vertex(rect.left_bottom(), bot_col);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

#[derive(Default)]
pub struct FocusViewOutput {
    pub close_requested: bool,
    pub toggle_settings: bool,
    pub needs_repaint: bool,
    pub drag_remove_queue: Option<(usize, u64)>,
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
    classic: &ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    auto_vibe_switch: &mut ExpressiveSwitchState,
    actions: &mut ViewsActions,
    drag_remove_queue: &mut Option<(usize, u64)>,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    let inner_r = concentric_corner_radius(outer_radius, outer_pad);
    let inner_radius_px = concentric_radius(outer_radius, outer_pad);

    // 1) Slim inline Autoplay similar songs row (zero outer card fill).
    let auto_on = input.state.auto_radio_enabled;
    let autoplay_w = (ui.available_width() - QUEUE_SCROLLBAR_GUTTER_PX).max(60.0);
    ui.allocate_ui_with_layout(
        vec2(autoplay_w, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                RichText::new(i18n::m3e_text(lang, M3eTextKey::AutoplaySimilar))
                    .font(font_medium(ui.ctx(), 12.5))
                    .color(palette.on_surface_variant),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (sw_resp, sw_rep) =
                    m3e_expressive_switch(ui, auto_on, palette, motion, auto_vibe_switch);
                needs_repaint |= sw_rep;
                if sw_resp.clicked() {
                    actions.set_auto_radio_enabled = Some(!auto_on);
                }
            });
        },
    );

    ui.add_space(6.0);

    // 2) Bounded scrollable Up Next list strictly clipped inside remaining vertical space.
    if input.state.queue.is_empty() {
        let box_rect = Frame::new()
            .fill(unorm_tint(palette.surface_container, 0.65))
            .corner_radius(inner_r)
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::m3e_text(lang, M3eTextKey::EmptyQueue))
                        .font(font_body(ui.ctx(), 13.0))
                        .color(palette.on_surface_variant),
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
        if let Some((gap, track)) = row_drag::receive(ui, input.row_drag, list_id, rows) {
            actions.insert_queue_at = Some((gap, track));
        }
        return needs_repaint;
    }

    let avail_rect = ui.available_rect_before_wrap();
    // Keep scroll viewport and edge fades strictly above the rounded bottom card corners.
    let bottom_corner_inset =
        (outer_radius - outer_pad).max(0.0).min((avail_rect.height() - 40.0).max(0.0));
    let scroll_h = (avail_rect.height() - bottom_corner_inset).max(40.0);
    let scroll_w = avail_rect.width().max(60.0);
    let scroll_bounds = Rect::from_min_size(avail_rect.min, vec2(scroll_w, scroll_h));
    let drag_theme = m3e_drag_theme(&classic.theme, palette, is_dark);

    ui.allocate_ui_with_layout(
        scroll_bounds.size(),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_clip_rect(scroll_bounds.intersect(ui.clip_rect()));
            let scroll_out = m3e_vertical_scroll(ui, scroll_id, false, |ui| {
                ui.spacing_mut().item_spacing.y = QUEUE_ROW_GAP;
                let row_w = (ui.available_width() - QUEUE_SCROLLBAR_GUTTER_PX).max(60.0);
                let list_top = ui.cursor().min.y;
                let queue_len = input.state.queue.len();

                for (idx, track) in input.state.queue.iter().enumerate() {
                        let is_active = input.state.queue_index == Some(idx);
                        ui.scope(|ui| {
                            row_drag::grip(ui, input.row_drag, list_id, idx, track, QUEUE_ROW_H);

                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());

                            let remove_rect = if !is_active {
                                Some(Rect::from_center_size(
                                    pos2(row_rect.right() - 18.0, row_rect.center().y),
                                    vec2(24.0, 24.0),
                                ))
                            } else {
                                None
                            };
                            let click_rect = match remove_rect {
                                Some(rr) => Rect::from_min_max(
                                    row_rect.min,
                                    pos2(
                                        (rr.left() - 4.0).max(row_rect.left() + 12.0),
                                        row_rect.bottom(),
                                    ),
                                ),
                                None => row_rect,
                            };

                            let row_resp = ui
                                .interact(
                                    click_rect,
                                    ui.id().with((list_id, "row", idx)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            let remove_resp = remove_rect.map(|rr| {
                                ui.interact(rr, ui.id().with((list_id, "rm", idx)), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                            });
                            if remove_resp.as_ref().is_some_and(Response::clicked) {
                                actions.remove_queue_index = Some(idx);
                            }

                            let row_hovered = row_resp.hovered()
                                || remove_resp.as_ref().is_some_and(Response::hovered);
                            let row_alpha = crate::ui::classic::queue::queue_row_dissolve_alpha(
                                row_rect.top(),
                                QUEUE_ROW_H,
                                scroll_bounds.bottom(),
                            );

                            let artist_clicked = paint_m3e_queue_row(
                                ui,
                                list_id,
                                idx,
                                row_rect,
                                inner_radius_px,
                                row_alpha,
                                track,
                                is_active,
                                input.state.is_playing,
                                row_hovered,
                                remove_rect,
                                remove_resp.as_ref(),
                                input.artwork,
                                palette,
                            );

                            let menu_active = render_m3e_track_context_menu(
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
                            );
                            if artist_clicked {
                                actions.open_artist_by_name =
                                    Some((track.artist.clone(), track.permalink_url.clone()));
                            } else if row_resp.clicked() && !menu_active {
                                if is_active {
                                    actions.toggle_pause = true;
                                } else {
                                    actions.play_queue_index = Some(idx);
                                }
                            }
                        });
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
                    ui.add_space(16.0);
                });

            let fade_w = (scroll_bounds.width() - QUEUE_SCROLLBAR_GUTTER_PX).max(40.0);
            let fade_bounds = Rect::from_min_size(scroll_bounds.min, vec2(fade_w, scroll_bounds.height()));
            let fade_painter = ui.painter().with_clip_rect(fade_bounds.intersect(ui.clip_rect()));
            if scroll_out.state.offset.y > 1.0 {
                let top_h = 18.0_f32.min(fade_bounds.height());
                let top_fade = Rect::from_min_size(fade_bounds.min, vec2(fade_bounds.width(), top_h));
                paint_vertical_edge_fade(&fade_painter, top_fade, palette.surface_container_low, true);
            }
            if scroll_out.state.offset.y + scroll_bounds.height() < scroll_out.content_size.y - 1.0
            {
                let bot_h = 22.0_f32.min(fade_bounds.height());
                let bot_fade = Rect::from_min_size(
                    pos2(fade_bounds.left(), fade_bounds.bottom() - bot_h),
                    vec2(fade_bounds.width(), bot_h),
                );
                paint_vertical_edge_fade(
                    &fade_painter,
                    bot_fade,
                    palette.surface_container_low,
                    false,
                );
            }
        },
    );

    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn paint_m3e_queue_row(
    ui: &mut Ui,
    list_id: Id,
    idx: usize,
    row_rect: Rect,
    row_radius_px: f32,
    row_alpha: f32,
    track: &Track,
    is_active: bool,
    is_playing: bool,
    row_hovered: bool,
    remove_rect: Option<Rect>,
    remove_resp: Option<&Response>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) -> bool {
    let row_alpha = row_alpha.clamp(0.0, 1.0);
    if !ui.is_rect_visible(row_rect) || row_alpha <= 0.01 {
        return false;
    }

    let rounding = super::controls::corner_u8(row_radius_px);
    let row_bg = if is_active {
        unorm_tint(palette.secondary_container, row_alpha)
    } else if row_hovered {
        unorm_tint(palette.on_surface, 0.08 * row_alpha)
    } else {
        Color32::TRANSPARENT
    };
    if row_bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(row_rect, rounding, row_bg);
    }

    let title_fg = unorm_tint(
        if is_active {
            palette.on_secondary_container
        } else {
            palette.on_surface
        },
        row_alpha,
    );
    let sub_fg = unorm_tint(
        if is_active {
            palette.on_secondary_container
        } else {
            palette.on_surface_variant
        },
        row_alpha,
    );

    let thumb_rect = Rect::from_center_size(
        pos2(row_rect.left() + 26.0, row_rect.center().y),
        vec2(40.0, 40.0),
    );
    let thumb_rounding = concentric_corner_radius(row_radius_px, 6.0);
    let tex_id = track
        .artwork_url
        .as_deref()
        .and_then(|u| artwork.get_or_request(ui.ctx(), u));
    shapes::paint_rounded_artwork(
        ui.painter(),
        thumb_rect,
        thumb_rounding,
        tex_id,
        unorm_tint(palette.surface_container_highest, row_alpha),
        unorm_tint(Color32::WHITE, row_alpha),
    );
    if tex_id.is_none() {
        vector::paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            thumb_rect.center(),
            15.0,
            unorm_tint(palette.on_surface_variant, row_alpha),
        );
    }

    if is_active {
        ui.painter()
            .rect_filled(thumb_rect, thumb_rounding, unorm_black(0.45 * row_alpha));
        if is_playing {
            icons::paint_equalizer_bars(
                ui,
                list_id.with(("eq", idx)),
                thumb_rect.shrink(9.0),
                true,
            );
        } else {
            vector::paint_icon(
                ui.painter(),
                IconKey::MusicNote,
                thumb_rect.center(),
                15.0,
                unorm_tint(Color32::WHITE, row_alpha),
            );
        }
    }

    let show_remove = row_hovered && !is_active;
    let dur_right = row_rect.right() - 12.0;
    let right_slot_left = if show_remove {
        if let (Some(rr), Some(r_resp)) = (remove_rect, remove_resp) {
            if r_resp.hovered() {
                ui.painter().circle_filled(
                    rr.center(),
                    11.0,
                    unorm_tint(palette.on_surface, 0.10 * row_alpha),
                );
            }
            vector::paint_icon(
                ui.painter(),
                IconKey::Close,
                rr.center(),
                10.5,
                unorm_tint(palette.on_surface_variant, row_alpha),
            );
            rr.left() - 6.0
        } else {
            dur_right - 28.0
        }
    } else {
        let dur_str = format_duration_ms(track.duration_ms);
        let dur_galley = ui.painter().layout_no_wrap(
            dur_str,
            super::controls::font_mono_bold(ui.ctx(), 11.5),
            sub_fg,
        );
        let dur_x = (dur_right - dur_galley.size().x).max(thumb_rect.right() + 40.0);
        ui.painter().galley(
            pos2(dur_x, row_rect.center().y - dur_galley.size().y * 0.5),
            dur_galley,
            sub_fg,
        );
        dur_x - 10.0
    };

    let text_left = thumb_rect.right() + 12.0;
    let text_right = right_slot_left.max(text_left + 16.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 5.0),
        pos2(text_right, row_rect.bottom() - 5.0),
    );
    let mut artist_clicked = false;
    crate::ui::classic::queue::child_no_advance(
        ui,
        UiBuilder::new()
            .id_salt((list_id, "txt", idx))
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(&track.title)
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(title_fg),
                )
                .truncate()
                .selectable(false),
            );
            let art_resp = ui
                .add(
                    egui::Label::new(
                        RichText::new(&track.artist)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(sub_fg),
                    )
                    .truncate()
                    .selectable(false)
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if art_resp.clicked() {
                artist_clicked = true;
            }
        },
    );
    artist_clicked
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn render_focus_view(
    ctx: &egui::Context,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    dt: f32,
    focus_t: f32,
    settings_open: bool,
    focus_state: &mut FocusViewState,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
) -> FocusViewOutput {
    render_focus_sheet_overlay(
        ctx,
        palette,
        lang,
        is_dark,
        classic,
        dt,
        focus_t,
        FOCUS_BOTTOM_BAR_H,
        false,
        settings_open,
        focus_state,
        input,
        out,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_focus_top_bar_strip(
    ui: &mut Ui,
    top_bar_rect: Rect,
    palette: &M3ePalette,
    lang: AppLanguage,
    focus_t: f32,
    settings_open: bool,
    track: Option<&Track>,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
    focus_out: &mut FocusViewOutput,
) {
    let bg_drag_resp = ui.interact(
        top_bar_rect,
        ui.id().with("m3e_focus_top_bar_bg_drag"),
        Sense::click_and_drag(),
    );
    let ctrl_alpha = crate::ui::classic::now_playing::np_ctrl_alpha(focus_t);
    let island_fill = unorm_tint(palette.surface_container_low, 0.88);
    let pill_r = CornerRadius::same(23);
    let side_pad = 14.0_f32;
    let island_h = 46.0_f32;
    let island_top = top_bar_rect.center().y - island_h * 0.5;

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

    // Top-right action island: `[⋯?] [Studio] | [Min] [Max] [Close]`.
    let right_island_w = if track.is_some() { 208.0 } else { 166.0 };
    let right_rect = Rect::from_min_size(
        pos2(
            (top_bar_rect.right() - side_pad - right_island_w).max(collapse_rect.right() + 10.0),
            island_top,
        ),
        vec2(right_island_w, island_h),
    );
    crate::ui::classic::queue::child_no_advance(
        ui,
        UiBuilder::new()
            .id_salt("m3e_focus_right_island")
            .max_rect(right_rect)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            Frame::new()
                .fill(island_fill)
                .corner_radius(pill_r)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2((right_rect.width() - 20.0).max(20.0), 36.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            if let Some(active_track) = track {
                                let (more_r, more_resp) = ui.allocate_exact_size(
                                    vec2(36.0, 36.0),
                                    if ctrl_alpha > 0.05 {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                );
                                let more_resp = if ctrl_alpha > 0.05 {
                                    more_resp
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(i18n::tr(
                                            lang,
                                            "Tùy chọn bài hát",
                                            "Track actions",
                                        ))
                                } else {
                                    more_resp
                                };
                                if ctrl_alpha > 0.01 {
                                    let more_state = m3e_state_layer_alpha(&more_resp);
                                    if more_state > 0.0 && ctrl_alpha > 0.05 {
                                        ui.painter().circle_filled(
                                            more_r.center(),
                                            18.0,
                                            unorm_tint(palette.on_surface, more_state * ctrl_alpha),
                                        );
                                    }
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::MoreHoriz,
                                        more_r.center(),
                                        18.0,
                                        unorm_tint(palette.on_surface_variant, ctrl_alpha),
                                    );
                                }
                                let toggle_pos = if ctrl_alpha > 0.05 && more_resp.clicked() {
                                    Some(pos2(
                                        (more_r.right() - 216.0).max(8.0),
                                        more_r.bottom() + 6.0,
                                    ))
                                } else {
                                    None
                                };
                                let _ = render_m3e_track_context_menu(
                                    ui.ctx(),
                                    ui.id().with(("m3e_focus_top_track_menu", active_track.id)),
                                    &more_resp,
                                    toggle_pos,
                                    active_track,
                                    palette,
                                    lang,
                                    input.liked_ids,
                                    input.downloads,
                                    &mut out.view_actions,
                                    &mut out.player_actions.open_external_url,
                                );
                                if out.view_actions.open_artist_by_name.is_some() {
                                    focus_out.close_requested = true;
                                }
                            }

                            let (st_r, st_resp) =
                                ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                            let st_resp = st_resp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(i18n::m3e_text(lang, M3eTextKey::M3eSettings));
                            let st_state = m3e_state_layer_alpha(&st_resp);
                            if settings_open {
                                ui.painter().circle_filled(
                                    st_r.center(),
                                    18.0,
                                    palette.primary_container,
                                );
                            }
                            if st_state > 0.0 {
                                let ink = if settings_open {
                                    palette.on_primary_container
                                } else {
                                    palette.on_surface
                                };
                                ui.painter().circle_filled(
                                    st_r.center(),
                                    18.0,
                                    unorm_tint(ink, st_state),
                                );
                            }
                            vector::paint_icon(
                                ui.painter(),
                                IconKey::Gear,
                                st_r.center(),
                                16.0,
                                if settings_open {
                                    palette.on_primary_container
                                } else {
                                    palette.on_surface_variant
                                },
                            );
                            if st_resp.clicked() {
                                focus_out.toggle_settings = true;
                            }

                            let (div_r, _) = ui.allocate_exact_size(vec2(2.0, 20.0), Sense::empty());
                            ui.painter().line_segment(
                                [
                                    pos2(div_r.center().x, div_r.top() + 2.0),
                                    pos2(div_r.center().x, div_r.bottom() - 2.0),
                                ],
                                Stroke::new(1.0_f32, unorm_tint(palette.outline_variant, 0.45)),
                            );

                            render_window_ctrl_button(
                                ui,
                                palette,
                                WindowCtrlKind::Minimize,
                                input.window_maximized,
                                input.window_fullscreen,
                                &mut out.win_actions,
                            );
                            render_window_ctrl_button(
                                ui,
                                palette,
                                WindowCtrlKind::Maximize,
                                input.window_maximized,
                                input.window_fullscreen,
                                &mut out.win_actions,
                            );
                            render_window_ctrl_button(
                                ui,
                                palette,
                                WindowCtrlKind::Close,
                                input.window_maximized,
                                input.window_fullscreen,
                                &mut out.win_actions,
                            );
                        },
                    );
                });
        },
    );

    let pointer_in_island = bg_drag_resp
        .interact_pointer_pos()
        .is_some_and(|p| collapse_rect.contains(p) || right_rect.contains(p));
    if !pointer_in_island {
        handle_drag_response(&bg_drag_resp, &mut out.win_actions);
    }
}

#[inline]
pub(super) fn focus_unified_y_offset(screen_h: f32, focus_t: f32) -> f32 {
    screen_h.max(0.0) * (1.0 - focus_t.clamp(0.0, 1.0))
}

/// Single unified 1-layer opaque vertical slide-up / slide-down Focus View sheet starting at `y = 0`
/// (`[screen.top(), screen.bottom() - bottom_inset]`) so there is zero `TOP_BAR_H` seam while the
/// Bottom Player Bar and `Order::Foreground` Settings Drawer remain topmost and clickable.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_focus_sheet_overlay(
    ctx: &egui::Context,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    dt: f32,
    focus_t: f32,
    bottom_inset: f32,
    unified_with_bottom_bar: bool,
    settings_open: bool,
    focus_state: &mut FocusViewState,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
) -> FocusViewOutput {
    let t = focus_t.clamp(0.0, 1.0);
    if t <= 0.005 {
        return FocusViewOutput::default();
    }
    let screen = ctx.screen_rect();
    let top = screen.top();
    let stage_bottom = (screen.bottom() - bottom_inset.max(0.0)).max(top + 120.0);
    let stage_h = (stage_bottom - top).max(120.0);
    let bounds = if unified_with_bottom_bar {
        screen
    } else {
        Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), stage_bottom))
    };
    if !bounds.is_positive() {
        return FocusViewOutput::default();
    }
    let slide_offset = if unified_with_bottom_bar {
        focus_unified_y_offset(screen.height(), t)
    } else {
        stage_h * (1.0 - t)
    };
    let sheet_rect = Rect::from_min_size(
        pos2(screen.left(), top + slide_offset),
        vec2(bounds.width().max(320.0), stage_h),
    );
    let visible_sheet = sheet_rect.intersect(bounds);
    if !visible_sheet.is_positive() {
        return FocusViewOutput::default();
    }

    let track = input
        .state
        .active_track
        .as_ref()
        .or(input.state.loading_track.as_ref())
        .cloned();
    let motion = classic.appearance.m3e.motion_preset;
    let card_r = card_corner_radius(&classic.appearance.m3e);
    let mut focus_out = FocusViewOutput::default();
    let interactive = t > 0.05;

    // Register Focus Sheet as a proper `egui::Area` on `Order::Middle` so `layer_id_at`
    // resolves to this layer and child `ScrollArea`s receive mouse-wheel scroll deltas.
    egui::Area::new(Id::new("m3e_focus_sheet_overlay"))
        .order(egui::Order::Middle)
        .movable(false)
        .fade_in(false)
        .fixed_pos(visible_sheet.min)
        .default_size(visible_sheet.size())
        .constrain_to(visible_sheet)
        .show(ctx, |ui| {
            ui.set_min_size(visible_sheet.size());
            ui.set_max_size(visible_sheet.size());
            ui.set_clip_rect(visible_sheet);
            ui.painter()
                .rect_filled(visible_sheet, CornerRadius::ZERO, palette.surface);
            // Block pointer clicks only over the visible portion above the bottom player bar.
            let _ = ui.interact(
                visible_sheet,
                ui.id().with("m3e_focus_sheet_bg_block"),
                Sense::click(),
            );

            let top_bar_rect =
                Rect::from_min_size(sheet_rect.min, vec2(sheet_rect.width(), TOP_BAR_H));
            crate::ui::classic::queue::child_no_advance(
                ui,
                UiBuilder::new()
                    .id_salt("m3e_focus_top_bar")
                    .max_rect(top_bar_rect),
                |ui| {
                    ui.set_clip_rect(visible_sheet.intersect(ui.clip_rect()));
                    render_focus_top_bar_strip(
                        ui,
                        top_bar_rect,
                        palette,
                        lang,
                        t,
                        settings_open,
                        track.as_ref(),
                        input,
                        out,
                        &mut focus_out,
                    );
                },
            );

            let stage_rect = Rect::from_min_max(
                pos2(sheet_rect.left(), top_bar_rect.bottom()),
                sheet_rect.max,
            );
            if stage_rect.is_positive() {
                crate::ui::classic::queue::child_no_advance(
                    ui,
                    UiBuilder::new()
                        .id_salt("m3e_focus_sheet_stage")
                        .max_rect(stage_rect),
                    |ui| {
                        ui.set_clip_rect(visible_sheet.intersect(ui.clip_rect()));
                        render_focus_stage(
                            ui,
                            palette,
                            lang,
                            is_dark,
                            classic,
                            dt,
                            1.0,
                            interactive,
                            motion,
                            card_r,
                            track.as_ref(),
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

#[allow(clippy::too_many_arguments)]
fn render_focus_stage(
    ui: &mut Ui,
    palette: &M3ePalette,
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
            let gap = 24.0;

            focus_state.up_next_spring.set_spec(PANEL_SLIDE);
            focus_state
                .up_next_spring
                .set_target(if focus_state.up_next_open { 1.0 } else { 0.0 });
            focus_out.needs_repaint |= focus_state.up_next_spring.step(dt);
            let p = focus_state.up_next_spring.value.clamp(0.0, 1.0);

            let open_left_w = ((w - gap) * 0.47).floor().max(180.0);
            let left_w = w + (open_left_w - w) * p;
            let left_rect = Rect::from_min_size(stage.min, vec2(left_w, h));
            let panel_vis =
                crate::ui::classic::now_playing::np_panel_visibility(p, focus_state.up_next_open);
            let right_rect = (panel_vis > 0.01).then(|| {
                let right_left = stage.left() + left_w + gap;
                let right_w = (stage.right() - right_left).max(180.0);
                Rect::from_min_size(pos2(right_left, stage.top()), vec2(right_w, h))
            });

            // Left stage: large centered artwork + title + artist.
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_focus_stage_left")
                    .max_rect(left_rect),
                |ui| {
                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    let stage_layout =
                        crate::ui::classic::now_playing::compute_now_playing_stage_layout(
                            left_w,
                            h,
                            &classic.theme.classic,
                            false,
                        );
                    let art_dim = stage_layout.art_dim;
                    let top_pad = stage_layout.top_pad;
                    let gap_after_art = stage_layout.gap_after_art;
                    ui.vertical_centered(|ui| {
                        ui.add_space(top_pad);
                        let (art_base, art_resp) = ui.allocate_exact_size(
                            Vec2::splat(art_dim),
                            if interactive { Sense::click() } else { Sense::hover() },
                        );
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
                                .set_target(if art_resp.hovered() { 1.0 } else { 0.0 });
                            focus_out.needs_repaint |= focus_state.art_hover_spring.step(dt);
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
                                shapes::M3eShapeKind::Squircle.polygon(),
                                None,
                                unorm_black(0.28 * vis_t),
                                Color32::WHITE,
                            );
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                art_rect,
                                shapes::M3eShapeKind::Squircle.polygon(),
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
                        let title_w = (left_w - 24.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            vec2(title_w, 34.0),
                            Layout::top_down(Align::Center),
                            |ui| {
                                ui.set_max_width(title_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title_text)
                                            .font(font_display(ui.ctx(), 24.0))
                                            .color(unorm_tint(palette.on_surface, vis_t)),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                        if let Some(t) = track {
                            let art_lbl = ui.add(
                                egui::Label::new(
                                    RichText::new(&t.artist)
                                        .font(font_medium(ui.ctx(), 15.0))
                                        .color(unorm_tint(palette.on_surface_variant, vis_t)),
                                )
                                .truncate()
                                .sense(if interactive {
                                    Sense::click()
                                } else {
                                    Sense::hover()
                                }),
                            );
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

            // Right stage: tonal Up Next card with Autoplay similar + scrollable queue.
            if let Some(right_rect) = right_rect {
                let outer_r_px = f32::from(card_r.nw);
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_focus_stage_right")
                        .max_rect(right_rect),
                    |ui| {
                        ui.set_clip_rect(right_rect.intersect(stage).intersect(ui.clip_rect()));
                        Frame::new()
                            .fill(palette.surface_container_low)
                            .corner_radius(card_r)
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                let card_inner_w = (right_rect.width() - 28.0).max(120.0);
                                let card_inner_h = (right_rect.height() - 28.0).max(120.0);
                                ui.set_min_size(vec2(card_inner_w, card_inner_h));
                                ui.set_max_size(vec2(card_inner_w, card_inner_h));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} ({})",
                                            i18n::m3e_text(lang, M3eTextKey::WidgetUpNext),
                                            input.state.queue.len()
                                        ))
                                        .font(font_semibold(ui.ctx(), 15.5))
                                        .color(unorm_tint(palette.on_surface, vis_t)),
                                    );
                                    if !input.state.queue.is_empty() {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if m3e_pill_action_button(
                                                    ui,
                                                    i18n::m3e_text(lang, M3eTextKey::ClearQueue),
                                                    false,
                                                    palette.secondary_container,
                                                    palette.on_secondary_container,
                                                    palette.surface_container_high,
                                                    palette.on_surface_variant,
                                                    26.0,
                                                )
                                                .clicked()
                                                {
                                                    out.view_actions.clear_queue = true;
                                                }
                                            },
                                        );
                                    }
                                });
                                ui.add_space(6.0);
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
                                    classic,
                                    input,
                                    &mut focus_state.auto_vibe_switch,
                                    &mut out.view_actions,
                                    &mut focus_out.drag_remove_queue,
                                    &mut out.player_actions.open_external_url,
                                );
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
    use super::*;

    #[test]
    fn focus_view_state_up_next_spring_defaults_and_snaps() {
        let mut state = FocusViewState::default();
        assert_eq!(state.up_next_spring.spec, PANEL_SLIDE);
        assert!(state.up_next_open);
        assert!((state.up_next_spring.value - 1.0).abs() < 1e-6);
        assert!(!state.up_next_spring.step(1.0 / 60.0));

        state.set_up_next_open_snapped(false);
        assert!(!state.up_next_open);
        assert!((state.up_next_spring.value - 0.0).abs() < 1e-6);
        assert!(!state.up_next_spring.step(1.0 / 60.0));
    }
}
