use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::EXPLORE_VIBES;
use egui::{Align, Color32, CornerRadius, Frame, Id, Layout, RichText, Stroke, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::preset::ChipStyle;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SQUARE_CARD_ART, SQUARE_CARD_GAP, SQUARE_CARD_H, SQUARE_CARD_W, empty_box, render_card_shelf,
    render_error_banner, render_horizontal_shelf, render_shelf_header, render_shelf_steppers,
    render_skeleton_square_card_shelf, render_skeleton_track_rows, render_square_track_card,
    render_track_rows_slice, reset_vertical_scroll_state, shelf_is_overflowing,
};
use crate::ui::fonts::{bold, display_font_id};
use crate::ui::state::{ExploreState, NavDestination, ViewsActions};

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
    let mut actions = ViewsActions::default();
    let selected_vibe = explore_state.selected_vibe();
    let tracks = explore_state.current_tracks();
    let is_loading = explore_state.loading_vibe == Some(selected_vibe.id);
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Explore.scroll_id_salt();
    if reset_scroll {
        reset_vertical_scroll_state(ui, salt);
    }

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }

    let scroll_out = scroll.show(ui, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let chips_shelf_id = "explore_vibe_chips_shelf";
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Khám phá")
                            .font(bold(24.0))
                            .color(theme.on_surface),
                    );
                    if shelf_is_overflowing(ui.ctx(), chips_shelf_id) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_shelf_steppers(ui, theme, chips_shelf_id);
                        });
                    }
                });
                ui.add_space(8.0);

                render_horizontal_shelf(ui, chips_shelf_id, reset_scroll, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for vibe in EXPLORE_VIBES {
                            let selected = vibe.id == selected_vibe.id;
                            let (fill, fg, stroke) = match theme.classic.chip_style {
                                ChipStyle::Filled => (
                                    if selected {
                                        theme.primary_container
                                    } else {
                                        theme.panel_fill(theme.surface_container_high)
                                    },
                                    if selected {
                                        theme.on_primary_container
                                    } else {
                                        theme.on_surface_variant
                                    },
                                    Stroke::NONE,
                                ),
                                ChipStyle::Ghost => (
                                    if selected {
                                        theme.on_surface.gamma_multiply(0.10)
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                    if selected {
                                        theme.on_surface
                                    } else {
                                        theme.on_surface_variant
                                    },
                                    Stroke::new(
                                        1.0_f32,
                                        theme
                                            .on_surface
                                            .gamma_multiply(if selected { 0.35 } else { 0.14 }),
                                    ),
                                ),
                            };
                            let btn = egui::Button::new(
                                RichText::new(vibe.label)
                                    .font(theme.ui_font(13.0))
                                    .color(fg),
                            )
                            .fill(fill)
                            .stroke(stroke)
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

                if is_loading && tracks.is_empty() {
                    render_skeleton_square_card_shelf(
                        ui,
                        theme,
                        SQUARE_CARD_W,
                        SQUARE_CARD_H,
                        SQUARE_CARD_ART,
                        6,
                    );
                    ui.add_space(18.0);
                    render_skeleton_track_rows(ui, theme, 6);
                } else if tracks.is_empty() {
                    empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
                } else {
                    let highlights = &tracks[..tracks.len().min(10)];
                    render_card_shelf(
                        ui,
                        highlight_shelf_id,
                        SQUARE_CARD_W,
                        SQUARE_CARD_GAP,
                        reset_scroll,
                        |ui| {
                            let shelf_since =
                                arrive::group(ui, ("explore_highlights", selected_vibe.id));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                for (idx, track) in highlights.iter().enumerate() {
                                    arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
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
                        },
                    );

                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Danh sách bài hát")
                                .font(display_font_id(18.0))
                                .color(theme.on_surface),
                        );
                        ui.label(
                            RichText::new(format!("({} bài hát)", tracks.len()))
                                .font(theme.body_font(12.5))
                                .color(theme.on_surface_variant),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::pill_icon_button(
                                ui,
                                "Phát tất cả",
                                13.0,
                                theme.primary_container,
                                theme.primary_container.linear_multiply(1.1),
                                theme.on_primary_container,
                                12.0,
                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                            )
                            .clicked()
                            {
                                actions.set_queue_and_play = Some((tracks.to_vec(), 0));
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let group_key = format!("bong_explore_{}", selected_vibe.id);
                    render_track_rows_slice(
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
