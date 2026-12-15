use std::collections::HashSet;
use std::sync::Arc;

use bong::audio::AudioState;
use bong::models::{DownloadedTrack, PlayHistoryEntry, Track, format_bytes_human};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText, Sense,
    Stroke, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::pages::{
    render_artist_row, render_load_more_button, render_playlist_row,
};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SQUARE_CARD_GAP, TRACK_ROW_GAP, TRACK_THUMB_PX, SmoothShelf, apply_download_menu_action,
    clickable_artist_label, current_bar_color, empty_box, frame_download_status,
    is_pointer_dragging, is_row_menu_open, paint_artwork_thumb_at, paint_current_row_left_bar,
    paint_row_thumb_overlay, render_clickable_track_row_with_status, render_shelf_header,
    render_skeleton_track_rows, render_square_track_card_with_download,
    render_track_context_menu_button_with_download, render_track_rows_slice_draggable, row_hover_t,
    row_pill_fill_for_theme_with_look, scaled_row_rect, set_frame_download_status,
    show_vertical_scroll, square_card_size, visible_rows_range,
};
use crate::ui::color::unorm_ink;
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{
    AccountUiState, DownloadsUiState, LibrarySubTab, NavDestination, TrackDownloadStatus,
    ViewsActions, format_duration_ms,
};

const MAX_PAGED_LIBRARY_ITEMS: usize = 300;

