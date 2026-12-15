use std::collections::HashSet;

use bong::audio::AudioState;
use egui::{
    Align, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, UiBuilder,
    pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    clickable_artist_label, empty_box, paint_artwork_thumb, render_error_banner,
    render_skeleton_track_rows, render_track_rows_slice_draggable, show_vertical_scroll,
};
use crate::ui::color::unorm_ink;
use crate::ui::row_drag::RowDrag;
use crate::ui::state::{
    DownloadsUiState, PlaylistPageState, TrackDownloadStatus, ViewsActions, format_duration_ms,
};

#[allow(clippy::too_many_arguments)]
pub fn render_playlist_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    page: &PlaylistPageState,
    liked_ids: &HashSet<u64>,
    downloads: &DownloadsUiState,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    row_drag: Option<&mut Option<RowDrag>>,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = "bong_playlist_detail_scroll";
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (sec_fill, sec_hover, sec_fg) = theme.secondary_button();
                    if icons::pill_icon_button(
                        ui,
                        theme,
                        theme.tr("Quay lại", "Back"),
                        13.0,
                        sec_fill,
                        sec_hover,
                        sec_fg,
                        14.0,
                        |p, c, fg| icons::paint_back_arrow_icon(p, c, 14.0, fg),
                    )
                    .clicked()
                    {
                        actions.close_playlist_page = true;
                    }
                });

                render_error_banner(
                    ui,
                    theme,
                    page.error_msg.as_deref(),
                    false,
                    &mut actions,
                );
                ui.add_space(8.0);

                let pl = &page.playlist;
                let hdr_since = arrive::group(ui, ("playlist_page_hdr", pl.id));
                arrive::item(ui, hdr_since, 0, arrive::RISE, |ui| {
                    Frame::new()
                        .fill(theme.panel_fill(theme.surface_container))
                        .corner_radius(CornerRadius::same(18))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            let row_w = ui.available_width().max(200.0);
                            let compact = row_w < 680.0;
                            let art_dim = if compact { 72.0 } else { 96.0 };
                            let has_tracks = !page.tracks.is_empty();
                            let right_reserve = if has_tracks && !compact { 410.0 } else { 0.0 };

                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, art_dim), Sense::empty());
                            let art_slot = Rect::from_min_size(row_rect.min, vec2(art_dim, art_dim));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(art_slot)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    paint_artwork_thumb(
                                        ui,
                                        artwork,
                                        pl.artwork_url.as_deref(),
                                        pl.title.chars().next(),
                                        vec2(art_dim, art_dim),
                                        CornerRadius::same(14),
                                        theme,
                                    );
                                },
                            );

                            let text_left =
                                (row_rect.left() + art_dim + 16.0).min(row_rect.right());
                            let text_right =
                                (row_rect.right() - right_reserve).max(text_left + 80.0);
                            let text_rect = Rect::from_min_max(
                                pos2(text_left, row_rect.top()),
                                pos2(text_right, row_rect.bottom()),
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(text_rect)
                                    .layout(Layout::top_down(Align::Min)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(
                                        RichText::new(if pl.is_album { "ALBUM" } else { "PLAYLIST" })
                                            .font(theme.mono(10.5))
                                            .color(theme.primary),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&pl.title)
                                                .font(theme.display(if compact { 18.5 } else { 21.0 }))
                                                .color(theme.on_surface),
                                        )
                                        .truncate(),
                                    );
                                    if !pl.creator.is_empty() {
                                        let artist_resp =
                                            clickable_artist_label(ui, theme, &pl.creator, 13.0);
                                        if artist_resp.clicked() {
                                            actions.open_artist_by_name =
                                                Some((pl.creator.clone(), pl.permalink_url.clone()));
                                        }
                                    }
                                    let count_shown =
                                        page.tracks.len().max(pl.track_count as usize);
                                    let total_ms = page.total_duration_ms();
                                    let meta = if total_ms > 0 {
                                        format!(
                                            "{count_shown} {} • {}",
                                            theme.tr("bài hát", "tracks"),
                                            format_duration_ms(total_ms)
                                        )
                                    } else {
                                        format!("{count_shown} {}", theme.tr("bài hát", "tracks"))
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(meta)
                                                .font(theme.body_font(12.0))
                                                .color(theme.on_surface_variant),
                                        )
                                        .truncate(),
                                    );
                                },
                            );

                            if has_tracks && !compact {
                                ui.scope_builder(
                                    UiBuilder::new()
                                        .max_rect(row_rect)
                                        .layout(Layout::right_to_left(Align::Center)),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        render_playlist_action_buttons(
                                            ui,
                                            theme,
                                            &pl.id.to_string(),
                                            &page.tracks,
                                            downloads,
                                            &mut actions,
                                        );
                                    },
                                );
                            }

                            if has_tracks && compact {
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    render_playlist_action_buttons(
                                        ui,
                                        theme,
                                        &pl.id.to_string(),
                                        &page.tracks,
                                        downloads,
                                        &mut actions,
                                    );
                                });
                            }
                        });
                });

                if page.is_hydrating_more && page.total_expected > 0 {
                    ui.add_space(8.0);
                    let frac = (page.hydrated_count as f32 / page.total_expected.max(1) as f32)
                        .clamp(0.05, 1.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} ({}/{})...",
                                theme.tr("Đang tải đầy đủ danh sách", "Loading full playlist"),
                                page.hydrated_count,
                                page.total_expected
                            ))
                            .font(theme.regular(12.0))
                            .color(theme.on_surface_variant),
                        );
                    });
                    let bar_w = ui.available_width().max(120.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 3.0), Sense::empty());
                    ui.painter().rect_filled(
                        bar_rect,
                        CornerRadius::same(2),
                        unorm_ink(theme.is_light, 0.12),
                    );
                    let fill_rect = Rect::from_min_size(
                        bar_rect.min,
                        vec2((bar_rect.width() * frac).max(6.0), bar_rect.height()),
                    );
                    ui.painter()
                        .rect_filled(fill_rect, CornerRadius::same(2), theme.primary);
                }

                ui.add_space(10.0);
                if (page.is_initial_loading || page.is_hydrating_more) && page.tracks.is_empty() {
                    render_skeleton_track_rows(ui, theme, 8);
                } else if page.tracks.is_empty() {
                    empty_box(
                        ui,
                        theme,
                        theme.tr("Chưa có bài hát nào để hiển thị.", "No tracks to display."),
                    );
                } else {
                    let group_key = format!("bong_playlist_page_{}", pl.id);
                    render_track_rows_slice_draggable(
                        ui,
                        theme,
                        &page.tracks,
                        &page.tracks,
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

fn render_playlist_action_buttons(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    playlist_id: &str,
    tracks: &[bong::models::Track],
    downloads: &DownloadsUiState,
    actions: &mut ViewsActions,
) {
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
    let (sec_fill, sec_hover, sec_fg) = theme.secondary_button();
    if icons::pill_icon_button(
        ui,
        theme,
        theme.tr("Thêm vào hàng đợi", "Add to queue"),
        12.5,
        sec_fill,
        sec_hover,
        sec_fg,
        13.0,
        |p, c, fg| {
            icons::paint_queue_icon_for_preset(p, c, 13.0, theme.classic.id, fg)
        },
    )
    .clicked()
    {
        actions.enqueue_all = Some(tracks.to_vec());
    }

    let total = tracks.len();
    let downloaded_count = tracks
        .iter()
        .filter(|t| matches!(downloads.status_of(t.id), TrackDownloadStatus::Downloaded))
        .count();
    let active_count = tracks
        .iter()
        .filter(|t| {
            matches!(
                downloads.status_of(t.id),
                TrackDownloadStatus::Queued | TrackDownloadStatus::Downloading { .. }
            )
        })
        .count();
    let all_downloaded = total > 0 && downloaded_count == total;
    let dl_label = if all_downloaded {
        theme.tr("Đã tải xong", "Downloaded").to_string()
    } else if active_count > 0 {
        format!(
            "{} ({downloaded_count}/{total})",
            theme.tr("Đang tải", "Downloading")
        )
    } else {
        theme.tr("Tải playlist", "Download playlist").to_string()
    };
    let resp = icons::pill_icon_button(
        ui,
        theme,
        &dl_label,
        12.5,
        sec_fill,
        sec_hover,
        if all_downloaded { theme.primary } else { sec_fg },
        13.0,
        |p, c, fg| {
            if all_downloaded {
                icons::paint_downloaded_badge_icon(p, c, 13.0, fg);
            } else {
                icons::paint_download_icon(p, c, 13.0, fg);
            }
        },
    );
    if resp.clicked() && !all_downloaded {
        actions.download_playlist_tracks = Some((playlist_id.to_string(), tracks.to_vec()));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bong::models::PlaylistSummary;

    use super::*;
    use crate::ui::classic::pages::test_support::{
        run_all_presets_modes_widths, sample_audio_state, sample_track,
    };
    use crate::ui::state::NavDestination;

    #[test]
    fn playlist_renders_hydrating_and_hydrated_across_all_5_presets_dark_and_light_at_1280_and_640() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<_> = (1..=8_u64)
            .map(|i| sample_track(i, &format!("Set Track {i}"), "Curator"))
            .collect();
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();
        let downloads = DownloadsUiState::default();

        for hydrating in [true, false] {
            let page = PlaylistPageState {
                playlist: PlaylistSummary {
                    id: 555,
                    system_urn: None,
                    title: "Vietmix Nonstop Full 120 Tracks".into(),
                    creator: "DJ Bông".into(),
                    artwork_url: None,
                    permalink_url: "https://soundcloud.com/djbong/sets/nonstop".into(),
                    track_count: 120,
                    is_album: false,
                },
                slots: Vec::new(),
                tracks: tracks.clone(),
                hydrated_map: HashMap::new(),
                total_expected: 120,
                hydrated_count: if hydrating { 55 } else { 120 },
                is_initial_loading: false,
                is_hydrating_more: hydrating,
                error_msg: None,
                previous_nav: NavDestination::Home,
                request_gen: 1,
            };
            run_all_presets_modes_widths(|ctx, theme| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_playlist_view_with_drag(
                        ui,
                        theme,
                        &state,
                        &page,
                        &liked,
                        &downloads,
                        false,
                        &mut artwork,
                        None,
                    );
                });
            });
        }
    }
}
