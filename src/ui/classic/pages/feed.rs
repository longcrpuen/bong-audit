use std::collections::HashSet;
use std::sync::Arc;

use bong::audio::AudioState;
use bong::models::{FeedEntryKind, Track};
use egui::{
    Align, CornerRadius, Frame, Id, Layout, Margin, RichText, Stroke, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::pages::{render_load_more_button, render_playlist_row};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    TRACK_ROW_GAP, apply_download_menu_action, empty_box, frame_download_status,
    render_clickable_track_row_with_status, render_error_banner, render_skeleton_track_rows,
    set_frame_download_status, show_vertical_scroll,
};
use crate::ui::color::unorm_ink;
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{
    AccountUiState, DownloadsUiState, FeedState, NavDestination, ViewsActions,
};

const MAX_PAGED_FEED_ITEMS: usize = 300;

#[allow(clippy::too_many_arguments)]
pub fn render_feed_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    account: &AccountUiState,
    feed: &FeedState,
    liked_ids: &HashSet<u64>,
    downloads: &DownloadsUiState,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    _queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);
    set_frame_download_status(ui.ctx(), Arc::clone(&downloads.status_map));

    let salt = NavDestination::Feed.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                if !account.is_signed_in() {
                    if account.is_loading_profile || account.is_signing_in {
                        ui.label(
                            RichText::new(theme.tr("Bảng tin", "Feed"))
                                .font(theme.display(22.0))
                                .color(theme.on_surface),
                        );
                        ui.add_space(12.0);
                        render_skeleton_track_rows(ui, theme, 6);
                        return;
                    }
                    ui.label(
                        RichText::new(theme.tr("Bảng tin", "Feed"))
                            .font(theme.display(22.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(28.0);
                    let cta_since = arrive::group(ui, "feed_signin_cta");
                    arrive::item(ui, cta_since, 0, arrive::RISE, |ui| {
                        Frame::new()
                            .fill(theme.panel_fill(theme.surface_container))
                            .corner_radius(CornerRadius::same(18))
                            .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                            .inner_margin(Margin::symmetric(28, 32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(theme.tr(
                                            "Đăng nhập SoundCloud để xem bài mới từ nghệ sĩ bạn theo dõi",
                                            "Sign in to SoundCloud to see new releases from artists you follow",
                                        ))
                                        .font(theme.body_font(14.5))
                                        .color(theme.on_surface_variant),
                                    );
                                    ui.add_space(14.0);
                                    let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                                    let btn = egui::Button::new(
                                        RichText::new(theme.tr(
                                            "Đăng nhập SoundCloud",
                                            "Sign in to SoundCloud",
                                        ))
                                        .font(theme.semibold(13.5))
                                        .color(cta_fg),
                                    )
                                    .fill(cta_fill)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(180.0, 38.0))
                                    .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                                    if ui
                                        .add(btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        actions.start_signin_webview = true;
                                    }
                                    let _ = cta_hover;
                                });
                            });
                    });
                    return;
                }

                let visible = feed.visible_items();
                let visible_tracks: Vec<Track> = visible
                    .iter()
                    .filter_map(|item| item.as_track().cloned())
                    .collect();

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(theme.tr("Bảng tin", "Feed"))
                            .font(theme.display(22.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(10.0);

                    let (chip_fill, _, chip_fg) = theme.chip(feed.show_reposts);
                    let repost_btn = egui::Button::new(
                        RichText::new(theme.tr("Hiện Repost", "Show Reposts"))
                            .font(theme.ui_font(13.0))
                            .color(chip_fg),
                    )
                    .fill(chip_fill)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(0.0, theme.classic.chip_height))
                    .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                    if ui
                        .add(repost_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.toggle_feed_reposts = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !visible_tracks.is_empty() {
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
                                actions.set_queue_and_play = Some((visible_tracks.clone(), 0));
                            }
                        }
                    });
                });

                render_error_banner(ui, theme, feed.error_msg.as_deref(), false, &mut actions);
                ui.add_space(12.0);

                if feed.loading && feed.items.is_empty() {
                    render_skeleton_track_rows(ui, theme, 8);
                    return;
                }

                if visible.is_empty() {
                    let empty_msg = if feed.items.is_empty() {
                        theme.tr(
                            "Bảng tin chưa có bài mới nào từ nghệ sĩ bạn theo dõi.",
                            "No new posts in your feed from artists you follow yet.",
                        )
                    } else {
                        theme.tr(
                            "Không có bài gốc nào trong bảng tin hiện tại (bật Hiện Repost để xem thêm).",
                            "No original posts in this feed (enable Show Reposts to see more).",
                        )
                    };
                    empty_box(ui, theme, empty_msg);
                    return;
                }

                let drag_list_id = Id::new("bong_feed_rows_drag");
                let base_row_h = theme.classic.row_look.height + TRACK_ROW_GAP;
                let repost_pill_h = 23.0_f32;
                let origin_y = ui.cursor().min.y;
                let clip = ui.clip_rect();
                let mut vis_start = visible.len();
                let mut vis_end = visible.len();
                let mut top_skip_h = 0.0_f32;
                let mut bot_skip_h = 0.0_f32;
                let mut y_acc = origin_y;
                for (i, item) in visible.iter().enumerate() {
                    let h = base_row_h + if item.is_repost { repost_pill_h } else { 0.0 };
                    let bottom = y_acc + h;
                    if vis_start == visible.len() {
                        if bottom >= clip.top() - base_row_h * 2.0 {
                            vis_start = i;
                        } else {
                            top_skip_h += h;
                        }
                    }
                    if vis_start != visible.len() && y_acc > clip.bottom() + base_row_h * 2.0 {
                        vis_end = i;
                        break;
                    }
                    y_acc = bottom;
                }
                if vis_start > 0 {
                    ui.add_space(top_skip_h);
                }

                const FEED_ARRIVE_CHUNK: usize = 6;
                for (local_idx, item) in visible[vis_start..vis_end].iter().enumerate() {
                    let idx = vis_start + local_idx;
                    let chunk_since =
                        arrive::group(ui, ("feed_rows", feed.show_reposts, idx / FEED_ARRIVE_CHUNK));
                    arrive::item(ui, chunk_since, idx % FEED_ARRIVE_CHUNK, arrive::RISE, |ui| {
                        if item.is_repost {
                            let repost_label = match item.reposted_by.as_deref() {
                                Some(name) if !name.trim().is_empty() => {
                                    format!("{} {name}", theme.tr("Đăng lại bởi", "Reposted by"))
                                }
                                _ => theme.tr("Đã đăng lại", "Reposted").to_string(),
                            };
                            ui.horizontal(|ui| {
                                ui.add_space(6.0);
                                Frame::new()
                                    .fill(unorm_ink(theme.is_light, 0.06))
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::NONE)
                                    .inner_margin(Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(repost_label)
                                                    .font(theme.ui_font(11.0))
                                                    .color(theme.on_surface_variant),
                                            )
                                            .selectable(false),
                                        );
                                    });
                            });
                            ui.add_space(3.0);
                        }

                        match &item.kind {
                            FeedEntryKind::Track(track) => {
                                let is_liked = liked_ids.contains(&track.id);
                                let dl_status = frame_download_status(ui.ctx(), track.id);
                                if let Some(drag) = row_drag.as_deref_mut() {
                                    row_drag::grip(
                                        ui,
                                        drag,
                                        drag_list_id,
                                        idx,
                                        track,
                                        theme.classic.row_look.height,
                                    );
                                }
                                let out = render_clickable_track_row_with_status(
                                    ui,
                                    theme,
                                    artwork,
                                    ("feed_track", idx, track.id, item.is_repost),
                                    &track.title,
                                    &track.artist,
                                    track.duration_ms,
                                    track.artwork_url.as_deref(),
                                    active_id == Some(track.id),
                                    state.is_playing,
                                    is_liked,
                                    dl_status,
                                );
                                if out.row_clicked {
                                    if let Some(pos) =
                                        visible_tracks.iter().position(|t| t.id == track.id)
                                    {
                                        actions.set_queue_and_play =
                                            Some((visible_tracks.clone(), pos));
                                    } else {
                                        actions.set_queue_and_play =
                                            Some((vec![track.clone()], 0));
                                    }
                                } else if out.artist_clicked {
                                    actions.open_artist_by_name =
                                        Some((track.artist.clone(), track.permalink_url.clone()));
                                }
                                if out.play_next_clicked {
                                    actions.play_next = Some(track.clone());
                                }
                                if out.enqueue_clicked {
                                    actions.enqueue = Some(track.clone());
                                }
                                if out.copy_url_clicked {
                                    actions.copy_url = Some(track.permalink_url.clone());
                                }
                                if out.like_clicked {
                                    actions.toggle_like = Some(track.clone());
                                }
                                apply_download_menu_action(
                                    out.download_action,
                                    track,
                                    &mut actions,
                                );
                            }
                            FeedEntryKind::Playlist(pl) => {
                                let pl_out = render_playlist_row(
                                    ui,
                                    theme,
                                    artwork,
                                    ("feed_pl", idx, pl.id, item.is_repost),
                                    pl,
                                );
                                if pl_out.artist_clicked {
                                    actions.open_artist_by_name =
                                        Some((pl.creator.clone(), pl.permalink_url.clone()));
                                } else if pl_out.clicked {
                                    actions.open_playlist_detail = Some(pl.clone());
                                }
                            }
                        }
                    });

                    ui.add_space(TRACK_ROW_GAP);
                }

                if vis_end < visible.len() {
                    for item in &visible[vis_end..] {
                        bot_skip_h +=
                            base_row_h + if item.is_repost { repost_pill_h } else { 0.0 };
                    }
                    ui.add_space(bot_skip_h);
                }

                if let Some(drag) = row_drag {
                    row_drag::carry(ui, drag, drag_list_id, theme, artwork);
                }

                let can_load_more =
                    feed.next_href.is_some() && feed.items.len() < MAX_PAGED_FEED_ITEMS;
                if render_load_more_button(ui, theme, can_load_more, feed.loading_more) {
                    actions.load_more_feed = true;
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    let scroll_y = scroll_out.state.offset.y;
    let content_h = scroll_out.content_size.y;
    let view_h = scroll_out.inner_rect.height();
    let near_bottom = content_h > view_h + 100.0 && (scroll_y + view_h + 260.0) >= content_h;
    if account.is_signed_in()
        && near_bottom
        && feed.next_href.is_some()
        && !feed.loading
        && !feed.loading_more
        && feed.items.len() < MAX_PAGED_FEED_ITEMS
    {
        actions.load_more_feed = true;
    }

    (actions, scroll_y, scroll_out.id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bong::models::{AccountProfile, FeedEntryKind, FeedItem, PlaylistSummary};

    use super::*;
    use crate::ui::classic::pages::test_support::{
        run_all_presets_modes_widths, sample_audio_state, sample_track,
    };

    fn sample_profile() -> AccountProfile {
        AccountProfile {
            id: 42,
            username: "Bông Listener".into(),
            full_name: Some("Bông".into()),
            permalink: "bong-listener".into(),
            permalink_url: "https://soundcloud.com/bong-listener".into(),
            avatar_url: None,
            followers_count: 10,
            followings_count: 25,
            track_count: 1,
            playlist_count: 2,
        }
    }

    #[test]
    fn feed_renders_signed_out_cta_and_signed_in_items_with_repost_filter() {
        let state = sample_audio_state(None);
        let liked_ids = HashSet::new();
        let downloads = DownloadsUiState::default();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");

        // 1. Signed-out CTA across all 5 presets, dark & light, 1280px & 640px.
        let signed_out = AccountUiState::default();
        let empty_feed = FeedState::default();
        run_all_presets_modes_widths(|ctx, theme| {
            let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_feed_view_with_drag(
                    ui,
                    theme,
                    &state,
                    &signed_out,
                    &empty_feed,
                    &liked_ids,
                    &downloads,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });

        // 2. Signed-in feed with track, track-repost, playlist, and playlist-repost.
        let signed_in = AccountUiState {
            profile: Some(sample_profile()),
            ..Default::default()
        };
        let mut feed = FeedState {
            items: vec![
                FeedItem {
                    kind: FeedEntryKind::Track(sample_track(1, "Original Drop", "Artist A")),
                    is_repost: false,
                    reposted_by: None,
                    created_at: "2026-12-15T10:00:00Z".into(),
                },
                FeedItem {
                    kind: FeedEntryKind::Track(sample_track(2, "Reposted Gem", "Artist B")),
                    is_repost: true,
                    reposted_by: Some("DJ Repost".into()),
                    created_at: "2026-12-15T09:00:00Z".into(),
                },
                FeedItem {
                    kind: FeedEntryKind::Playlist(PlaylistSummary {
                        id: 500,
                        system_urn: None,
                        title: "Weekend Mix".into(),
                        creator: "Curator".into(),
                        artwork_url: None,
                        permalink_url: "https://soundcloud.com/curator/sets/weekend".into(),
                        track_count: 8,
                        is_album: false,
                    }),
                    is_repost: true,
                    reposted_by: Some("Friend".into()),
                    created_at: "2026-12-15T08:00:00Z".into(),
                },
            ],
            show_reposts: true,
            loaded: true,
            ..Default::default()
        };
        assert_eq!(feed.visible_items().len(), 3);

        run_all_presets_modes_widths(|ctx, theme| {
            let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_feed_view_with_drag(
                    ui,
                    theme,
                    &state,
                    &signed_in,
                    &feed,
                    &liked_ids,
                    &downloads,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });

        // 3. Toggling `show_reposts = false` filters reposts cleanly without mutating `items`.
        feed.show_reposts = false;
        let filtered = feed.visible_items();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].as_track().unwrap().id, 1);
        assert_eq!(feed.items.len(), 3);
    }
}