#[allow(clippy::too_many_arguments)]
pub fn render_library_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    sub_tab: LibrarySubTab,
    account: &AccountUiState,
    liked_tracks: &[Track],
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    downloads: &mut DownloadsUiState,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);
    set_frame_download_status(ui.ctx(), Arc::clone(&downloads.status_map));

    let salt = NavDestination::Library.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.label(
                        RichText::new(theme.tr("Thư viện", "Library"))
                            .font(theme.display(22.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(4.0);

                    let playlists_label = if account.is_signed_in() {
                        format!(
                            "{} ({})",
                            theme.tr("Playlist", "Playlists"),
                            account.playlists.items.len()
                        )
                    } else {
                        theme.tr("Playlist", "Playlists").to_string()
                    };
                    let followings_label = if account.is_signed_in() {
                        format!(
                            "{} ({})",
                            theme.tr("Đang theo dõi", "Followings"),
                            account.followings.items.len()
                        )
                    } else {
                        theme.tr("Đang theo dõi", "Followings").to_string()
                    };
                    for (tab, label) in [
                        (
                            LibrarySubTab::History,
                            format!("{} ({})", theme.tr("Lịch sử", "History"), history.len()),
                        ),
                        (
                            LibrarySubTab::Liked,
                            format!("{} ({})", theme.tr("Đã thích", "Likes"), liked_tracks.len()),
                        ),
                        (LibrarySubTab::Playlists, playlists_label),
                        (LibrarySubTab::Followings, followings_label),
                        (
                            LibrarySubTab::Downloads,
                            format!(
                                "{} ({})",
                                theme.tr("Đã tải xuống", "Downloads"),
                                downloads.items.len()
                            ),
                        ),
                    ] {
                        let selected = sub_tab == tab;
                        let (chip_fill, _, chip_fg) = theme.chip(selected);
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .font(theme.ui_font(13.0))
                                .color(chip_fg),
                        )
                        .fill(chip_fill)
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
                            LibrarySubTab::Playlists | LibrarySubTab::Followings => Vec::new(),
                            LibrarySubTab::Downloads => filter_downloaded_items(
                                &downloads.items,
                                &downloads.filter_query,
                            )
                            .into_iter()
                            .map(DownloadedTrack::to_track)
                            .collect(),
                        };
                        let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                        if !play_all_tracks.is_empty()
                            && icons::pill_icon_button(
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
                            actions.set_queue_and_play = Some((play_all_tracks, 0));
                        }
                        let (sec_fill, _, sec_fg) = theme.secondary_button();
                        if sub_tab == LibrarySubTab::Downloads
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(theme.tr("Mở thư mục", "Open folder"))
                                            .font(theme.medium(12.0))
                                            .color(sec_fg),
                                    )
                                    .fill(sec_fill)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(0.0, theme.classic.chip_height))
                                    .corner_radius(CornerRadius::same(theme.classic.chip_radius)),
                                )
                                .clicked()
                        {
                            actions.open_downloads_dir = true;
                        }
                        if sub_tab == LibrarySubTab::History
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(theme.tr("Làm mới", "Refresh"))
                                            .font(theme.medium(12.0))
                                            .color(sec_fg),
                                    )
                                    .fill(sec_fill)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(0.0, theme.classic.chip_height))
                                    .corner_radius(CornerRadius::same(theme.classic.chip_radius)),
                                )
                                .clicked()
                        {
                            actions.refresh_history = true;
                        }
                    });
                });
                ui.add_space(14.0);

                match sub_tab {
                    LibrarySubTab::Liked => {
                        if liked_tracks.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr("Chưa có bài hát đã thích nào.", "No liked tracks yet."),
                            );
                        } else {
                            let shelf_id = "lib_liked_highlights_shelf";
                            render_shelf_header(
                                ui,
                                theme,
                                theme.tr("Yêu thích nổi bật", "Liked highlights"),
                                shelf_id,
                                true,
                            );
                            ui.add_space(8.0);
                            let highlights = &liked_tracks[..liked_tracks.len().min(10)];
                            let card_sz = square_card_size(ui.ctx(), theme);
                            let liked_hl_list_id = Id::new("bong_lib_liked_hl_drag");
                            let shelf_since = arrive::group(ui, "lib_liked_highlights");
                            SmoothShelf::new(shelf_id, theme)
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
                                                            liked_hl_list_id,
                                                            idx,
                                                            track,
                                                            card_rect,
                                                        );
                                                    }
                                                }
                                                let dl_status = frame_download_status(ui.ctx(), track.id);
                                                let card_out = render_square_track_card_with_download(
                                                    ui,
                                                    theme,
                                                    artwork,
                                                    ("lib_liked_card", track.id),
                                                    &track.title,
                                                    &track.artist,
                                                    track.artwork_url.as_deref(),
                                                    active_id == Some(track.id),
                                                    state.is_playing,
                                                    true,
                                                    dl_status,
                                                );
                                                ui.set_opacity(prev_op);
                                                if card_out.play_next_clicked {
                                                    actions.play_next = Some(track.clone());
                                                }
                                                if card_out.enqueue_clicked {
                                                    actions.enqueue = Some(track.clone());
                                                }
                                                if card_out.copy_url_clicked {
                                                    actions.copy_url =
                                                        Some(track.permalink_url.clone());
                                                }
                                                apply_download_menu_action(
                                                    card_out.download_action,
                                                    track,
                                                    &mut actions,
                                                );
                                                if card_out.artist_clicked {
                                                    actions.open_artist_by_name = Some((
                                                        track.artist.clone(),
                                                        track.permalink_url.clone(),
                                                    ));
                                                } else if card_out.clicked {
                                                    actions.set_queue_and_play =
                                                        Some((liked_tracks.to_vec(), idx));
                                                }
                                            });
                                        }
                                    });
                                });
                            if let Some(drag) = row_drag.as_deref_mut() {
                                row_drag::carry(ui, drag, liked_hl_list_id, theme, artwork);
                            }

                            ui.add_space(18.0);
                            ui.label(
                                RichText::new(theme.tr("Tất cả bài đã thích", "All liked tracks"))
                                    .font(theme.display(18.0))
                                    .color(theme.on_surface),
                            );
                            ui.add_space(6.0);
                            render_track_rows_slice_draggable(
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
                                row_drag.as_deref_mut(),
                                &mut actions,
                            );
                            let can_load_more_likes = account.is_signed_in()
                                && account.likes_next_href.is_some()
                                && liked_tracks.len() < MAX_PAGED_LIBRARY_ITEMS;
                            if render_load_more_button(
                                ui,
                                theme,
                                can_load_more_likes,
                                account.likes_loading_more,
                            ) {
                                actions.load_more_my_likes = true;
                            }
                        }
                    }
                    LibrarySubTab::Playlists => {
                        if !account.is_signed_in() {
                            render_library_signin_prompt(
                                ui,
                                theme,
                                theme.tr(
                                    "Đăng nhập SoundCloud để xem và phát Playlist của bạn",
                                    "Sign in to SoundCloud to view and play your Playlists",
                                ),
                                &mut actions,
                            );
                        } else if account.playlists.loading && account.playlists.items.is_empty() {
                            render_skeleton_track_rows(ui, theme, 6);
                        } else if account.playlists.items.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Tài khoản chưa có playlist nào.",
                                    "Your account has no playlists yet.",
                                ),
                            );
                        } else {
                            let pl_items = &account.playlists.items;
                            let row_step = theme.classic.row_look.height + TRACK_ROW_GAP;
                            let (vis_start, vis_end) = visible_rows_range(
                                pl_items.len(),
                                ui.cursor().min.y,
                                row_step,
                                ui.clip_rect(),
                            );
                            if vis_start > 0 {
                                ui.add_space(vis_start as f32 * row_step);
                            }
                            const LIB_PL_CHUNK: usize = 6;
                            for (local_idx, pl) in pl_items[vis_start..vis_end].iter().enumerate() {
                                let idx = vis_start + local_idx;
                                let chunk_since =
                                    arrive::group(ui, ("lib_my_playlists", idx / LIB_PL_CHUNK));
                                arrive::item(
                                    ui,
                                    chunk_since,
                                    idx % LIB_PL_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                        let out = render_playlist_row(
                                            ui,
                                            theme,
                                            artwork,
                                            ("lib_my_pl", idx, pl.id),
                                            pl,
                                        );
                                        if out.artist_clicked {
                                            actions.open_artist_by_name = Some((
                                                pl.creator.clone(),
                                                pl.permalink_url.clone(),
                                            ));
                                        } else if out.clicked {
                                            actions.open_playlist_detail = Some(pl.clone());
                                        }
                                    },
                                );
                                ui.add_space(TRACK_ROW_GAP);
                            }
                            if vis_end < pl_items.len() {
                                ui.add_space((pl_items.len() - vis_end) as f32 * row_step);
                            }
                            let can_more = account.playlists.next_href.is_some()
                                && pl_items.len() < MAX_PAGED_LIBRARY_ITEMS;
                            if render_load_more_button(
                                ui,
                                theme,
                                can_more,
                                account.playlists.loading_more,
                            ) {
                                actions.load_more_my_playlists = true;
                            }
                        }
                    }
                    LibrarySubTab::Followings => {
                        if !account.is_signed_in() {
                            render_library_signin_prompt(
                                ui,
                                theme,
                                theme.tr(
                                    "Đăng nhập SoundCloud để xem danh sách nghệ sĩ bạn đang theo dõi",
                                    "Sign in to SoundCloud to see the artists you follow",
                                ),
                                &mut actions,
                            );
                        } else if account.followings.loading && account.followings.items.is_empty() {
                            render_skeleton_track_rows(ui, theme, 6);
                        } else if account.followings.items.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Bạn chưa theo dõi nghệ sĩ nào.",
                                    "You are not following any artists yet.",
                                ),
                            );
                        } else {
                            let artists = &account.followings.items;
                            let row_step = theme.classic.row_look.height + TRACK_ROW_GAP;
                            let (vis_start, vis_end) = visible_rows_range(
                                artists.len(),
                                ui.cursor().min.y,
                                row_step,
                                ui.clip_rect(),
                            );
                            if vis_start > 0 {
                                ui.add_space(vis_start as f32 * row_step);
                            }
                            const LIB_FOLLOW_CHUNK: usize = 6;
                            for (local_idx, artist) in artists[vis_start..vis_end].iter().enumerate()
                            {
                                let idx = vis_start + local_idx;
                                let chunk_since = arrive::group(
                                    ui,
                                    ("lib_my_followings", idx / LIB_FOLLOW_CHUNK),
                                );
                                arrive::item(
                                    ui,
                                    chunk_since,
                                    idx % LIB_FOLLOW_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                        if render_artist_row(
                                            ui,
                                            theme,
                                            artwork,
                                            ("lib_my_following", idx, artist.id),
                                            artist,
                                        ) {
                                            actions.open_artist_detail = Some(artist.clone());
                                        }
                                    },
                                );
                                ui.add_space(TRACK_ROW_GAP);
                            }
                            if vis_end < artists.len() {
                                ui.add_space((artists.len() - vis_end) as f32 * row_step);
                            }
                            let can_more = account.followings.next_href.is_some()
                                && artists.len() < MAX_PAGED_LIBRARY_ITEMS;
                            if render_load_more_button(
                                ui,
                                theme,
                                can_more,
                                account.followings.loading_more,
                            ) {
                                actions.load_more_my_followings = true;
                            }
                        }
                    }
                    LibrarySubTab::History => {
                        if history.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr("Chưa có lịch sử nghe.", "No listening history yet."),
                            );
                        } else {
                            let mut seen_ids = HashSet::new();
                            let deduped_highlights: Vec<&PlayHistoryEntry> = history
                                .iter()
                                .filter(|entry| seen_ids.insert(entry.track_id))
                                .take(10)
                                .collect();

                            let shelf_id = "lib_history_highlights_shelf";
                            render_shelf_header(
                                ui,
                                theme,
                                theme.tr("Nổi bật gần đây", "Recent highlights"),
                                shelf_id,
                                true,
                            );
                            ui.add_space(8.0);
                            let card_sz = square_card_size(ui.ctx(), theme);
                            let hist_hl_list_id = Id::new("bong_lib_hist_hl_drag");
                            let shelf_since = arrive::group(ui, "lib_history_highlights");
                            SmoothShelf::new(shelf_id, theme)
                                .card_stride(card_sz.x + SQUARE_CARD_GAP)
                                .reset(reset_scroll)
                                .drag_scroll(!queue_drawer_open)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                        for (idx, entry) in deduped_highlights.iter().enumerate() {
                                            let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                                            if !ui.is_rect_visible(card_rect) {
                                                ui.allocate_space(card_sz);
                                                continue;
                                            }
                                            arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
                                                let prev_op = ui.opacity();
                                                if queue_drawer_open {
                                                    if let Some(drag) = row_drag.as_deref_mut() {
                                                        let entry_track = (*entry).to_track();
                                                        row_drag::grip_rect(
                                                            ui,
                                                            drag,
                                                            hist_hl_list_id,
                                                            idx,
                                                            &entry_track,
                                                            card_rect,
                                                        );
                                                    }
                                                }
                                                let dl_status =
                                                    frame_download_status(ui.ctx(), entry.track_id);
                                                let card_out = render_square_track_card_with_download(
                                                    ui,
                                                    theme,
                                                    artwork,
                                                    ("lib_hist_card", entry.track_id),
                                                    &entry.title,
                                                    &entry.artist,
                                                    entry.artwork_url.as_deref(),
                                                    active_id == Some(entry.track_id),
                                                    state.is_playing,
                                                    true,
                                                    dl_status,
                                                );
                                                ui.set_opacity(prev_op);
                                                if card_out.play_next_clicked {
                                                    actions.play_next = Some((*entry).to_track());
                                                }
                                                if card_out.enqueue_clicked {
                                                    actions.enqueue = Some((*entry).to_track());
                                                }
                                                if card_out.copy_url_clicked {
                                                    actions.copy_url =
                                                        Some(entry.permalink_url.clone());
                                                }
                                                if let Some(dl_act) = card_out.download_action {
                                                    let t = (*entry).to_track();
                                                    apply_download_menu_action(
                                                        Some(dl_act),
                                                        &t,
                                                        &mut actions,
                                                    );
                                                }
                                                if card_out.artist_clicked {
                                                    actions.open_artist_by_name = Some((
                                                        entry.artist.clone(),
                                                        entry.permalink_url.clone(),
                                                    ));
                                                } else if card_out.clicked {
                                                    actions.play_history_entry =
                                                        Some((*entry).clone());
                                                }
                                            });
                                        }
                                    });
                                });
                            if let Some(drag) = row_drag.as_deref_mut() {
                                row_drag::carry(ui, drag, hist_hl_list_id, theme, artwork);
                            }

                            ui.add_space(18.0);
                            ui.label(
                                RichText::new(theme.tr("Lịch sử phát", "Play history"))
                                    .font(theme.display(18.0))
                                    .color(theme.on_surface),
                            );
                            ui.add_space(6.0);

                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let row_h = theme.classic.row_look.height;
                            let stride = row_h + TRACK_ROW_GAP;
                            let list_id = Id::new("bong_lib_history_drag");
                            let (first, last) = visible_rows_range(
                                history.len(),
                                ui.cursor().min.y,
                                stride,
                                ui.clip_rect(),
                            );

                            if first > 0 {
                                let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                            }

                            const LIB_HIST_CHUNK: usize = 6;
                            for (idx, entry) in history.iter().enumerate().take(last).skip(first) {
                                let hist_since =
                                    arrive::group(ui, ("lib_history", idx / LIB_HIST_CHUNK));
                                arrive::item(
                                    ui,
                                    hist_since,
                                    idx % LIB_HIST_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                    let prev_op = ui.opacity();
                                    if let Some(drag) = row_drag.as_deref_mut() {
                                        let entry_track = entry.to_track();
                                        row_drag::grip(ui, drag, list_id, idx, &entry_track, row_h);
                                    }
                                    let is_active = active_id == Some(entry.track_id);
                                    let is_liked = liked_ids.contains(&entry.track_id);
                                    let dl_status = frame_download_status(ui.ctx(), entry.track_id);
                                    let outcome = render_clickable_track_row_with_status(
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
                                        dl_status,
                                    );
                                    ui.set_opacity(prev_op);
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
                                    if let Some(dl_act) = outcome.download_action {
                                        let t = entry.to_track();
                                        apply_download_menu_action(Some(dl_act), &t, &mut actions);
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
                            if let Some(drag) = row_drag {
                                row_drag::carry(ui, drag, list_id, theme, artwork);
                            }
                        }
                    }
                    LibrarySubTab::Downloads => {
                        render_downloads_subtab(
                            ui,
                            theme,
                            state,
                            liked_ids,
                            downloads,
                            artwork,
                            row_drag,
                            &mut actions,
                        );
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

fn filter_downloaded_items<'a>(
    items: &'a [DownloadedTrack],
    filter_query: &str,
) -> Vec<&'a DownloadedTrack> {
    let q = filter_query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return items.iter().collect();
    }
    items
        .iter()
        .filter(|item| {
            item.title.to_ascii_lowercase().contains(&q)
                || item.artist.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn render_downloads_subtab(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    downloads: &mut DownloadsUiState,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    let active_id = state.active_track.as_ref().map(|t| t.id);

    // Summary + lightweight local filter bar
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.spacing_mut().item_spacing.y = 8.0;

        let summary_text = format!(
            "{} {} • {}",
            downloads.items.len(),
            theme.tr("bài hát", "tracks"),
            format_bytes_human(downloads.total_bytes)
        );
        ui.label(
            RichText::new(summary_text)
                .font(theme.medium(13.0))
                .color(theme.on_surface_variant),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !downloads.filter_query.is_empty() {
                let clear_resp = icons::icon_only_button(
                    ui,
                    vec2(26.0, 26.0),
                    CornerRadius::same(13),
                    unorm_ink(theme.is_light, 0.06),
                    unorm_ink(theme.is_light, 0.14),
                    Some(theme.tr("Xóa bộ lọc", "Clear filter")),
                    |p, c, _| icons::paint_close_icon(p, c, 12.0, theme.on_surface_variant),
                );
                if clear_resp.clicked() {
                    downloads.filter_query.clear();
                }
            }

            let filter_w = ui.available_width().clamp(160.0, 280.0);
            Frame::new()
                .fill(unorm_ink(theme.is_light, 0.06))
                .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.10)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width(filter_w);
                    ui.add(
                        egui::TextEdit::singleline(&mut downloads.filter_query)
                            .frame(false)
                            .font(theme.body_font(12.5))
                            .text_color(theme.on_surface)
                            .hint_text(
                                RichText::new(theme.tr(
                                    "Lọc theo tên bài hoặc nghệ sĩ...",
                                    "Filter by track or artist...",
                                ))
                                .font(theme.body_font(12.5))
                                .color(theme.on_surface_variant),
                            ),
                    );
                });
        });
    });

    // Active download jobs (shown only while queued or downloading)
    if !downloads.active.is_empty() {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} ({})",
                    theme.tr("Đang tải xuống", "Downloading"),
                    downloads.active.len()
                ))
                .font(theme.display(16.0))
                .color(theme.on_surface),
            );
            if downloads.active.len() >= 2 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (sec_fill, _, sec_fg) = theme.secondary_button();
                    let btn = egui::Button::new(
                        RichText::new(theme.tr("Hủy tất cả", "Cancel all"))
                            .font(theme.medium(12.0))
                            .color(sec_fg),
                    )
                    .fill(sec_fill)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(0.0, 28.0))
                    .corner_radius(CornerRadius::same(12));
                    if ui.add(btn).clicked() {
                        actions.cancel_all_downloads = true;
                    }
                });
            }
        });
        ui.add_space(6.0);

        let active_since = arrive::group(ui, "lib_downloads_active");
        for (job_idx, job) in downloads.active.iter().enumerate() {
            arrive::item(ui, active_since, job_idx, arrive::RISE, |ui| {
                Frame::new()
                    .fill(theme.panel_fill(theme.surface_container))
                    .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let art_sz = vec2(38.0, 38.0);
                            let (art_rect, _) = ui.allocate_exact_size(art_sz, Sense::empty());
                            paint_artwork_thumb_at(
                                ui,
                                artwork,
                                job.track.artwork_url.as_deref(),
                                job.track.title.chars().next(),
                                art_rect,
                                CornerRadius::same(theme.classic.thumb_radius),
                                theme,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            );
                            ui.add_space(10.0);

                            let cancel_w = 64.0_f32;
                            let center_w = (ui.available_width() - cancel_w - 12.0).max(80.0);
                            ui.allocate_ui_with_layout(
                                vec2(center_w, 38.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&job.track.title)
                                                    .font(theme.semibold(13.5))
                                                    .color(theme.on_surface),
                                            )
                                            .truncate(),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let pct_text = if !job.started {
                                                theme.tr("Đang chờ...", "Queued...").to_string()
                                            } else if job.progress > 0.0 {
                                                format!("{}%", (job.progress * 100.0).round() as u32)
                                            } else {
                                                format_bytes_human(job.bytes_downloaded)
                                            };
                                            ui.label(
                                                RichText::new(pct_text)
                                                    .font(theme.regular(11.5))
                                                    .color(theme.primary),
                                            );
                                        });
                                    });

                                    let bar_w = ui.available_width().max(60.0);
                                    let (bar_rect, _) =
                                        ui.allocate_exact_size(vec2(bar_w, 4.0), Sense::empty());
                                    ui.painter().rect_filled(
                                        bar_rect,
                                        CornerRadius::same(2),
                                        unorm_ink(theme.is_light, 0.12),
                                    );
                                    let frac = if job.started {
                                        job.progress.clamp(0.06, 1.0)
                                    } else {
                                        0.06
                                    };
                                    let fill_rect = Rect::from_min_size(
                                        bar_rect.min,
                                        vec2((bar_rect.width() * frac).max(6.0), bar_rect.height()),
                                    );
                                    ui.painter().rect_filled(
                                        fill_rect,
                                        CornerRadius::same(2),
                                        theme.primary,
                                    );
                                },
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (sec_fill, _, sec_fg) = theme.secondary_button();
                                let cancel_btn = egui::Button::new(
                                    RichText::new(theme.tr("Hủy", "Cancel"))
                                        .font(theme.medium(12.0))
                                        .color(sec_fg),
                                )
                                .fill(sec_fill)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(52.0, 28.0))
                                .corner_radius(CornerRadius::same(10));
                                let resp = ui.add(cancel_btn);
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    actions.cancel_download = Some(job.track.id);
                                }
                            });
                        });
                    });
            });
            ui.add_space(6.0);
        }
    }

    ui.add_space(10.0);
    let filtered = filter_downloaded_items(&downloads.items, &downloads.filter_query);
    if downloads.items.is_empty() {
        empty_box(
            ui,
            theme,
            theme.tr(
                "Chưa có bài hát nào được tải xuống. Nhấn ⋮ ở bài hát hoặc 'Tải playlist' để nghe ngoại tuyến.",
                "No downloaded tracks yet. Click ⋮ on a track or 'Download playlist' for offline playback.",
            ),
        );
        return;
    }
    if filtered.is_empty() {
        empty_box(
            ui,
            theme,
            theme.tr(
                "Không tìm thấy bài hát đã tải phù hợp.",
                "No matching downloaded tracks found.",
            ),
        );
        return;
    }

    let queue_tracks: Vec<Track> = filtered.iter().map(|d| d.to_track()).collect();
    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
    let row_h = theme.classic.row_look.height;
    let stride = row_h + TRACK_ROW_GAP;
    let list_id = Id::new("bong_lib_downloads_drag");
    let (first, last) =
        visible_rows_range(filtered.len(), ui.cursor().min.y, stride, ui.clip_rect());

    if first > 0 {
        let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
    }

    const LIB_DL_CHUNK: usize = 6;
    for (idx, item) in filtered.iter().enumerate().take(last).skip(first) {
        let track = &queue_tracks[idx];
        let dl_since = arrive::group(ui, ("lib_downloads", idx / LIB_DL_CHUNK));
        arrive::item(ui, dl_since, idx % LIB_DL_CHUNK, arrive::RISE, |ui| {
            let prev_op = ui.opacity();
            if let Some(drag) = row_drag.as_deref_mut() {
                row_drag::grip(ui, drag, list_id, idx, track, row_h);
            }
            let outcome = render_downloaded_track_row(
                ui,
                theme,
                artwork,
                ("lib_download_row", item.track_id),
                item,
                track,
                active_id == Some(item.track_id),
                state.is_playing,
                liked_ids.contains(&item.track_id),
            );
            ui.set_opacity(prev_op);
            if outcome.artist_clicked {
                actions.open_artist_by_name = Some((
                    item.artist.clone(),
                    item.artist_url.clone().unwrap_or_default(),
                ));
            }
            if outcome.play_next_clicked {
                actions.play_next = Some(track.clone());
            }
            if outcome.enqueue_clicked {
                actions.enqueue = Some(track.clone());
            }
            if outcome.copy_url_clicked {
                if let Some(ref url) = item.artist_url {
                    actions.copy_url = Some(url.clone());
                }
            }
            if outcome.like_clicked {
                actions.toggle_like = Some(track.clone());
            }
            if outcome.reveal_clicked {
                actions.reveal_download = Some(item.track_id);
            }
            if outcome.remove_clicked {
                actions.remove_download = Some(item.track_id);
            } else if outcome.row_clicked {
                actions.set_queue_and_play = Some((queue_tracks.clone(), idx));
            }
        });
    }

    if last < filtered.len() {
        let rem = filtered.len() - last;
        let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
    }
    if let Some(drag) = row_drag {
        row_drag::carry(ui, drag, list_id, theme, artwork);
    }
}

