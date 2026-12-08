use std::collections::{HashMap, HashSet};

use bong::audio::AudioState;
use bong::models::{EXPLORE_VIBES, ExploreVibe, PlayHistoryEntry, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke,
    UiBuilder, pos2, vec2,
};

use crate::ui::arrive;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::icons;
use crate::ui::skeleton::{
    render_horizontal_shelf, render_shelf_header, render_shelf_steppers,
    render_skeleton_square_card_shelf, render_skeleton_track_grid, render_skeleton_track_rows,
    shelf_is_overflowing,
};
use crate::ui::theme::{BongTheme, display_font_id};
use crate::ui::track_row::{
    ViewsActions, apply_track_row_outcome, empty_box, render_compact_track_tile,
    render_error_banner, render_track_list,
};

#[derive(Debug)]
pub struct ExploreState {
    pub selected_vibe_id: &'static str,
    pub tracks_by_vibe: HashMap<&'static str, Vec<Track>>,
    pub loading_vibe: Option<&'static str>,
    pub error_msg: Option<String>,
}

impl Default for ExploreState {
    fn default() -> Self {
        Self {
            selected_vibe_id: EXPLORE_VIBES[0].id,
            tracks_by_vibe: HashMap::new(),
            loading_vibe: None,
            error_msg: None,
        }
    }
}

impl ExploreState {
    pub fn selected_vibe(&self) -> &'static ExploreVibe {
        EXPLORE_VIBES
            .iter()
            .find(|v| v.id == self.selected_vibe_id)
            .unwrap_or(&EXPLORE_VIBES[0])
    }

    pub fn current_tracks(&self) -> &[Track] {
        self.tracks_by_vibe
            .get(self.selected_vibe_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    recent_loading: bool,
    home_recommendations: &[Track],
    home_recs_loading: bool,
    artwork: &mut ArtworkCache,
) -> ViewsActions {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    egui::ScrollArea::vertical()
        .id_salt("bong_home_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new("Trang chủ")
                    .font(display_font_id(24.0))
                    .color(theme.on_surface),
            );
            ui.add_space(12.0);

            let mut seen_ids = HashSet::new();
            let deduped_recent: Vec<&PlayHistoryEntry> = history
                .iter()
                .filter(|entry| seen_ids.insert(entry.track_id))
                .take(14)
                .collect();

            // Section 1: Nghe gần đây (horizontal square-cover shelf, hidden scrollbar + < > steppers)
            render_shelf_header(
                ui,
                theme,
                "Nghe gần đây",
                "home_recent_shelf",
                !deduped_recent.is_empty(),
            );
            ui.add_space(8.0);

            if recent_loading && deduped_recent.is_empty() {
                render_skeleton_square_card_shelf(ui, theme, 156.0, 204.0, 148.0, 6);
            } else if deduped_recent.is_empty() {
                Frame::new()
                    .fill(theme.panel_fill(theme.surface_container_low))
                    .corner_radius(CornerRadius::same(16))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Chưa có lịch sử nghe gần đây.")
                                    .size(13.5)
                                    .color(theme.on_surface_variant),
                            );
                            ui.add_space(10.0);
                            if icons::pill_icon_button(
                                ui,
                                "Khám phá tìm kiếm",
                                13.0,
                                theme.primary_container,
                                theme.primary_container.linear_multiply(1.1),
                                theme.on_primary_container,
                                12.0,
                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                            )
                            .clicked()
                            {
                                actions.go_search = true;
                            }
                        });
                    });
            } else {
                render_horizontal_shelf(ui, "home_recent_shelf", |ui| {
                    let recent_since = arrive::group(ui, "home_recent_shelf_items");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (idx, entry) in deduped_recent.iter().enumerate() {
                            arrive::item(ui, recent_since, idx, 14.0, |ui| {
                                render_recent_square_card(
                                    ui,
                                    theme,
                                    artwork,
                                    entry,
                                    active_id == Some(entry.track_id),
                                    &mut actions,
                                );
                            });
                        }
                    });
                });
            }

            ui.add_space(20.0);

            // Section 2: Gợi ý theo vibe (borderless responsive grid + structured skeleton)
            ui.label(
                RichText::new("Gợi ý theo vibe")
                    .font(display_font_id(18.0))
                    .color(theme.on_surface),
            );
            ui.add_space(8.0);

            if home_recs_loading && home_recommendations.is_empty() {
                render_skeleton_track_grid(ui, theme, 3);
            } else if home_recommendations.is_empty() {
                empty_box(
                    ui,
                    theme,
                    "Nghe một bài hát hoặc vào Khám phá để nhận gợi ý.",
                );
            } else {
                let avail_w = ui.available_width();
                let gap = 10.0_f32;
                let cols = if avail_w >= 820.0 {
                    3
                } else if avail_w >= 540.0 {
                    2
                } else {
                    1
                };
                let tile_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32)
                    .floor()
                    .max(180.0);
                let recs_since = arrive::group(ui, "home_vibe_recs");

                for (row_idx, row) in home_recommendations.chunks(cols).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (col_idx, track) in row.iter().enumerate() {
                            let idx = row_idx * cols + col_idx;
                            arrive::item(ui, recs_since, idx, 12.0, |ui| {
                                let is_active = active_id == Some(track.id);
                                let is_liked = liked_ids.contains(&track.id);
                                let outcome = render_compact_track_tile(
                                    ui,
                                    theme,
                                    artwork,
                                    ("home_vibe_rec", idx, track.id),
                                    track,
                                    tile_w,
                                    is_active,
                                    is_liked,
                                );
                                apply_track_row_outcome(
                                    outcome,
                                    track,
                                    home_recommendations,
                                    idx,
                                    &mut actions,
                                );
                            });
                        }
                    });
                    ui.add_space(4.0);
                }
            }
        });

    actions
}

