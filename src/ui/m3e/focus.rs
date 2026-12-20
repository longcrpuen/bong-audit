//! Material 3 Expressive (M3E) Focus View & shared Up Next queue body (Wave UI-2a).
//!
//! - Replaces the stretched Bento fullscreen with a dedicated desktop Focus View:
//!   Top Bar (`v` collapse, draggable titlebar, subtle Studio gear, Window Controls)
//!   Main Split Stage (Left: centered artwork + title/artist, Right: Autoplay similar + Up Next)
//!   Bottom Full-Width Player Bar (Thumb/Like | Shuffle/Transport/Repeat + Seekbar | Volume/AutoDJ/Queue/Collapse)
//! - Strictly D3D11 UNORM-safe (`unorm_*`), zero blur, zero-idle settle (`needs_repaint == false`).

use bong::config::{AppLanguage, M3eMotionPreset};
use bong::models::{RepeatMode, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, Response,
    RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell, icons};
use crate::ui::color::{unorm_black, unorm_tint};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    ExpressiveSwitchState, SeekbarSpringState, SquircleToggleState, TransportGroupState,
    concentric_corner_radius, concentric_radius, m3e_expressive_switch, m3e_pill_action_button,
    m3e_pill_volume_slider, m3e_seekbar_with_timestamps, m3e_squircle_icon_button,
    m3e_transport_button_group,
};
use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D, SpringSpec};
use crate::ui::m3e::shapes::{self, M3eShapeKind};
use crate::ui::row_drag::{self, Rows};
use crate::ui::state::{ViewsActions, format_duration_ms};
use crate::ui::window_frame::handle_drag_response;

use super::shell::{
    TOP_BAR_H, WindowCtrlKind, card_corner_radius, font_body, font_display, font_medium,
    font_semibold, render_m3e_track_context_menu, render_window_ctrl_button,
};

pub const FOCUS_BOTTOM_BAR_H: f32 = 96.0;
const QUEUE_ROW_H: f32 = 54.0;
const QUEUE_ROW_GAP: f32 = 6.0;

pub struct FocusViewState {
    seekbar: SeekbarSpringState,
    transport_group: TransportGroupState,
    like_btn: SquircleToggleState,
    shuffle_btn: SquircleToggleState,
    repeat_btn: SquircleToggleState,
    queue_btn: SquircleToggleState,
    auto_vibe_switch: ExpressiveSwitchState,
    art_hover_spring: Spring1D,
    pub up_next_open: bool,
}

impl Default for FocusViewState {
    fn default() -> Self {
        Self {
            seekbar: SeekbarSpringState::default(),
            transport_group: TransportGroupState::default(),
            like_btn: SquircleToggleState::default(),
            shuffle_btn: SquircleToggleState::default(),
            repeat_btn: SquircleToggleState::default(),
            queue_btn: SquircleToggleState::new(true, M3eMotionPreset::Expressive),
            auto_vibe_switch: ExpressiveSwitchState::default(),
            art_hover_spring: Spring1D::new(0.0, FAST_SPATIAL),
            up_next_open: true,
        }
    }
}

impl FocusViewState {
    pub(super) fn set_up_next_open_snapped(&mut self, open: bool) {
        self.up_next_open = open;
        self.queue_btn
            .morph_spring
            .snap(if open { 1.0 } else { 0.0 });
    }
}

#[derive(Default)]
pub struct FocusViewOutput {
    pub close_requested: bool,
    pub toggle_settings: bool,
    pub needs_repaint: bool,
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
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    let inner_r = concentric_corner_radius(outer_radius, outer_pad);
    let inner_radius_px = concentric_radius(outer_radius, outer_pad);