struct DownloadedRowOutcome {
    row_clicked: bool,
    artist_clicked: bool,
    play_next_clicked: bool,
    enqueue_clicked: bool,
    copy_url_clicked: bool,
    like_clicked: bool,
    remove_clicked: bool,
    reveal_clicked: bool,
}

#[allow(clippy::too_many_arguments)]
fn render_downloaded_track_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl std::hash::Hash,
    item: &DownloadedTrack,
    track: &Track,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
) -> DownloadedRowOutcome {
    let row_w = ui.available_width();
    let look = theme.classic.row_look;
    let base_id = ui.make_persistent_id(id_salt);
    let menu_id = base_id.with("menu");
    let heart_id = base_id.with("heart");

    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, look.height), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return DownloadedRowOutcome {
            row_clicked: false,
            artist_clicked: false,
            play_next_clicked: false,
            enqueue_clicked: false,
            copy_url_clicked: false,
            like_clicked: false,
            remove_clicked: false,
            reveal_clicked: false,
        };
    }

    let menu_open = is_row_menu_open(ui.ctx(), menu_id);
    let dragging = is_pointer_dragging(ui);
    let pointer_in = !dragging && ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = row_hover_t(
        ui,
        base_id.with("hov"),
        pointer_in || menu_open,
        theme.scaled_anim_secs(0.10),
    );
    let pill_rect = scaled_row_rect(row_rect, look.hover_scale, hover_t);
    if let Some(fill) = row_pill_fill_for_theme_with_look(theme, look, is_active, hover_t) {
        ui.painter().rect_filled(
            pill_rect,
            CornerRadius::same(look.radius),
            fill.gamma_multiply(ui.opacity()),
        );
    }
    if is_active && look.current_bar_px > 0.0 {
        paint_current_row_left_bar(
            ui.painter(),
            pill_rect,
            look.current_bar_px,
            current_bar_color(theme),
            ui.opacity(),
        );
    }

    let cy = pill_rect.center().y;
    let pad_x = 12.0_f32;
    let art_dim = TRACK_THUMB_PX;
    let thumb_rounding = CornerRadius::same(theme.classic.thumb_radius);
    let art_rect = Rect::from_min_size(
        pos2(pill_rect.left() + pad_x, cy - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    let cover_key = track.artwork_url.as_deref();
    paint_artwork_thumb_at(
        ui,
        artwork,
        cover_key,
        item.title.chars().next(),
        art_rect,
        thumb_rounding,
        theme,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    );
    paint_row_thumb_overlay(
        ui,
        base_id.with("eq"),
        art_rect,
        thumb_rounding,
        is_active,
        is_playing,
        pointer_in,
        look.image_dim,
    );

    let show_badge = row_w >= 460.0;
    let right_w = if show_badge { 236.0 } else { 142.0 };
    let right_rect = Rect::from_min_max(
        pos2(
            (pill_rect.right() - pad_x - right_w).max(art_rect.right() + 14.0),
            pill_rect.top(),
        ),
        pos2(pill_rect.right() - pad_x, pill_rect.bottom()),
    );

    let text_x = art_rect.right() + 14.0;
    let text_w = (right_rect.left() - text_x - 8.0).max(48.0);
    let title_color = if is_active {
        let cover_acc = cover_key.and_then(|u| artwork.accent_color(u));
        theme.active_row_title_color(cover_acc)
    } else {
        theme.on_surface
    };

    let title_font = if is_active {
        theme.bold(14.5)
    } else {
        theme.semibold(14.5)
    };
    let mut title_job = egui::text::LayoutJob::simple_singleline(
        item.title.clone(),
        title_font,
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter()
        .galley(pos2(text_x, cy - 18.0), title_galley, title_color);

    let mut secondary_interacted = false;
    let mut artist_clicked = false;
    if !item.artist.trim().is_empty() {
        let artist_rect = Rect::from_min_size(pos2(text_x, cy + 2.0), vec2(text_w, 18.0));
        let mut artist_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(artist_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let artist_resp = clickable_artist_label(&mut artist_ui, theme, &item.artist, 13.0);
        if artist_resp.clicked() {
            artist_clicked = true;
            secondary_interacted = true;
        } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
            secondary_interacted = true;
        }
    }

    let mut like_clicked = false;
    let mut remove_clicked = false;
    let mut reveal_clicked = false;

    let (play_next_clicked, enqueue_clicked, copy_url_clicked) = {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 5.0;

        let (pn, enq, copy, _, menu_interacted, dl_act) =
            render_track_context_menu_button_with_download(
                ui,
                theme,
                menu_id,
                pointer_in,
                vec2(28.0, 28.0),
                18.0,
                TrackDownloadStatus::Downloaded,
            );
        match dl_act {
            Some(crate::ui::state::DownloadMenuAction::Remove) => remove_clicked = true,
            Some(crate::ui::state::DownloadMenuAction::Reveal) => reveal_clicked = true,
            _ => {}
        }
        if menu_interacted {
            secondary_interacted = true;
        }

        if pointer_in || menu_open {
            let rm_resp = icons::icon_only_button(
                ui,
                vec2(28.0, 28.0),
                CornerRadius::same(14),
                Color32::TRANSPARENT,
                theme.error_container,
                Some(theme.tr("Xóa bản tải", "Remove download")),
                |p, c, hovered| {
                    let fg = if hovered {
                        theme.error
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_trash_icon(p, c, 16.5, fg);
                },
            );
            if rm_resp.clicked() {
                remove_clicked = true;
                secondary_interacted = true;
            } else if rm_resp.hovered() || rm_resp.is_pointer_button_down_on() {
                secondary_interacted = true;
            }
        } else {
            ui.allocate_exact_size(vec2(28.0, 28.0), Sense::empty());
        }

        if pointer_in || is_liked || menu_open {
            let (heart_act, heart_resp) = icons::borderless_heart_button(
                ui,
                heart_id,
                is_liked,
                vec2(28.0, 28.0),
                18.0,
                theme,
            );
            if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                like_clicked = true;
            }
            if heart_resp.clicked()
                || heart_resp.is_pointer_button_down_on()
                || heart_resp.hovered()
            {
                secondary_interacted = true;
            }
        } else {
            ui.allocate_exact_size(vec2(28.0, 28.0), Sense::empty());
        }

        ui.add(
            egui::Label::new(
                RichText::new(format_duration_ms(item.duration_ms))
                    .font(theme.regular(12.0))
                    .color(theme.text_faint),
            )
            .selectable(false),
        );

        if show_badge {
            paint_format_badge(ui, theme, &item.format_badge());
        }
        (pn, enq, copy)
    };

    DownloadedRowOutcome {
        row_clicked: !secondary_interacted && row_resp.clicked(),
        artist_clicked,
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        like_clicked,
        remove_clicked,
        reveal_clicked,
    }
}

/// Fixed-height (21px) vertically centered pill; never stretches to the row height.
fn paint_format_badge(ui: &mut egui::Ui, theme: &BongTheme, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        theme.regular(11.0),
        theme.on_surface_variant,
    );
    let size = vec2(galley.size().x + 16.0, 21.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), unorm_ink(theme.is_light, 0.08));
    let pos = rect.center() - galley.size() * 0.5;
    ui.painter().galley(pos, galley, theme.on_surface_variant);
}