fn render_recent_square_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    entry: &PlayHistoryEntry,
    is_active: bool,
    actions: &mut ViewsActions,
) {
    let card_w = 156.0_f32;
    let card_h = 204.0_f32;
    ui.allocate_ui_with_layout(vec2(card_w, card_h), Layout::top_down(Align::Min), |ui| {
        ui.set_min_size(vec2(card_w, card_h));
        ui.set_max_size(vec2(card_w, card_h));
        let (card_rect, card_resp) =
            ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
        let pointer_in = card_resp.hovered() || ui.rect_contains_pointer(card_rect);
        if pointer_in {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let fill = if is_active {
            Some(Color32::from_rgba_unmultiplied(
                theme.primary_container.r(),
                theme.primary_container.g(),
                theme.primary_container.b(),
                130,
            ))
        } else if pointer_in {
            Some(theme.surface_container)
        } else {
            None
        };
        if let Some(bg) = fill {
            ui.painter().rect_filled(card_rect, CornerRadius::same(16), bg);
        }

        let inner = card_rect.shrink2(vec2(4.0, 4.0));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                let art_rect = paint_artwork_thumb(
                    ui,
                    artwork,
                    entry.artwork_url.as_deref(),
                    entry.title.chars().next(),
                    vec2(148.0, 148.0),
                    CornerRadius::same(14),
                    theme,
                );

                if pointer_in || is_active {
                    ui.painter().rect_filled(
                        art_rect,
                        CornerRadius::same(14),
                        Color32::from_rgba_unmultiplied(0, 0, 0, 92),
                    );
                    let fab_center = pos2(art_rect.right() - 24.0, art_rect.bottom() - 24.0);
                    ui.painter().circle_filled(fab_center, 17.0, theme.primary);
                    icons::paint_play_icon(ui.painter(), fab_center, 15.0, theme.on_primary);
                }

                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(&entry.title)
                            .strong()
                            .size(13.0)
                            .color(if is_active {
                                theme.primary
                            } else {
                                theme.on_surface
                            }),
                    )
                    .truncate()
                    .selectable(false),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&entry.artist)
                            .size(11.5)
                            .color(theme.on_surface_variant),
                    )
                    .truncate()
                    .selectable(false),
                );
            },
        );

        if card_resp.clicked() {
            actions.play_history_entry = Some(entry.clone());
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub fn render_explore_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    explore_state: &ExploreState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
) -> ViewsActions {
    let mut actions = ViewsActions::default();
    let selected_vibe = explore_state.selected_vibe();
    let tracks = explore_state.current_tracks();
    let is_loading = explore_state.loading_vibe == Some(selected_vibe.id);

    let chips_shelf_id = "explore_vibe_chips_shelf";
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Khám phá")
                .font(display_font_id(24.0))
                .color(theme.on_surface),
        );
        if shelf_is_overflowing(ui.ctx(), chips_shelf_id) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_shelf_steppers(ui, theme, chips_shelf_id);
            });
        }
    });
    ui.add_space(8.0);

    render_horizontal_shelf(ui, chips_shelf_id, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for vibe in EXPLORE_VIBES {
                let selected = vibe.id == selected_vibe.id;
                let fill = if selected {
                    theme.primary_container
                } else {
                    theme.panel_fill(theme.surface_container_high)
                };
                let fg = if selected {
                    theme.on_primary_container
                } else {
                    theme.on_surface_variant
                };
                let btn = egui::Button::new(RichText::new(vibe.label).size(13.0).color(fg))
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(16));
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
    ui.add_space(10.0);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(selected_vibe.label)
                .font(display_font_id(18.0))
                .color(theme.on_surface),
        );
        if !tracks.is_empty() {
            ui.label(
                RichText::new(format!("({} bài hát)", tracks.len()))
                    .size(12.5)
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
        }
    });
    ui.add_space(6.0);

    if is_loading && tracks.is_empty() {
        render_skeleton_track_rows(ui, theme, 8);
    } else {
        let scroll_id = format!("bong_explore_{}", selected_vibe.id);
        render_track_list(
            ui,
            theme,
            tracks,
            state.active_track.as_ref().map(|t| t.id),
            liked_ids,
            artwork,
            &scroll_id,
            &mut actions,
        );
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    fn sample_audio_state() -> AudioState {
        AudioState {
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
        }
    }

    fn sample_track(id: u64) -> Track {
        Track {
            id,
            title: format!("Vibe Track {id}"),
            artist: "DJ Test".into(),
            duration_ms: 210_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/{id}"),
            transcodings: Vec::new(),
        }
    }

    #[test]
    fn explore_state_defaults_to_first_vibe_and_resolves_tracks() {
        let mut st = ExploreState::default();
        assert_eq!(st.selected_vibe_id, EXPLORE_VIBES[0].id);
        assert!(st.current_tracks().is_empty());

        st.tracks_by_vibe
            .insert(EXPLORE_VIBES[0].id, vec![sample_track(10)]);
        assert_eq!(st.current_tracks().len(), 1);
    }

    #[test]
    fn home_and_explore_views_render_cleanly_without_panicking() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::M3eTonal);
        let state = sample_audio_state();
        let liked = HashSet::new();

        let history = vec![
            PlayHistoryEntry {
                id: 1,
                track_id: 100,
                title: "First".into(),
                artist: "Artist A".into(),
                duration_ms: 180_000,
                permalink_url: "https://soundcloud.com/a/1".into(),
                artwork_url: None,
                waveform_url: None,
                transcodings: Vec::new(),
                played_at: 10,
            },
            PlayHistoryEntry {
                id: 2,
                track_id: 100,
                title: "Duplicate".into(),
                artist: "Artist A".into(),
                duration_ms: 180_000,
                permalink_url: "https://soundcloud.com/a/1".into(),
                artwork_url: None,
                waveform_url: None,
                transcodings: Vec::new(),
                played_at: 9,
            },
        ];
        let recs = vec![sample_track(1), sample_track(2), sample_track(3)];
        let mut explore = ExploreState::default();
        explore
            .tracks_by_vibe
            .insert(EXPLORE_VIBES[0].id, recs.clone());

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_home_view(
                    ui,
                    &theme,
                    &state,
                    &liked,
                    &history,
                    false,
                    &recs,
                    false,
                    &mut artwork,
                );
                let _ = render_home_view(
                    ui,
                    &theme,
                    &state,
                    &liked,
                    &[],
                    true,
                    &[],
                    true,
                    &mut artwork,
                );
                let _ = render_explore_view(ui, &theme, &state, &explore, &liked, &mut artwork);
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
