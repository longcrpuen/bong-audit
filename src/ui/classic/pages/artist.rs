use std::collections::HashSet;

use bong::audio::AudioState;
use egui::{
    Align, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, UiBuilder,
    pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::pages::{render_filter_chips, render_load_more_button, render_playlist_row};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    TRACK_ROW_GAP, empty_box, format_compact_count, paint_avatar, render_error_banner,
    render_skeleton_track_rows, render_track_rows_slice_draggable, show_vertical_scroll,
    visible_rows_range,
};
use crate::ui::i18n;
use crate::ui::row_drag::RowDrag;
use crate::ui::state::{ArtistPageState, ArtistSubTab, NavDestination, ViewsActions};

#[allow(clippy::too_many_arguments)]
pub fn render_artist_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    artist_page: &ArtistPageState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    row_drag: Option<&mut Option<RowDrag>>,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Artist.scroll_id_salt();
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
                        actions.close_artist_page = true;
                    }
                });

                render_error_banner(
                    ui,
                    theme,
                    artist_page.error_msg.as_deref(),
                    false,
                    &mut actions,
                );
                ui.add_space(10.0);

                let artist = &artist_page.artist;
                let active_tab = artist_page.active_tab;
                let play_tracks = artist_page.active_tracks();
                let hdr_since = arrive::group(ui, ("artist_page_hdr", artist.id));
                arrive::item(ui, hdr_since, 0, arrive::RISE, |ui| {
                    Frame::new()
                        .fill(theme.panel_fill(theme.surface_container))
                        .corner_radius(CornerRadius::same(18))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            let row_w = ui.available_width().max(200.0);
                            let compact = row_w < 500.0;
                            let avatar_dim: f32 = if compact { 72.0 } else { 96.0 };
                            let has_play_all = !play_tracks.is_empty();
                            let right_reserve = if has_play_all && !compact { 132.0 } else { 0.0 };

                            let header_h = if artist_page.bio.is_some() {
                                avatar_dim.max(96.0)
                            } else {
                                avatar_dim
                            };
                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, header_h), Sense::empty());

                            let avatar_slot = Rect::from_min_size(
                                pos2(row_rect.left(), row_rect.center().y - avatar_dim * 0.5),
                                vec2(avatar_dim, avatar_dim),
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(avatar_slot)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    paint_avatar(
                                        ui,
                                        artwork,
                                        artist.avatar_url.as_deref(),
                                        avatar_dim,
                                        theme,
                                    );
                                },
                            );

                            let text_left =
                                (row_rect.left() + avatar_dim + 16.0).min(row_rect.right());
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
                                    let strap_col = if theme.classic.strap_alpha < 0.999 {
                                        theme.strap_color()
                                    } else {
                                        theme.primary
                                    };
                                    ui.label(
                                        RichText::new(theme.tr("NGHỆ SĨ", "ARTIST"))
                                            .font(theme.mono(10.5))
                                            .color(strap_col),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&artist.username)
                                                .font(theme.display(if compact { 19.0 } else { 22.0 }))
                                                .color(theme.on_surface),
                                        )
                                        .truncate(),
                                    );
                                    let fallback_count = play_tracks.len() as u64;
                                    let meta = if artist.followers_count > 0 || artist.track_count > 0
                                    {
                                        format!(
                                            "{} {} • {} {}",
                                            format_compact_count(artist.followers_count),
                                            theme.tr("người theo dõi", "followers"),
                                            artist.track_count.max(fallback_count),
                                            theme.tr("bài hát", "tracks")
                                        )
                                    } else if artist_page.is_profile_loading
                                        || artist_page.top_tracks.loading
                                    {
                                        theme
                                            .tr(
                                                "Đang tải thông tin nghệ sĩ...",
                                                "Loading artist profile...",
                                            )
                                            .to_string()
                                    } else {
                                        format!(
                                            "{fallback_count} {}",
                                            theme.tr("bài hát", "tracks")
                                        )
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(meta)
                                                .font(theme.body_font(12.5))
                                                .color(theme.on_surface_variant),
                                        )
                                        .truncate(),
                                    );
                                    if let Some(ref bio) = artist_page.bio {
                                        let single_line: String = bio
                                            .split_whitespace()
                                            .collect::<Vec<_>>()
                                            .join(" ");
                                        if !single_line.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(single_line)
                                                        .font(theme.body_font(11.5))
                                                        .color(theme.text_faint),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        }
                                    }
                                },
                            );

                            if has_play_all && !compact {
                                ui.scope_builder(
                                    UiBuilder::new()
                                        .max_rect(row_rect)
                                        .layout(Layout::right_to_left(Align::Center)),
                                    |ui| {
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
                                            actions.set_queue_and_play =
                                                Some((play_tracks.to_vec(), 0));
                                        }
                                    },
                                );
                            }
                            if has_play_all && compact {
                                ui.add_space(10.0);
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
                                    actions.set_queue_and_play = Some((play_tracks.to_vec(), 0));
                                }
                            }
                        });
                });

                ui.add_space(14.0);
                let tab_items: Vec<(ArtistSubTab, &str)> = ArtistSubTab::ALL
                    .iter()
                    .map(|&t| (t, i18n::artist_subtab_label(theme.lang, t)))
                    .collect();
                if let Some(picked) = render_filter_chips(
                    ui,
                    theme,
                    "artist_sub_tabs",
                    &tab_items,
                    active_tab,
                    reset_scroll,
                ) {
                    actions.select_artist_tab = Some(picked);
                }
                ui.add_space(10.0);

                match active_tab {
                    ArtistSubTab::Playlists => {
                        let list = &artist_page.playlists;
                        if list.loading && list.items.is_empty() {
                            render_skeleton_track_rows(ui, theme, 6);
                        } else if list.items.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Nghệ sĩ này chưa có playlist hoặc album công khai.",
                                    "This artist has no public playlists or albums yet.",
                                ),
                            );
                        } else {
                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let stride = theme.classic.row_look.height + TRACK_ROW_GAP;
                            let (first, last) = visible_rows_range(
                                list.items.len(),
                                ui.cursor().min.y,
                                stride,
                                ui.clip_rect(),
                            );
                            if first > 0 {
                                let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                            }
                            const ARTIST_PL_CHUNK: usize = 6;
                            for (idx, pl) in list.items.iter().enumerate().take(last).skip(first) {
                                let chunk_since = arrive::group(
                                    ui,
                                    ("artist_pl_rows", artist.id, idx / ARTIST_PL_CHUNK),
                                );
                                arrive::item(
                                    ui,
                                    chunk_since,
                                    idx % ARTIST_PL_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                        let pl_out = render_playlist_row(
                                            ui,
                                            theme,
                                            artwork,
                                            ("artist_pl_row", artist.id, pl.id),
                                            pl,
                                        );
                                        if pl_out.artist_clicked {
                                            actions.open_artist_by_name = Some((
                                                pl.creator.clone(),
                                                pl.permalink_url.clone(),
                                            ));
                                        } else if pl_out.clicked {
                                            actions.open_playlist_detail = Some(pl.clone());
                                        }
                                    },
                                );
                            }
                            if last < list.items.len() {
                                let rem = list.items.len() - last;
                                let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
                            }
                            if render_load_more_button(
                                ui,
                                theme,
                                list.next_href.is_some(),
                                list.loading_more,
                            ) {
                                actions.load_more_artist_tab = Some(ArtistSubTab::Playlists);
                            }
                        }
                    }
                    ArtistSubTab::TopTracks | ArtistSubTab::LatestTracks | ArtistSubTab::Reposts => {
                        let (list, empty_msg) = match active_tab {
                            ArtistSubTab::LatestTracks => (
                                &artist_page.latest_tracks,
                                theme.tr(
                                    "Không tìm thấy bài hát công khai của nghệ sĩ này.",
                                    "No public tracks found for this artist.",
                                ),
                            ),
                            ArtistSubTab::Reposts => (
                                &artist_page.reposts,
                                theme.tr(
                                    "Nghệ sĩ này chưa có bài repost nào.",
                                    "This artist has no reposts yet.",
                                ),
                            ),
                            _ => (
                                &artist_page.top_tracks,
                                theme.tr(
                                    "Không tìm thấy bài hát công khai của nghệ sĩ này.",
                                    "No public tracks found for this artist.",
                                ),
                            ),
                        };
                        if list.loading && list.items.is_empty() {
                            render_skeleton_track_rows(ui, theme, 8);
                        } else if list.items.is_empty() {
                            empty_box(ui, theme, empty_msg);
                        } else {
                            let group_key =
                                format!("artist_page_{}_{}", artist.id, active_tab.label());
                            render_track_rows_slice_draggable(
                                ui,
                                theme,
                                &list.items,
                                &list.items,
                                0,
                                active_id,
                                state.is_playing,
                                liked_ids,
                                artwork,
                                &group_key,
                                row_drag,
                                &mut actions,
                            );
                            if render_load_more_button(
                                ui,
                                theme,
                                list.next_href.is_some(),
                                list.loading_more,
                            ) {
                                actions.load_more_artist_tab = Some(active_tab);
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

    (actions, scroll_out.state.offset.y, scroll_out.id)
}

#[cfg(test)]
mod tests {
    use bong::models::{ArtistSummary, PlaylistSummary};

    use super::*;
    use crate::ui::classic::pages::test_support::{
        run_all_presets_modes_widths, sample_audio_state, sample_track,
    };
    use crate::ui::state::PagedListState;

    #[test]
    fn artist_renders_all_4_subtabs_and_bio_across_all_5_presets_dark_and_light_at_1280_and_640() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<_> = (1..=5_u64)
            .map(|i| sample_track(i, &format!("Artist Track {i}"), "Đen Vâu"))
            .collect();
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();

        for tab in ArtistSubTab::ALL {
            let page = ArtistPageState {
                artist: ArtistSummary {
                    id: 77,
                    username: "Đen Vâu".into(),
                    avatar_url: None,
                    permalink_url: "https://soundcloud.com/denvau".into(),
                    followers_count: 850_000,
                    track_count: 42,
                },
                bio: Some("Nhạc rap mộc mạc từ Việt Nam — test bio wrapping".into()),
                active_tab: tab,
                top_tracks: PagedListState {
                    items: tracks.clone(),
                    next_href: Some("https://api-v2.soundcloud.com/users/77/toptracks?offset=30".into()),
                    loaded: true,
                    loading: false,
                    loading_more: false,
                },
                latest_tracks: PagedListState {
                    items: tracks.clone(),
                    next_href: None,
                    loaded: true,
                    loading: false,
                    loading_more: false,
                },
                playlists: PagedListState {
                    items: vec![PlaylistSummary {
                        id: 88,
                        system_urn: None,
                        title: "Show Của Đen".into(),
                        creator: "Đen Vâu".into(),
                        artwork_url: None,
                        permalink_url: "https://soundcloud.com/denvau/sets/show".into(),
                        track_count: 14,
                        is_album: true,
                    }],
                    next_href: None,
                    loaded: true,
                    loading: false,
                    loading_more: false,
                },
                reposts: PagedListState {
                    items: tracks.clone(),
                    next_href: None,
                    loaded: true,
                    loading: false,
                    loading_more: false,
                },
                is_profile_loading: false,
                error_msg: None,
                previous_nav: NavDestination::Search,
                request_gen: 1,
            };
            run_all_presets_modes_widths(|ctx, theme| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_artist_view_with_drag(
                        ui,
                        theme,
                        &state,
                        &page,
                        &liked,
                        false,
                        &mut artwork,
                        None,
                    );
                });
            });
        }
    }
}