fn render_library_signin_prompt(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    message: &str,
    actions: &mut ViewsActions,
) {
    ui.add_space(12.0);
    let cta_since = arrive::group(ui, "lib_signin_cta");
    arrive::item(ui, cta_since, 0, arrive::RISE, |ui| {
        Frame::new()
            .fill(theme.panel_fill(theme.surface_container))
            .corner_radius(CornerRadius::same(16))
            .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
            .inner_margin(Margin::symmetric(24, 28))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(message)
                            .font(theme.body_font(14.0))
                            .color(theme.on_surface_variant),
                    );
                    ui.add_space(12.0);
                    let (cta_fill, _, cta_fg) = theme.primary_cta();
                    let btn = egui::Button::new(
                        RichText::new(theme.tr("Đăng nhập SoundCloud", "Sign in to SoundCloud"))
                            .font(theme.semibold(13.0))
                            .color(cta_fg),
                    )
                    .fill(cta_fill)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(176.0, 36.0))
                    .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                    if ui.add(btn).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        actions.start_signin_webview = true;
                    }
                });
            });
    });
}

#[cfg(test)]
mod tests {
    use bong::downloads::DownloadEvent;
    use bong::models::DownloadedTrack;

    use super::*;
    use crate::ui::classic::pages::test_support::{
        run_all_presets_modes_widths, sample_audio_state, sample_track,
    };
    use crate::ui::state::ActiveDownloadInfo;

