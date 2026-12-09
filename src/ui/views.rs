use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{PlayHistoryEntry, Track};
use egui::{Align, CornerRadius, Frame, Layout, RichText, Stroke, vec2};

use crate::ui::arrive;
use crate::ui::artwork::ArtworkCache;
use crate::ui::home_explore::{
    SQUARE_CARD_GAP, SQUARE_CARD_W, render_square_track_card,
};
use crate::ui::icons;
use crate::ui::skeleton::{render_card_shelf, render_shelf_header};
use crate::ui::theme::{BongTheme, bold, display_font_id, medium};
use crate::ui::track_row::{
    TRACK_ROW_GAP, TRACK_ROW_HEIGHT, empty_box, render_clickable_track_row,
    render_track_rows_slice, visible_rows_range,
};
use crate::ui::{LibrarySubTab, NavDestination};

pub use crate::ui::home_explore::{
    ArtistPageState, ExploreState, render_artist_view, render_explore_view, render_home_view,
};
pub use crate::ui::search_view::{SearchDetailView, SearchState, render_search_view};
pub use crate::ui::track_row::ViewsActions;

#[allow(clippy::too_many_arguments)]
pub fn render_library_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    sub_tab: LibrarySubTab,
    liked_tracks: &[Track],
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Library.scroll_id_salt())
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }

    let scroll_out = scroll.show(ui, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
            ui.label(
                RichText::new("Thư viện")
                    .font(bold(22.0))
                    .color(theme.on_surface),
            );
            ui.add_space(10.0);

            for (tab, label) in [
                (
                    LibrarySubTab::History,
                    format!("Lịch sử ({})", history.len()),
                ),
                (
                    LibrarySubTab::Liked,
                    format!("Đã thích ({})", liked_tracks.len()),
                ),
            ] {
                let selected = sub_tab == tab;
                let btn = egui::Button::new(
                    RichText::new(label)
                        .font(medium(13.0))
                        .color(if selected {
                            theme.on_secondary_container
                        } else {
                            theme.on_surface_variant
                        }),
                )
                .fill(if selected {
                    theme.secondary_container
                } else {
                    theme.surface_container_low
                })
                .stroke(Stroke::NONE)
                .min_size(vec2(0.0, theme.classic.chip_height))
                .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                if ui.add(btn).clicked() {
                    actions.switch_library_subtab = Some(tab);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let play_all_tracks: Vec<Track> = match sub_tab {
                    LibrarySubTab::Liked => liked_tracks.to_vec(),
                    LibrarySubTab::History => {
                        history.iter().map(PlayHistoryEntry::to_track).collect()
                    }
                };
                if !play_all_tracks.is_empty()
                    && icons::pill_icon_button(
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
                    actions.set_queue_and_play = Some((play_all_tracks, 0));
                }
                if sub_tab == LibrarySubTab::History && ui.small_button("Làm mới").clicked() {
                    actions.refresh_history = true;
                }
            });
        });
        ui.add_space(14.0);

        match sub_tab {
            LibrarySubTab::Liked => {
                if liked_tracks.is_empty() {
                    empty_box(ui, theme, "Chưa có bài hát đã thích nào.");
                } else {
                    // Large square-cover highlight card shelf at the top (`ytm-rs` hierarchy)
                    let shelf_id = "lib_liked_highlights_shelf";
                    render_shelf_header(ui, theme, "Yêu thích nổi bật", shelf_id, true);
                    ui.add_space(8.0);
                    let highlights = &liked_tracks[..liked_tracks.len().min(10)];
                    render_card_shelf(ui, shelf_id, SQUARE_CARD_W, SQUARE_CARD_GAP, |ui| {
                        let shelf_since = arrive::group(ui, "lib_liked_highlights");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                            for (idx, track) in highlights.iter().enumerate() {
                                arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
                                    let (clicked, artist_clicked) = render_square_track_card(
                                        ui,
                                        theme,
                                        artwork,
                                        ("lib_liked_card", track.id),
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
                                            Some((liked_tracks.to_vec(), idx));
                                    }
                                });
                            }
                        });
                    });

                    ui.add_space(18.0);
                    ui.label(
                        RichText::new("Tất cả bài đã thích")
                            .font(display_font_id(18.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(6.0);
                    render_track_rows_slice(
                        ui,
                        theme,
                        liked_tracks,
                        liked_tracks,
                        0,
                        active_id,
                        state.is_playing,
                        liked_ids,
                        artwork,
                        "bong_lib_liked_rows",
                        &mut actions,
                    );
                }
            }
            LibrarySubTab::History => {
                if history.is_empty() {
                    empty_box(ui, theme, "Chưa có lịch sử nghe.");
                } else {
                    // Large square-cover highlight card shelf at the top (`ytm-rs` hierarchy)
                    let mut seen_ids = HashSet::new();
                    let deduped_highlights: Vec<&PlayHistoryEntry> = history
                        .iter()
                        .filter(|entry| seen_ids.insert(entry.track_id))
                        .take(10)
                        .collect();

                    let shelf_id = "lib_history_highlights_shelf";
                    render_shelf_header(ui, theme, "Nổi bật gần đây", shelf_id, true);
                    ui.add_space(8.0);
                    render_card_shelf(ui, shelf_id, SQUARE_CARD_W, SQUARE_CARD_GAP, |ui| {
                        let shelf_since = arrive::group(ui, "lib_history_highlights");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                            for (idx, entry) in deduped_highlights.iter().enumerate() {
                                arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
                                    let (clicked, artist_clicked) = render_square_track_card(
                                        ui,
                                        theme,
                                        artwork,
                                        ("lib_hist_card", entry.track_id),
                                        &entry.title,
                                        &entry.artist,
                                        entry.artwork_url.as_deref(),
                                        active_id == Some(entry.track_id),
                                        state.is_playing,
                                    );
                                    if artist_clicked {
                                        actions.open_artist_by_name = Some((
                                            entry.artist.clone(),
                                            entry.permalink_url.clone(),
                                        ));
                                    } else if clicked {
                                        actions.play_history_entry = Some((*entry).clone());
                                    }
                                });
                            }
                        });
                    });

                    ui.add_space(18.0);
                    ui.label(
                        RichText::new("Lịch sử phát")
                            .font(display_font_id(18.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(6.0);

                    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                    let stride = TRACK_ROW_HEIGHT + TRACK_ROW_GAP;
                    let hist_since = arrive::group(ui, "lib_history");
                    let (first, last) =
                        visible_rows_range(history.len(), ui.cursor().min.y, stride, ui.clip_rect());

                    if first > 0 {
                        let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                        ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                    }

                    for (idx, entry) in history.iter().enumerate().take(last).skip(first) {
                        arrive::item(ui, hist_since, idx, arrive::RISE, |ui| {
                            let is_active = active_id == Some(entry.track_id);
                            let is_liked = liked_ids.contains(&entry.track_id);
                            let outcome = render_clickable_track_row(
                                ui,
                                theme,
                                artwork,
                                ("lib_history_row", idx, entry.track_id),
                                &entry.title,
                                &entry.artist,
                                entry.duration_ms,
                                entry.artwork_url.as_deref(),
                                is_active,
                                state.is_playing,
                                is_liked,
                            );
                            if outcome.artist_clicked {
                                actions.open_artist_by_name =
                                    Some((entry.artist.clone(), entry.permalink_url.clone()));
                            }
                            if outcome.play_next_clicked {
                                actions.play_next = Some(entry.to_track());
                            }
                            if outcome.enqueue_clicked {
                                actions.enqueue = Some(entry.to_track());
                            }
                            if outcome.copy_url_clicked {
                                actions.copy_url = Some(entry.permalink_url.clone());
                            }
                            if outcome.like_clicked {
                                actions.toggle_like = Some(entry.to_track());
                            }
                            if outcome.row_clicked {
                                actions.play_history_entry = Some(entry.clone());
                            }
                        });
                    }

                    if last < history.len() {
                        let rem = history.len() - last;
                        let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
                        ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
                    }
                }
            }
        }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn library_view_renders_history_and_liked_subtabs_without_panicking() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new(),
            queue_index: None,
            crossfade_ms: 0,
            crossfade_style: bong::models::CrossfadeStyle::Smooth,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            last_error: None,
        };
        let track = Track {
            id: 5,
            title: "Liked Track".into(),
            artist: "Artist".into(),
            duration_ms: 150_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/5".into(),
            transcodings: Vec::new(),
        };
        let hist = vec![PlayHistoryEntry {
            id: 1,
            track_id: 5,
            title: "Liked Track".into(),
            artist: "Artist".into(),
            duration_ms: 150_000,
            permalink_url: "https://soundcloud.com/test/5".into(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 100,
        }];
        let liked_ids = HashSet::from([5_u64]);

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_library_view(
                    ui,
                    &theme,
                    &state,
                    LibrarySubTab::History,
                    std::slice::from_ref(&track),
                    &liked_ids,
                    &hist,
                    false,
                    &mut artwork,
                );
                let _ = render_library_view(
                    ui,
                    &theme,
                    &state,
                    LibrarySubTab::Liked,
                    std::slice::from_ref(&track),
                    &liked_ids,
                    &hist,
                    true,
                    &mut artwork,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