    // 1) Compact Autoplay similar songs toggle row (`np_up_next_auto_vibe` parity).
    let auto_on = input.state.auto_radio_enabled;
    Frame::new()
        .fill(unorm_tint(palette.surface_container_high, 0.72))
        .corner_radius(inner_r)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 32.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(i18n::m3e_text(lang, M3eTextKey::AutoplaySimilar))
                            .font(font_medium(ui.ctx(), 12.5))
                            .color(palette.on_surface),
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
        });

    ui.add_space(8.0);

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
    let scroll_h = avail_rect.height().max(40.0);
    let scroll_w = avail_rect.width().max(60.0);
    let scroll_bounds = Rect::from_min_size(avail_rect.min, vec2(scroll_w, scroll_h));
    let drag_theme = m3e_drag_theme(&classic.theme, palette, is_dark);

    ui.allocate_ui_with_layout(
        scroll_bounds.size(),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_clip_rect(scroll_bounds.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt(scroll_id)
                .max_height(scroll_h)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = QUEUE_ROW_GAP;
                    let row_w = ui.available_width().max(60.0);
                    let list_top = ui.cursor().min.y;
                    let queue_len = input.state.queue.len();
                    let queue_tracks: Vec<Track> = input.state.queue.iter().cloned().collect();

                    for (idx, track) in queue_tracks.iter().enumerate() {
                        let is_active = input.state.queue_index == Some(idx);
                        ui.scope(|ui| {
                            row_drag::grip(ui, input.row_drag, list_id, idx, track, QUEUE_ROW_H);

                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());

                            let remove_rect = if !is_active {
                                Some(Rect::from_center_size(
                                    pos2(row_rect.right() - 16.0, row_rect.center().y),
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

                            let artist_clicked = paint_m3e_queue_row(
                                ui,
                                list_id,
                                idx,
                                row_rect,
                                inner_radius_px,
                                track,
                                is_active,
                                input.state.is_playing,
                                row_resp.hovered(),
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
                    if let Some(dropped) = row_drag::feedback(
                        ui,
                        input.row_drag,
                        list_id,
                        rows,
                        &drag_theme,
                        input.artwork,
                    ) {
                        actions.reorder_queue =
                            Some((dropped.from, dropped.gap, dropped.track_id));
                    }
                    if let Some((gap, track)) = row_drag::receive(ui, input.row_drag, list_id, rows)
                    {
                        actions.insert_queue_at = Some((gap, track));
                    }
                    ui.add_space(6.0);
                });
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
    track: &Track,
    is_active: bool,
    is_playing: bool,
    hovered: bool,
    remove_rect: Option<Rect>,
    remove_resp: Option<&Response>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) -> bool {
    if !ui.is_rect_visible(row_rect) {
        return false;
    }

    let rounding = super::controls::corner_u8(row_radius_px);
    let row_bg = if is_active {
        palette.secondary_container
    } else if hovered {
        unorm_tint(palette.on_surface, 0.06)
    } else {
        Color32::TRANSPARENT
    };
    if row_bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(row_rect, rounding, row_bg);
    }

    let title_fg = if is_active {
        palette.on_secondary_container
    } else {
        palette.on_surface
    };
    let sub_fg = if is_active {
        palette.on_secondary_container
    } else {
        palette.on_surface_variant
    };

    let thumb_rect = Rect::from_center_size(
        pos2(row_rect.left() + 26.0, row_rect.center().y),
        vec2(40.0, 40.0),
    );
    let thumb_rounding = concentric_corner_radius(row_radius_px, 6.0);
    let tex_id = track
        .artwork_url
        .as_deref()
        .and_then(|u| artwork.get_or_request(ui.ctx(), u));
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, thumb_rect.size()))
            .corner_radius(thumb_rounding)
            .paint_at(ui, thumb_rect);
    } else {
        ui.painter()
            .rect_filled(thumb_rect, thumb_rounding, palette.surface_container_highest);
        vector::paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            thumb_rect.center(),
            15.0,
            palette.on_surface_variant,
        );
    }

    if is_active {
        ui.painter()
            .rect_filled(thumb_rect, thumb_rounding, unorm_black(0.45));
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
                Color32::WHITE,
            );
        }
    }

    let dur_str = format_duration_ms(track.duration_ms);
    let dur_galley = ui
        .painter()
        .layout_no_wrap(dur_str, FontId::monospace(11.5), sub_fg);
    let right_pad = if remove_rect.is_some() { 34.0 } else { 10.0 };
    let dur_x = (row_rect.right() - right_pad - dur_galley.size().x).max(thumb_rect.right() + 40.0);
    ui.painter().galley(
        pos2(dur_x, row_rect.center().y - dur_galley.size().y * 0.5),
        dur_galley,
        sub_fg,
    );

    let text_left = thumb_rect.right() + 12.0;
    let text_right = (dur_x - 10.0).max(text_left + 16.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 8.0),
        pos2(text_right, row_rect.bottom() - 8.0),
    );
    let mut artist_clicked = false;
    ui.scope_builder(
        UiBuilder::new()
            .id_salt((list_id, "txt", idx))
            .max_rect(text_rect),
        |ui| {
            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            ui.add(
                egui::Label::new(
                    RichText::new(&track.title)
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(title_fg),
                )
                .truncate(),
            );
            let art_resp = ui
                .add(
                    egui::Label::new(
                        RichText::new(&track.artist)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(sub_fg),
                    )
                    .truncate()
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if art_resp.clicked() {
                artist_clicked = true;
            }
        },
    );

    if let (Some(rr), Some(r_resp)) = (remove_rect, remove_resp) {
        if r_resp.hovered() {
            ui.painter()
                .circle_filled(rr.center(), 11.0, unorm_tint(palette.on_surface, 0.10));
        }
        vector::paint_icon(
            ui.painter(),
            IconKey::Close,
            rr.center(),
            10.5,
            palette.on_surface_variant,
        );
    }
    artist_clicked
}