    #[test]
    fn library_downloads_tab_renders_active_and_completed_across_presets_dark_and_light() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let active_track = sample_track(101, "Đang tải Track", "Nghệ sĩ A");
        let done_item = DownloadedTrack {
            track_id: 202,
            title: "Offline Classic Track".to_string(),
            artist: "Nghệ sĩ Offline".to_string(),
            artist_url: Some("https://soundcloud.com/offline".to_string()),
            artwork_url: None,
            duration_ms: 205_000,
            audio_path: "downloads/audio/202.m4a".to_string(),
            cover_path: None,
            preset: Some("aac_160k".to_string()),
            mime: Some("audio/mp4".to_string()),
            file_bytes: 4_404_019,
            downloaded_at: 1_700_000_000,
            playlist_id: None,
        };
        let state = sample_audio_state(Some(done_item.to_track()));
        let liked = HashSet::new();

        let mut downloads = DownloadsUiState::default();
        downloads.set_items(vec![done_item]);
        downloads.apply_event(&DownloadEvent::Queued {
            track: active_track.clone(),
        });
        downloads.apply_event(&DownloadEvent::Progress {
            track_id: active_track.id,
            bytes_downloaded: 512_000,
            total_bytes: Some(1_024_000),
            progress: 0.5,
        });
        downloads.active.push(ActiveDownloadInfo {
            track: sample_track(102, "Chờ tải Track", "Nghệ sĩ B"),
            bytes_downloaded: 0,
            total_bytes: None,
            progress: 0.0,
            started: false,
        });
        downloads.rebuild_status_map();

        run_all_presets_modes_widths(|ctx, theme| {
            let account = AccountUiState::default();
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_library_view_with_drag(
                    ui,
                    theme,
                    &state,
                    LibrarySubTab::Downloads,
                    &account,
                    &[],
                    &liked,
                    &[],
                    &mut downloads,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });

        // Verify filter narrows displayed items cleanly without mutating underlying storage.
        downloads.filter_query = "Offline".to_string();
        assert_eq!(
            filter_downloaded_items(&downloads.items, &downloads.filter_query).len(),
            1
        );
        downloads.filter_query = "Nonexistent".to_string();
        assert!(filter_downloaded_items(&downloads.items, &downloads.filter_query).is_empty());
    }
}
