use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{PlayHistoryEntry, Track};
use egui::{Align, CornerRadius, Layout, RichText, Stroke};

use crate::ui::LibrarySubTab;
use crate::ui::arrive;
use crate::ui::artwork::ArtworkCache;
use crate::ui::icons;
use crate::ui::theme::{BongTheme, display_font_id};
use crate::ui::track_row::{empty_box, render_clickable_track_row, render_track_list};

pub use crate::ui::home_explore::{ExploreState, render_explore_view, render_home_view};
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
    artwork: &mut ArtworkCache,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Thư viện")
                .font(display_font_id(22.0))
                .color(theme.on_surface),
        );
        ui.add_space(10.0);

        for (tab, label) in [
            (LibrarySubTab::History, format!("Lịch sử ({})", history.len())),
            (
                LibrarySubTab::Liked,
                format!("Đã thích ({})", liked_tracks.len()),
            ),
        ] {
            let selected = sub_tab == tab;
            let btn = egui::Button::new(RichText::new(label).color(if selected {
                theme.on_secondary_container
            } else {
                theme.on_surface_variant
            }))
            .fill(if selected {
                theme.secondary_container
            } else {
                theme.surface_container_low
            })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(16));
            if ui.add(btn).clicked() {
                actions.switch_library_subtab = Some(tab);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let play_all_tracks: Vec<Track> = match sub_tab {
                LibrarySubTab::Liked => liked_tracks.to_vec(),
                LibrarySubTab::History => history.iter().map(PlayHistoryEntry::to_track).collect(),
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
    ui.add_space(8.0);

    match sub_tab {
        LibrarySubTab::Liked => {
            render_track_list(
                ui,
                theme,
                liked_tracks,
                state.active_track.as_ref().map(|t| t.id),
                liked_ids,
                artwork,
                "bong_lib_liked_scroll",
                &mut actions,
            );
        }
        LibrarySubTab::History => {
            if history.is_empty() {
                empty_box(ui, theme, "Chưa có lịch sử nghe.");
            } else {
                let active_id = state.active_track.as_ref().map(|t| t.id);
                egui::ScrollArea::vertical()
                    .id_salt("bong_lib_history_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let hist_since = arrive::group(ui, "lib_history");
                        for (idx, entry) in history.iter().enumerate() {
                            arrive::item(ui, hist_since, idx, 12.0, |ui| {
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
                                    is_liked,
                                );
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
                    });
            }
        }
    }

    actions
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
                    &mut artwork,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