#[allow(clippy::too_many_arguments)]
pub fn render_focus_view(
    ctx: &egui::Context,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    dt: f32,
    settings_open: bool,
    focus_state: &mut FocusViewState,
    input: &mut ClassicFrameInput<'_>,
    out: &mut ClassicFrameOutput,
) -> FocusViewOutput {
    let mut focus_out = FocusViewOutput::default();
    let motion = classic.appearance.m3e.motion_preset;
    let card_r = card_corner_radius(&classic.appearance.m3e);
    let track = input
        .state
        .active_track
        .as_ref()
        .or(input.state.loading_track.as_ref())
        .cloned();
    let is_liked = track.as_ref().is_some_and(|t| input.liked_ids.contains(&t.id));

    // 1) Top Bar: collapse chevron at left, draggable spacer, icon-only Studio + window chrome at right.
    egui::TopBottomPanel::top("m3e_focus_top_bar")
        .exact_height(TOP_BAR_H)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .inner_margin(Margin {
                    left: 22,
                    right: 22,
                    top: 16,
                    bottom: 4,
                }),
        )
        .show(ctx, |ui| {
            let island_fill = unorm_tint(palette.surface_container_low, 0.88);
            let pill_r = CornerRadius::same(24);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                // Top-left collapse pill button (`v` chevron).
                let (collapse_r, collapse_resp) =
                    ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                let collapse_resp = collapse_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(i18n::m3e_text(lang, M3eTextKey::CollapseFocus));
                let bg = if collapse_resp.is_pointer_button_down_on() {
                    unorm_tint(palette.surface_container_high, 0.96)
                } else if collapse_resp.hovered() {
                    palette.surface_container_high
                } else {
                    island_fill
                };
                ui.painter().circle_filled(collapse_r.center(), 19.0, bg);
                vector::paint_icon(
                    ui.painter(),
                    IconKey::ChevronDown,
                    collapse_r.center(),
                    17.0,
                    palette.on_surface,
                );
                if collapse_resp.clicked() {
                    focus_out.close_requested = true;
                }

                // Draggable titlebar spacer & top-right window controls island.
                let right_island_w = 158.0;
                let drag_w = (ui.available_width() - right_island_w - 10.0).max(20.0);
                let (_, drag_resp) =
                    ui.allocate_exact_size(vec2(drag_w, 42.0), Sense::click_and_drag());
                handle_drag_response(&drag_resp, &mut out.win_actions);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(right_island_w, 42.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            Frame::new()
                                .fill(island_fill)
                                .corner_radius(pill_r)
                                .inner_margin(Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;

                                        // Subtle icon-only M3E Studio trigger (no text label).
                                        let (st_r, st_resp) = ui.allocate_exact_size(
                                            vec2(28.0, 28.0),
                                            Sense::click(),
                                        );
                                        let st_resp = st_resp
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(i18n::m3e_text(
                                                lang,
                                                M3eTextKey::M3eSettings,
                                            ));
                                        if settings_open || st_resp.hovered() {
                                            let fill = if settings_open {
                                                palette.primary_container
                                            } else {
                                                unorm_tint(palette.on_surface, 0.08)
                                            };
                                            ui.painter().circle_filled(st_r.center(), 14.0, fill);
                                        }
                                        vector::paint_icon(
                                            ui.painter(),
                                            IconKey::Gear,
                                            st_r.center(),
                                            14.0,
                                            if settings_open {
                                                palette.on_primary_container
                                            } else {
                                                palette.on_surface_variant
                                            },
                                        );
                                        if st_resp.clicked() {
                                            focus_out.toggle_settings = true;
                                        }

                                        let (div_r, _) =
                                            ui.allocate_exact_size(vec2(2.0, 20.0), Sense::hover());
                                        ui.painter().line_segment(
                                            [
                                                pos2(div_r.center().x, div_r.top() + 2.0),
                                                pos2(div_r.center().x, div_r.bottom() - 2.0),
                                            ],
                                            Stroke::new(1.0_f32, unorm_tint(palette.outline, 0.45)),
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
                                    });
                                });
                        },
                    );
                });
            });
        });

    // 2) Full-Width Bottom Player Bar (`FOCUS_BOTTOM_BAR_H`).
    egui::TopBottomPanel::bottom("m3e_focus_bottom_bar")
        .exact_height(FOCUS_BOTTOM_BAR_H)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .inner_margin(Margin {
                    left: 22,
                    right: 22,
                    top: 4,
                    bottom: 10,
                }),
        )
        .show(ctx, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_high, 0.95))
                .corner_radius(CornerRadius::same(24))
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(16, 8))
                .show(ui, |ui| {
                    let bar_w = ui.available_width().max(320.0);
                    let left_w = (bar_w * 0.25).clamp(160.0, 290.0);
                    let right_w = if bar_w >= 980.0 {
                        316.0
                    } else if bar_w >= 760.0 {
                        220.0
                    } else {
                        132.0
                    };
                    let center_w = (bar_w - left_w - right_w - 24.0).max(200.0);
                    let bar_h = 66.0;
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(bar_w, bar_h), Sense::hover());

                    let left_rect = Rect::from_min_size(row_rect.min, vec2(left_w, bar_h));
                    let right_rect = Rect::from_min_size(
                        pos2((row_rect.right() - right_w).max(left_rect.right() + 8.0), row_rect.top()),
                        vec2(right_w, bar_h),
                    );
                    let center_left = (left_rect.right() + 12.0).min(right_rect.left());
                    let center_right = (right_rect.left() - 12.0).max(center_left);
                    let center_rect = Rect::from_min_max(
                        pos2(center_left, row_rect.top()),
                        pos2(center_right, row_rect.bottom()),
                    );

                    // Left: mini-thumb + title/artist + Like toggle.
                    ui.scope_builder(
                        UiBuilder::new().id_salt("m3e_focus_bar_left").max_rect(left_rect),
                        |ui| {
                            ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                let (thumb_r, _) =
                                    ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
                                let tex_id = track
                                    .as_ref()
                                    .and_then(|t| t.artwork_url.as_deref())
                                    .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                                let thumb_r_corner = concentric_corner_radius(24.0, 8.0);
                                if let Some(id) = tex_id {
                                    egui::Image::from_texture(egui::load::SizedTexture::new(
                                        id,
                                        thumb_r.size(),
                                    ))
                                    .corner_radius(thumb_r_corner)
                                    .paint_at(ui, thumb_r);
                                } else {
                                    ui.painter().rect_filled(
                                        thumb_r,
                                        thumb_r_corner,
                                        palette.secondary_container,
                                    );
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::MusicNote,
                                        thumb_r.center(),
                                        18.0,
                                        palette.on_secondary_container,
                                    );
                                }

                                let txt_w = (left_w - 46.0 - 36.0 - 22.0).max(40.0);
                                ui.allocate_ui_with_layout(
                                    vec2(txt_w, 46.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_max_width(txt_w);
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        let title = track
                                            .as_ref()
                                            .map(|t| t.title.as_str())
                                            .unwrap_or_else(|| {
                                                i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying)
                                            });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(title)
                                                    .font(font_semibold(ui.ctx(), 13.0))
                                                    .color(palette.on_surface),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        if let Some(ref t) = track {
                                            let art_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(&t.artist)
                                                            .font(font_body(ui.ctx(), 11.5))
                                                            .color(palette.on_surface_variant),
                                                    )
                                                    .truncate()
                                                    .selectable(false)
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(CursorIcon::PointingHand);
                                            if art_resp.clicked() {
                                                focus_out.close_requested = true;
                                                out.player_actions.open_artist = Some((
                                                    t.artist.clone(),
                                                    t.permalink_url.clone(),
                                                ));
                                            }
                                        }
                                    },
                                );

                                let (like_r, like_rep) = m3e_squircle_icon_button(
                                    ui,
                                    is_liked,
                                    vec2(32.0, 32.0),
                                    palette,
                                    motion,
                                    &mut focus_state.like_btn,
                                    |painter, r, fg| {
                                        vector::paint_icon(
                                            painter,
                                            if is_liked {
                                                IconKey::HeartFilled
                                            } else {
                                                IconKey::HeartOutline
                                            },
                                            r.center(),
                                            14.0,
                                            fg,
                                        );
                                    },
                                );
                                focus_out.needs_repaint |= like_rep;
                                if like_r.clicked() {
                                    if let Some(ref t) = track {
                                        out.player_actions.toggle_like_track = Some(t.clone());
                                    }
                                }
                            });
                        },
                    );

                    // Center: Shuffle + Transport + Repeat over expressive seekbar with elapsed/total.
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_focus_bar_center")
                            .max_rect(center_rect),
                        |ui| {
                            ui.set_clip_rect(center_rect.intersect(ui.clip_rect()));
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let ctrl_row_w = 248.0_f32.min(center_w);
                                let side_pad = ((center_rect.width() - ctrl_row_w) * 0.5).max(0.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if side_pad > 0.0 {
                                        ui.add_space(side_pad);
                                    }

                                    let (shuf_r, shuf_rep) = m3e_squircle_icon_button(
                                        ui,
                                        input.state.shuffle_enabled,
                                        vec2(32.0, 32.0),
                                        palette,
                                        motion,
                                        &mut focus_state.shuffle_btn,
                                        |painter, r, fg| {
                                            vector::paint_icon(
                                                painter,
                                                IconKey::Shuffle,
                                                r.center(),
                                                14.0,
                                                fg,
                                            );
                                        },
                                    );
                                    focus_out.needs_repaint |= shuf_rep;
                                    if shuf_r.clicked() {
                                        out.player_actions.toggle_shuffle = true;
                                    }

                                    let t_out = m3e_transport_button_group(
                                        ui,
                                        input.state.is_playing,
                                        34.0,
                                        palette,
                                        motion,
                                        &mut focus_state.transport_group,
                                    );
                                    focus_out.needs_repaint |= t_out.needs_repaint;
                                    if t_out.prev {
                                        out.player_actions.prev = true;
                                    }
                                    if t_out.toggle_pause {
                                        out.player_actions.toggle_pause = true;
                                    }
                                    if t_out.next {
                                        out.player_actions.next = true;
                                    }

                                    let repeat_on = input.state.repeat_mode != RepeatMode::Off;
                                    let repeat_icon = match input.state.repeat_mode {
                                        RepeatMode::One => IconKey::RepeatOne,
                                        RepeatMode::Off | RepeatMode::All => IconKey::Repeat,
                                    };
                                    let (rep_r, rep_anim) = m3e_squircle_icon_button(
                                        ui,
                                        repeat_on,
                                        vec2(32.0, 32.0),
                                        palette,
                                        motion,
                                        &mut focus_state.repeat_btn,
                                        |painter, r, fg| {
                                            vector::paint_icon(
                                                painter,
                                                repeat_icon,
                                                r.center(),
                                                14.0,
                                                fg,
                                            );
                                        },
                                    );
                                    focus_out.needs_repaint |= rep_anim;
                                    if rep_r
                                        .on_hover_text(i18n::m3e_text(lang, M3eTextKey::Repeat))
                                        .clicked()
                                    {
                                        out.player_actions.cycle_repeat = true;
                                    }
                                });

                                let dur_ms = input
                                    .state
                                    .duration_ms
                                    .max(track.as_ref().map_or(0, |t| t.duration_ms));
                                let pos_ms = classic
                                    .seek_latch
                                    .wheel_target_ms
                                    .unwrap_or(input.state.position_ms)
                                    .min(dur_ms.max(input.state.position_ms));
                                focus_out.needs_repaint |= m3e_seekbar_with_timestamps(
                                    ui,
                                    pos_ms,
                                    dur_ms,
                                    input.state.is_playing,
                                    palette,
                                    motion,
                                    &mut focus_state.seekbar,
                                    input.seek_wheel,
                                    &mut out.player_actions,
                                );
                            });
                        },
                    );

                    // Right: Volume slider (with VolumeWheel) + AutoDJ status + Queue + Collapse.
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_focus_bar_right")
                            .max_rect(right_rect),
                        |ui| {
                            ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;

                                let (col_r, col_resp) =
                                    ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                                let col_resp = col_resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(i18n::m3e_text(lang, M3eTextKey::CollapseFocus));
                                ui.painter().circle_filled(
                                    col_r.center(),
                                    16.0,
                                    if col_resp.hovered() {
                                        palette.surface_container_highest
                                    } else {
                                        palette.surface_container
                                    },
                                );
                                vector::paint_icon(
                                    ui.painter(),
                                    IconKey::ChevronDown,
                                    col_r.center(),
                                    14.0,
                                    palette.on_surface,
                                );
                                if col_resp.clicked() {
                                    focus_out.close_requested = true;
                                }

                                let (q_r, q_rep) = m3e_squircle_icon_button(
                                    ui,
                                    focus_state.up_next_open,
                                    vec2(32.0, 32.0),
                                    palette,
                                    motion,
                                    &mut focus_state.queue_btn,
                                    |painter, r, fg| {
                                        vector::paint_icon(
                                            painter,
                                            IconKey::UpNext,
                                            r.center(),
                                            14.0,
                                            fg,
                                        );
                                    },
                                );
                                focus_out.needs_repaint |= q_rep;
                                if q_r
                                    .on_hover_text(i18n::m3e_text(lang, M3eTextKey::WidgetUpNext))
                                    .clicked()
                                {
                                    focus_state.up_next_open = !focus_state.up_next_open;
                                }

                                if bar_w >= 760.0 {
                                    let auto_on = input.state.auto_radio_enabled;
                                    if m3e_pill_action_button(
                                        ui,
                                        i18n::m3e_text(lang, M3eTextKey::AutoDj),
                                        auto_on,
                                        palette.secondary_container,
                                        palette.on_secondary_container,
                                        palette.surface_container,
                                        palette.on_surface_variant,
                                        28.0,
                                    )
                                    .clicked()
                                    {
                                        out.view_actions.set_auto_radio_enabled = Some(!auto_on);
                                    }
                                }

                                if bar_w >= 980.0 {
                                    if let Some(next_vol) = m3e_pill_volume_slider(
                                        ui,
                                        input.state.volume,
                                        palette,
                                        64.0,
                                        Some(input.volume_wheel),
                                    ) {
                                        out.player_actions.set_volume = Some(next_vol);
                                    }
                                }
                            });
                        },
                    );
                });
        });

    // 3) Main Split Stage: Left (centered when Up Next hidden, ~47% when open) | Right (~53% Up Next).
    egui::CentralPanel::default()
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(28, 10))
                .show(ui, |ui| {
                    let stage = ui.available_rect_before_wrap();
                    let w = stage.width().max(320.0);
                    let h = stage.height().max(220.0);
                    let gap = 24.0;
                    let (left_w, left_rect, right_rect) = if focus_state.up_next_open {
                        let lw = ((w - gap) * 0.47).floor().max(180.0);
                        let lr = Rect::from_min_size(stage.min, vec2(lw, h));
                        let rr = Rect::from_min_max(
                            pos2((lr.right() + gap).min(stage.right()), stage.top()),
                            stage.max,
                        );
                        (lw, lr, Some(rr))
                    } else {
                        (w, stage, None)
                    };

                    // Left stage: large centered artwork + title + artist.
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_focus_stage_left")
                            .max_rect(left_rect),
                        |ui| {
                            ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                            let art_dim = (left_w * 0.78).min(h * 0.62).clamp(160.0, 380.0);
                            let block_h = art_dim + 92.0;
                            let top_pad = ((h - block_h) * 0.46).max(8.0);
                            ui.vertical_centered(|ui| {
                                ui.add_space(top_pad);
                                let (art_base, art_resp) =
                                    ui.allocate_exact_size(Vec2::splat(art_dim), Sense::click());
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

                                let hover_t = focus_state.art_hover_spring.value.clamp(0.0, 1.0);
                                let scale =
                                    1.0 + 0.025 * focus_state.art_hover_spring.value.clamp(-0.05, 1.05);
                                let art_rect = Rect::from_center_size(
                                    art_base.center(),
                                    Vec2::splat(art_dim * scale),
                                );
                                input.volume_wheel.cover(ui, art_rect, false);

                                let poly = M3eShapeKind::Squircle.polygon();
                                let tex_id = track
                                    .as_ref()
                                    .and_then(|t| t.artwork_url.as_deref())
                                    .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                                shapes::paint_shape_shadow(
                                    ui.painter(),
                                    art_rect,
                                    poly,
                                    vec2(0.0, 12.0),
                                    unorm_black(0.28),
                                );
                                shapes::paint_morphed_artwork(
                                    ui.painter(),
                                    art_rect,
                                    poly,
                                    tex_id,
                                    palette.primary_container,
                                    Color32::WHITE,
                                );
                                if tex_id.is_none() {
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::MusicNote,
                                        art_rect.center(),
                                        (art_dim * 0.25).clamp(28.0, 72.0),
                                        palette.on_primary_container,
                                    );
                                }
                                if hover_t > 0.04 {
                                    let r = (art_dim * 0.11).clamp(18.0, 32.0);
                                    ui.painter().circle_filled(
                                        art_rect.center(),
                                        r,
                                        unorm_tint(palette.scrim, 0.56 * hover_t),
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
                                        unorm_tint(Color32::WHITE, hover_t),
                                    );
                                }

                                ui.add_space(16.0);
                                let title_text = track
                                    .as_ref()
                                    .map(|t| t.title.as_str())
                                    .unwrap_or_else(|| {
                                        i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying)
                                    });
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
                                                    .color(palette.on_surface),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                                if let Some(ref t) = track {
                                    let art_lbl = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(&t.artist)
                                                    .font(font_medium(ui.ctx(), 15.0))
                                                    .color(palette.on_surface_variant),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if art_lbl.clicked() {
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
                                ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                                Frame::new()
                                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                                    .corner_radius(card_r)
                                    .stroke(Stroke::NONE)
                                    .inner_margin(Margin::same(18))
                                    .show(ui, |ui| {
                                        let card_inner_w = (right_rect.width() - 36.0).max(120.0);
                                        let card_inner_h = (right_rect.height() - 36.0).max(120.0);
                                        ui.set_min_size(vec2(card_inner_w, card_inner_h));
                                        ui.set_max_size(vec2(card_inner_w, card_inner_h));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} ({})",
                                                    i18n::m3e_text(lang, M3eTextKey::WidgetUpNext),
                                                    input.state.queue.len()
                                                ))
                                                .font(font_semibold(ui.ctx(), 17.0))
                                                .color(palette.on_surface),
                                            );
                                            if !input.state.queue.is_empty() {
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if m3e_pill_action_button(
                                                            ui,
                                                            i18n::m3e_text(
                                                                lang,
                                                                M3eTextKey::ClearQueue,
                                                            ),
                                                            false,
                                                            palette.secondary_container,
                                                            palette.on_secondary_container,
                                                            palette.surface_container_high,
                                                            palette.on_surface_variant,
                                                            28.0,
                                                        )
                                                        .clicked()
                                                        {
                                                            out.view_actions.clear_queue = true;
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                        ui.add_space(10.0);
                                        focus_out.needs_repaint |= render_m3e_queue_panel_body(
                                            ui,
                                            Id::new("m3e_focus_up_next_list"),
                                            "m3e_focus_up_next_scroll",
                                            palette,
                                            lang,
                                            is_dark,
                                            motion,
                                            outer_r_px,
                                            18.0,
                                            classic,
                                            input,
                                            &mut focus_state.auto_vibe_switch,
                                            &mut out.view_actions,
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
        });

    focus_out
}
