use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{ChartKind, EXPLORE_GENRES};
use egui::{Align, CornerRadius, Frame, Id, Layout, Rect, RichText, Stroke, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::pages::{render_filter_chips, render_load_more_button};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SQUARE_CARD_ART, SQUARE_CARD_GAP, SmoothShelf, empty_box, render_error_banner,
    render_shelf_header, render_shelf_steppers, render_skeleton_square_card_shelf,
    render_skeleton_track_rows, render_square_track_card, render_track_rows_slice_draggable,
    shelf_is_overflowing, show_vertical_scroll, square_card_size,
};
use crate::ui::i18n;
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
    let selected_genre = explore_state.selected_genre();
    let tracks = explore_state.current_tracks();
    let current_page = explore_state.current_page();
    let is_loading = explore_state.is_loading_current();
    let is_loading_more = current_page.is_some_and(|p| p.is_loading_more);
    let has_more = current_page.is_some_and(|p| p.next_href.is_some());
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Explore.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let chips_shelf_id = "explore_genre_chips_shelf";
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(
                        RichText::new(theme.tr("Khám phá", "Explore"))
                            .font(theme.display(24.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(4.0);
                    for kind in [ChartKind::Top, ChartKind::Trending] {
                        let selected = explore_state.kind == kind;
                        let (fill, _, fg) = theme.chip(selected);
                        let btn = egui::Button::new(
                            RichText::new(i18n::chart_kind_label(theme.lang, kind))
                                .font(theme.ui_font(12.5))
                                .color(fg),
                        )
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .min_size(vec2(0.0, theme.classic.chip_height))
                        .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                        if ui.add(btn).clicked() && !selected {
                            actions.select_explore_kind = Some(kind);
                        }
                    }
                    if shelf_is_overflowing(ui.ctx(), chips_shelf_id) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_shelf_steppers(ui, theme, chips_shelf_id);
                        });
                    }
                });
                ui.add_space(8.0);

                let genre_items: Vec<(&'static str, &'static str)> = EXPLORE_GENRES
                    .iter()
                    .map(|g| (g.id, i18n::explore_genre_label(theme.lang, g)))
                    .collect();
                if let Some(picked_genre) = render_filter_chips(
                    ui,
                    theme,
                    chips_shelf_id,
                    &genre_items,
                    selected_genre.id,
                    reset_scroll,
                ) {
                    actions.select_explore_genre = Some(picked_genre);
                }

                render_error_banner(
                    ui,
                    theme,
                    explore_state.error_msg.as_deref(),
                    false,
                    &mut actions,
                );
                ui.add_space(14.0);

                let highlight_shelf_id = "explore_highlight_cards_shelf";
                let section_title = format!(
                    "{} — {}",
                    i18n::chart_kind_label(theme.lang, explore_state.kind),
                    i18n::explore_genre_label(theme.lang, selected_genre)
                );
                render_shelf_header(
                    ui,
                    theme,
                    &section_title,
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
                    empty_box(
                        ui,
                        theme,
                        theme.tr("Chưa có bài hát nào để hiển thị.", "No tracks to display."),
                    );
                } else {
                    let highlights = &tracks[..tracks.len().min(10)];
                    let hl_list_id = Id::new((
                        "bong_explore_highlights_drag",
                        explore_state.kind.as_api_str(),
                        selected_genre.id,
                    ));
                    let shelf_since = arrive::group(
                        ui,
                        (
                            "explore_highlights",
                            explore_state.kind.as_api_str(),
                            selected_genre.id,
                        ),
                    );
                    SmoothShelf::new(highlight_shelf_id, theme)
                        .card_stride(card_sz.x + SQUARE_CARD_GAP)
                        .reset(reset_scroll)
                        .drag_scroll(!queue_drawer_open)
                        .show(ui, |ui| {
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
                                            (
                                                "explore_hl_card",
                                                explore_state.kind.as_api_str(),
                                                selected_genre.id,
                                                track.id,
                                            ),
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
                            RichText::new(theme.tr("Danh sách bài hát", "Tracks"))
                                .font(theme.display(18.0))
                                .color(theme.on_surface),
                        );
                        ui.label(
                            RichText::new(format!(
                                "({} {})",
                                tracks.len(),
                                theme.tr("bài hát", "tracks")
                            ))
                            .font(theme.body_font(12.5))
                            .color(theme.on_surface_variant),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                            if icons::pill_icon_button(
                                ui,
                                theme,
                                theme.tr("Phát tất cả", "Play all"),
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

                    let group_key = format!(
                        "bong_explore_{}_{}",
                        explore_state.kind.as_api_str(),
                        selected_genre.id
                    );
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
                    if render_load_more_button(ui, theme, has_more, is_loading_more) {
                        actions.load_more_explore = true;
                    }
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y, scroll_out.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::classic::pages::test_support::{
        run_all_presets_modes_widths, sample_audio_state, sample_track,
    };
    use crate::ui::state::ExploreChartPage;

    #[test]
    fn explore_renders_charts_and_9_genres_across_all_5_presets_dark_and_light_at_1280_and_640() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<_> = (1..=8_u64)
            .map(|i| sample_track(i, &format!("Chart Track {i}"), "DJ Bông"))
            .collect();
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();

        let mut explore_state = ExploreState {
            kind: ChartKind::Trending,
            selected_genre_id: EXPLORE_GENRES[2].id,
            ..Default::default()
        };
        explore_state.pages.insert(
            (ChartKind::Trending, EXPLORE_GENRES[2].id),
            ExploreChartPage {
                tracks,
                next_href: Some("https://api-v2.soundcloud.com/charts?offset=25".into()),
                fetched_at: None,
                is_loading_more: false,
            },
        );
        assert_eq!(EXPLORE_GENRES.len(), 9);

        run_all_presets_modes_widths(|ctx, theme| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_explore_view_with_drag(
                    ui,
                    theme,
                    &state,
                    &explore_state,
                    &liked,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });
    }
}
