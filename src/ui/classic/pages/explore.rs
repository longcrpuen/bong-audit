use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::EXPLORE_VIBES;
use egui::{Align, CornerRadius, Frame, Id, Layout, Rect, RichText, Stroke, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SQUARE_CARD_ART, SQUARE_CARD_GAP, SmoothShelf, empty_box,
    render_error_banner, render_shelf_header, render_shelf_steppers,
    render_skeleton_square_card_shelf, render_skeleton_track_rows, render_square_track_card,
    render_track_rows_slice_draggable, shelf_is_overflowing, show_vertical_scroll, square_card_size,
};
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{ExploreState, NavDestination, ViewsActions};

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_explore_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    explore_state: &ExploreState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32, Id) {
    render_explore_view_with_drag(
        ui,
        theme,
        state,
        explore_state,
        liked_ids,
        reset_scroll,
        artwork,
        None,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_explore_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    explore_state: &ExploreState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let selected_vibe = explore_state.selected_vibe();
    let tracks = explore_state.current_tracks();
    let is_loading = explore_state.loading_vibe == Some(selected_vibe.id);
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Explore.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let chips_shelf_id = "explore_vibe_chips_shelf";
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Khám phá")
                            .font(theme.display(24.0))
                            .color(theme.on_surface),
                    );
                    if shelf_is_overflowing(ui.ctx(), chips_shelf_id) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_shelf_steppers(ui, theme, chips_shelf_id);
                        });
                    }
                });
                ui.add_space(8.0);

                SmoothShelf::new(chips_shelf_id, theme)
                    .reset(reset_scroll)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for vibe in EXPLORE_VIBES {
                                let selected = vibe.id == selected_vibe.id;
                                let (fill, _, fg) = theme.chip(selected);
                                let btn = egui::Button::new(
                                    RichText::new(vibe.label)
                                        .font(theme.ui_font(13.0))
                                        .color(fg),
                                )
                                .fill(fill)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(0.0, theme.classic.chip_height))
                                .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                                if ui.add(btn).clicked() && !selected {
                                    actions.select_explore_vibe = Some(vibe.id);
                                }
                            }
                        });
                    });

                render_error_banner(
                    ui,
                    theme,
                    explore_state.error_msg.as_deref(),
                    false,
                    &mut actions,
                );
                ui.add_space(14.0);

                let highlight_shelf_id = "explore_highlight_cards_shelf";
                render_shelf_header(
                    ui,
                    theme,
                    selected_vibe.label,
                    highlight_shelf_id,
                    !tracks.is_empty(),
                );
                ui.add_space(8.0);

                let card_sz = square_card_size(ui.ctx(), theme);
                if is_loading && tracks.is_empty() {
                    render_skeleton_square_card_shelf(
                        ui,
                        theme,
                        card_sz.x,
                        card_sz.y,
                        SQUARE_CARD_ART,
                        6,
                    );
                    ui.add_space(18.0);
                    render_skeleton_track_rows(ui, theme, 6);
                } else if tracks.is_empty() {
                    empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
                } else {
                    let highlights = &tracks[..tracks.len().min(10)];
                    let hl_list_id = Id::new(("bong_explore_highlights_drag", selected_vibe.id));
                    SmoothShelf::new(highlight_shelf_id, theme)
                        .card_stride(card_sz.x + SQUARE_CARD_GAP)
                        .reset(reset_scroll)
                        .drag_scroll(!queue_drawer_open)
                        .show(ui, |ui| {
                            let shelf_since =
                                arrive::group(ui, ("explore_highlights", selected_vibe.id));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                for (idx, track) in highlights.iter().enumerate() {
                                    let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                                    if !ui.is_rect_visible(card_rect) {
                                        ui.allocate_space(card_sz);
                                        continue;
                                    }
                                    arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
                                        let prev_op = ui.opacity();
                                        if queue_drawer_open {
                                            if let Some(drag) = row_drag.as_deref_mut() {
                                                row_drag::grip_rect(
                                                    ui,
                                                    drag,
                                                    hl_list_id,
                                                    idx,
                                                    track,
                                                    card_rect,
                                                );
                                            }
                                        }
                                        let (clicked, artist_clicked) = render_square_track_card(
                                            ui,
                                            theme,
                                            artwork,
                                            ("explore_hl_card", selected_vibe.id, track.id),
                                            &track.title,
                                            &track.artist,
                                            track.artwork_url.as_deref(),
                                            active_id == Some(track.id),
                                            state.is_playing,
                                        );
                                        ui.set_opacity(prev_op);
                                        if artist_clicked {
                                            actions.open_artist_by_name = Some((
                                                track.artist.clone(),
                                                track.permalink_url.clone(),
                                            ));
                                        } else if clicked {
                                            actions.set_queue_and_play =
                                                Some((tracks.to_vec(), idx));
                                        }
                                    });
                                }
                            });
                        });
                    if let Some(drag) = row_drag.as_deref_mut() {
                        row_drag::carry(ui, drag, hl_list_id, theme, artwork);
                    }

                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Danh sách bài hát")
                                .font(theme.display(18.0))
                                .color(theme.on_surface),
                        );
                        ui.label(
                            RichText::new(format!("({} bài hát)", tracks.len()))
                                .font(theme.body_font(12.5))
                                .color(theme.on_surface_variant),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                            if icons::pill_icon_button(
                                ui,
                                theme,
                                "Phát tất cả",
                                13.0,
                                cta_fill,
                                cta_hover,
                                cta_fg,
                                14.0,
                                |p, c, fg| icons::paint_play_icon(p, c, 14.0, fg),
                            )
                            .clicked()
                            {
                                actions.set_queue_and_play = Some((tracks.to_vec(), 0));
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let group_key = format!("bong_explore_{}", selected_vibe.id);
                    render_track_rows_slice_draggable(
                        ui,
                        theme,
                        tracks,
                        tracks,
                        0,
                        active_id,
                        state.is_playing,
                        liked_ids,
                        artwork,
                        &group_key,
                        row_drag,
                        &mut actions,
                    );
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y, scroll_out.id)
}
