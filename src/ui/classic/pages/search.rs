use std::collections::HashSet;

use bong::audio::AudioState;
#[cfg(test)]
use bong::models::PlaylistSummary;
use bong::models::{ArtistSummary, Track};
use bong::sc_api::track_playback_count;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::pages::{
    render_artist_row, render_filter_chips, render_load_more_button, render_playlist_card,
    render_playlist_row,
};
use crate::ui::classic::preset::CardPlayStyle;
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT};
use crate::ui::classic::widgets::{
    SQUARE_CARD_ARTIST_FONT_PX, SQUARE_CARD_GAP, SQUARE_CARD_TITLE_FONT_PX, SmoothShelf,
    TRACK_ROW_GAP, apply_download_menu_action, apply_track_row_outcome, clickable_artist_label,
    concentric_outer, current_bar_color, empty_box, format_compact_count, frame_download_status,
    is_pointer_dragging, paint_artwork_thumb_at, paint_avatar, paint_current_row_left_bar,
    paint_download_status_badge, paint_progress_pill, paint_row_thumb_overlay,
    render_error_banner, render_shelf_header,
    render_skeleton_track_rows, render_skeleton_unified_search,
    render_track_context_menu_button_with_download, render_track_rows_slice_draggable, row_hover_t,
    row_pill_fill_for_theme_with_look, scaled_row_rect, show_vertical_scroll, square_card_metrics,
    square_card_size, visible_rows_range,
};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink};
use crate::ui::i18n;
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{
    NavDestination, SearchState, SearchTab, ViewsActions, format_duration_ms,
};

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_search_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    search_state: &SearchState,
    is_searching: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    status_msg: &str,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    reset_scroll: bool,
) -> (ViewsActions, f32, Id) {
    render_search_view_with_drag(
        ui,
        theme,
        state,
        search_state,
        is_searching,
        liked_ids,
        artwork,
        status_msg,
        error_msg,
        has_dismissable_error,
        reset_scroll,
        None,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_search_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    search_state: &SearchState,
    is_searching: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    status_msg: &str,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    reset_scroll: bool,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let results = &search_state.results;
    let active_tab = search_state.active_tab;
    let active_id = state.active_track.as_ref().map(|t| t.id);
    let is_all_empty = results.top_track.is_none()
        && results.tracks.is_empty()
        && results.artists.is_empty()
        && results.playlists.is_empty();
    let tab_loading = search_state.tab_loading == Some(active_tab) || is_searching;
    let loading_more = search_state.loading_more_tab == Some(active_tab);
    let any_loading_more = search_state.loading_more_tab.is_some();
    let active_next_href = search_state.active_next_href();
    let has_more = active_next_href.is_some();

    let salt = NavDestination::Search.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(theme.tr("Tìm kiếm", "Search"))
                            .font(theme.display(24.0))
                            .color(theme.on_surface),
                    );
                    if !(tab_loading && is_all_empty) {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(status_msg)
                                    .font(theme.regular(13.0))
                                    .color(theme.on_surface_variant),
                            )
                            .truncate(),
                        );
                    }
                    if !results.tracks.is_empty() {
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
                                actions.set_queue_and_play = Some((results.tracks.clone(), 0));
                            }
                        });
                    }
                });

                ui.add_space(8.0);
                let tab_items: Vec<(SearchTab, &str)> = SearchTab::ALL
                    .iter()
                    .map(|&t| (t, i18n::search_tab_label(theme.lang, t)))
                    .collect();
                if let Some(picked) = render_filter_chips(
                    ui,
                    theme,
                    "search_filter_tabs",
                    &tab_items,
                    active_tab,
                    reset_scroll,
                ) {
                    actions.select_search_tab = Some(picked);
                }

                render_error_banner(ui, theme, error_msg, has_dismissable_error, &mut actions);
                ui.add_space(10.0);

                match active_tab {
                    SearchTab::All => {
                        if is_all_empty {
                            if tab_loading {
                                render_skeleton_unified_search(ui, theme);
                            } else {
                                empty_box(
                                    ui,
                                    theme,
                                    theme.tr(
                                        "Nhập từ khóa hoặc dán link SoundCloud để tìm bài hát, nghệ sĩ và playlist.",
                                        "Enter keywords or paste a SoundCloud URL to search tracks, artists, and playlists.",
                                    ),
                                );
                            }
                            return;
                        }

                        let avail_w = ui.available_width();
                        let top_tracks = &results.tracks[..results.tracks.len().min(4)];

                        if results.top_track.is_some() || !top_tracks.is_empty() {
                            let top_since = arrive::group(ui, "search_top_section");
                            arrive::item(ui, top_since, 0, arrive::RISE, |ui| {
                                let split = avail_w >= 680.0
                                    && results.top_track.is_some()
                                    && !top_tracks.is_empty();
                                let gap = 14.0_f32;
                                if split {
                                    let left_w = ((avail_w - gap) * 0.42).floor().max(260.0);
                                    let right_w = (avail_w - gap - left_w).max(260.0);
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        ui.allocate_ui_with_layout(
                                            vec2(left_w, 0.0),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.set_min_width(left_w);
                                                ui.set_max_width(left_w);
                                                if let Some(ref top) = results.top_track {
                                                    render_top_result_section(
                                                        ui,
                                                        theme,
                                                        top,
                                                        &results.tracks,
                                                        active_id == Some(top.id),
                                                        liked_ids.contains(&top.id),
                                                        artwork,
                                                        left_w,
                                                        row_drag.as_deref_mut(),
                                                        &mut actions,
                                                    );
                                                }
                                            },
                                        );
                                        ui.add_space(gap);
                                        ui.allocate_ui_with_layout(
                                            vec2(right_w, 0.0),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.set_min_width(right_w);
                                                ui.set_max_width(right_w);
                                                render_featured_tracks_section(
                                                    ui,
                                                    theme,
                                                    top_tracks,
                                                    &results.tracks,
                                                    active_id,
                                                    state.is_playing,
                                                    liked_ids,
                                                    artwork,
                                                    row_drag.as_deref_mut(),
                                                    &mut actions,
                                                );
                                            },
                                        );
                                    });
                                } else {
                                    if let Some(ref top) = results.top_track {
                                        render_top_result_section(
                                            ui,
                                            theme,
                                            top,
                                            &results.tracks,
                                            active_id == Some(top.id),
                                            liked_ids.contains(&top.id),
                                            artwork,
                                            avail_w,
                                            row_drag.as_deref_mut(),
                                            &mut actions,
                                        );
                                        ui.add_space(16.0);
                                    }
                                    if !top_tracks.is_empty() {
                                        render_featured_tracks_section(
                                            ui,
                                            theme,
                                            top_tracks,
                                            &results.tracks,
                                            active_id,
                                            state.is_playing,
                                            liked_ids,
                                            artwork,
                                            row_drag.as_deref_mut(),
                                            &mut actions,
                                        );
                                    }
                                }
                            });
                            ui.add_space(18.0);
                        }

                        if !results.artists.is_empty() {
                            render_shelf_header(
                                ui,
                                theme,
                                theme.tr("Nghệ sĩ", "Artists"),
                                "search_artists_shelf",
                                true,
                            );
                            ui.add_space(8.0);
                            render_artists_shelf(
                                ui,
                                theme,
                                &results.artists,
                                artwork,
                                reset_scroll,
                                queue_drawer_open,
                                &mut actions,
                            );
                            ui.add_space(18.0);
                        }

                        if !results.playlists.is_empty() {
                            render_shelf_header(
                                ui,
                                theme,
                                theme.tr("Album & Playlist", "Albums & Playlists"),
                                "search_playlists_shelf",
                                true,
                            );
                            ui.add_space(8.0);
                            let card_sz = square_card_size(ui.ctx(), theme);
                            let since = arrive::group(ui, "search_playlists_shelf_items");
                            SmoothShelf::new("search_playlists_shelf", theme)
                                .card_stride(card_sz.x + SQUARE_CARD_GAP)
                                .reset(reset_scroll)
                                .drag_scroll(!queue_drawer_open)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                        for (idx, pl) in results.playlists.iter().enumerate() {
                                            let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                                            if !ui.is_rect_visible(card_rect) {
                                                ui.allocate_space(card_sz);
                                                continue;
                                            }
                                            arrive::item(ui, since, idx, arrive::RISE, |ui| {
                                                let pl_out = render_playlist_card(
                                                    ui,
                                                    theme,
                                                    artwork,
                                                    ("search_pl_card", pl.id),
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
                                            });
                                        }
                                    });
                                });
                            ui.add_space(18.0);
                        }

                        if results.tracks.len() > 4 {
                            ui.label(
                                RichText::new(theme.tr("Thêm bài hát", "More tracks"))
                                    .font(theme.display(18.0))
                                    .color(theme.on_surface),
                            );
                            ui.add_space(6.0);
                            render_track_rows_slice_draggable(
                                ui,
                                theme,
                                &results.tracks[4..],
                                &results.tracks,
                                4,
                                active_id,
                                state.is_playing,
                                liked_ids,
                                artwork,
                                "search_more_tracks",
                                row_drag,
                                &mut actions,
                            );
                        }
                    }
                    SearchTab::Tracks => {
                        if tab_loading && results.tracks.is_empty() {
                            render_skeleton_track_rows(ui, theme, 8);
                        } else if results.tracks.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Không tìm thấy bài hát phù hợp.",
                                    "No matching tracks found.",
                                ),
                            );
                        } else {
                            render_search_tracks_with_plays(
                                ui,
                                theme,
                                &results.tracks,
                                active_id,
                                state.is_playing,
                                liked_ids,
                                artwork,
                                row_drag,
                                &mut actions,
                            );
                        }
                    }
                    SearchTab::Playlists => {
                        if tab_loading && results.playlists.is_empty() {
                            render_skeleton_track_rows(ui, theme, 7);
                        } else if results.playlists.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Không tìm thấy playlist hoặc album phù hợp.",
                                    "No matching playlists or albums found.",
                                ),
                            );
                        } else {
                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let stride = theme.classic.row_look.height + TRACK_ROW_GAP;
                            let (first, last) = visible_rows_range(
                                results.playlists.len(),
                                ui.cursor().min.y,
                                stride,
                                ui.clip_rect(),
                            );
                            if first > 0 {
                                let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                            }
                            const SEARCH_ROW_CHUNK: usize = 6;
                            for (idx, pl) in
                                results.playlists.iter().enumerate().take(last).skip(first)
                            {
                                let chunk_since = arrive::group(
                                    ui,
                                    ("search_playlists_tab_rows", idx / SEARCH_ROW_CHUNK),
                                );
                                arrive::item(
                                    ui,
                                    chunk_since,
                                    idx % SEARCH_ROW_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                        let pl_out = render_playlist_row(
                                            ui,
                                            theme,
                                            artwork,
                                            ("search_pl_row", pl.id),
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
                            if last < results.playlists.len() {
                                let rem = results.playlists.len() - last;
                                let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
                            }
                        }
                    }
                    SearchTab::Artists => {
                        if tab_loading && results.artists.is_empty() {
                            render_skeleton_track_rows(ui, theme, 7);
                        } else if results.artists.is_empty() {
                            empty_box(
                                ui,
                                theme,
                                theme.tr(
                                    "Không tìm thấy nghệ sĩ phù hợp.",
                                    "No matching artists found.",
                                ),
                            );
                        } else {
                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let stride = theme.classic.row_look.height + TRACK_ROW_GAP;
                            let (first, last) = visible_rows_range(
                                results.artists.len(),
                                ui.cursor().min.y,
                                stride,
                                ui.clip_rect(),
                            );
                            if first > 0 {
                                let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                            }
                            const SEARCH_ARTIST_CHUNK: usize = 6;
                            for (idx, artist) in
                                results.artists.iter().enumerate().take(last).skip(first)
                            {
                                let chunk_since = arrive::group(
                                    ui,
                                    ("search_artists_tab_rows", idx / SEARCH_ARTIST_CHUNK),
                                );
                                arrive::item(
                                    ui,
                                    chunk_since,
                                    idx % SEARCH_ARTIST_CHUNK,
                                    arrive::RISE,
                                    |ui| {
                                        if render_artist_row(
                                            ui,
                                            theme,
                                            artwork,
                                            ("search_artist_row", artist.id),
                                            artist,
                                        ) {
                                            actions.open_artist_detail = Some(artist.clone());
                                        }
                                    },
                                );
                            }
                            if last < results.artists.len() {
                                let rem = results.artists.len() - last;
                                let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
                            }
                        }
                    }
                }

                if render_load_more_button(ui, theme, has_more, loading_more) {
                    actions.load_more_search = Some(active_tab);
                }

                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    if let Some(next_href) = active_next_href {
        if !any_loading_more
            && !tab_loading
            && error_msg.is_none()
            && scroll_out.state.offset.y > 20.0
            && scroll_out.state.offset.y + scroll_out.inner_rect.height()
                >= scroll_out.content_size.y - 160.0
        {
            let key = (search_state.request_gen, active_tab, next_href.to_string());
            let auto_id = Id::new("bong_search_auto_page_key");
            let already_sent = ui.ctx().data(|d| {
                d.get_temp::<(u64, SearchTab, String)>(auto_id)
                    .is_some_and(|prev| prev == key)
            });
            if !already_sent {
                ui.ctx().data_mut(|d| d.insert_temp(auto_id, key));
                actions.load_more_search = Some(active_tab);
            }
        }
    }

    (actions, scroll_out.state.offset.y, scroll_out.id)
}

#[allow(clippy::too_many_arguments)]
fn render_top_result_section(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    top: &Track,
    all_tracks: &[Track],
    is_active: bool,
    is_liked: bool,
    artwork: &mut ArtworkCache,
    width: f32,
    mut row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Kết quả hàng đầu", "Top result"))
            .font(theme.display(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    let card_h = 224.0_f32;
    let top_list_id = Id::new("bong_search_top_result_drag");
    let prev_op = ui.opacity();
    if let Some(drag) = row_drag.as_deref_mut() {
        let grip_bounds = Rect::from_min_size(ui.cursor().min, vec2(width, card_h));
        row_drag::grip_rect(ui, drag, top_list_id, 0, top, grip_bounds);
    }
    let (card_rect, card_resp) = ui.allocate_exact_size(vec2(width, card_h), Sense::click());
    let pointer_in = card_resp.hovered() || ui.rect_contains_pointer(card_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let h = anim_bool_timed(
        ui.ctx(),
        card_resp.id.with("hov"),
        pointer_in,
        theme.scaled_anim_secs(0.15),
    );
    let card_look = theme.classic.card_look;
    let bg = if is_active {
        unorm_ink(theme.is_light, 0.08)
    } else if h > 0.004 && card_look.hover_bg_alpha > 0.001 {
        unorm_ink(theme.is_light, card_look.hover_bg_alpha * h)
    } else {
        theme.panel_fill(theme.surface_container)
    };
    let art_corner = CornerRadius::same(14);
    let bg_corner = CornerRadius::same(concentric_outer(art_corner.nw, 18.0));
    ui.painter().rect_filled(card_rect, bg_corner, bg);

    let mut secondary_interacted = false;

    let inner = card_rect.shrink2(vec2(18.0, 18.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_max_width(inner.width());
            let (art_slot, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::empty());
            let scale_grow = (card_look.hover_scale - 1.0).max(0.0) * h;
            let art_rect = if scale_grow > 0.0005 {
                art_slot.expand(art_slot.width() * scale_grow * 0.5)
            } else {
                art_slot
            };
            if h > 0.004 {
                if let Some([dy, blur, alpha]) = card_look.hover_shadow {
                    ui.painter().add(
                        egui::epaint::Shadow {
                            offset: [0, (dy * h).round() as i8],
                            blur: (blur * h).round().min(255.0) as u8,
                            spread: 0,
                            color: unorm_black(alpha * h),
                        }
                        .as_shape(art_rect, art_corner),
                    );
                }
            }
            let z = (card_look.image_zoom * 0.5 * h).clamp(0.0, 0.25);
            let uv = Rect::from_min_max(pos2(z, z), pos2(1.0 - z, 1.0 - z));
            paint_artwork_thumb_at(
                ui,
                artwork,
                top.artwork_url.as_deref(),
                top.title.chars().next(),
                art_rect,
                art_corner,
                theme,
                uv,
            );
            if h > 0.004 && card_look.image_outline > 0.001 {
                ui.painter().rect_stroke(
                    art_rect,
                    art_corner,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, card_look.image_outline * h)),
                    StrokeKind::Inside,
                );
            }
            // Clean cover at rest: the Play overlay appears only while hovering.
            let overlay_t = h;
            if overlay_t > 0.004 {
                ui.painter().rect_filled(
                    art_rect,
                    art_corner,
                    unorm_black(card_look.image_dim * overlay_t),
                );
                match card_look.play_style {
                    CardPlayStyle::BareCenter => {
                        icons::paint_play_icon(
                            ui.painter(),
                            art_rect.center(),
                            20.0,
                            Color32::WHITE.gamma_multiply(overlay_t),
                        );
                    }
                    CardPlayStyle::CircleWhiteBlack => {
                        let (disc_col, icon_col) = if theme.is_light {
                            (TEXT_LIGHT, Color32::WHITE)
                        } else {
                            (Color32::WHITE, Color32::BLACK)
                        };
                        ui.painter().circle_filled(
                            art_rect.center(),
                            17.0,
                            disc_col.gamma_multiply(overlay_t),
                        );
                        icons::paint_play_icon(
                            ui.painter(),
                            art_rect.center(),
                            15.0,
                            icon_col.gamma_multiply(overlay_t),
                        );
                    }
                    CardPlayStyle::PrimaryFab => {
                        ui.painter().circle_filled(
                            art_rect.center(),
                            17.0,
                            theme.primary.gamma_multiply(overlay_t),
                        );
                        icons::paint_play_icon(
                            ui.painter(),
                            art_rect.center(),
                            15.0,
                            theme.on_primary.gamma_multiply(overlay_t),
                        );
                    }
                }
            }

            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(&top.title)
                        .font(theme.display(18.0))
                        .color(theme.on_surface),
                )
                .truncate()
                .selectable(false),
            );
            ui.add_space(2.0);
            if !top.artist.trim().is_empty() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let artist_resp = clickable_artist_label(ui, theme, &top.artist, 12.5);
                    if artist_resp.clicked() {
                        actions.open_artist_by_name =
                            Some((top.artist.clone(), top.permalink_url.clone()));
                        secondary_interacted = true;
                    } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
                        secondary_interacted = true;
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("• {}", format_duration_ms(top.duration_ms)))
                                .font(theme.regular(12.0))
                                .color(theme.on_surface_variant),
                        )
                        .selectable(false),
                    );
                });
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(format_duration_ms(top.duration_ms))
                            .font(theme.regular(12.0))
                            .color(theme.on_surface_variant),
                    )
                    .selectable(false),
                );
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (heart_act, heart_resp) = icons::borderless_heart_button(
                    ui,
                    ("search_top_heart", top.id),
                    is_liked,
                    vec2(30.0, 30.0),
                    18.0,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like = Some(top.clone());
                }
                if heart_resp.clicked()
                    || heart_resp.is_pointer_button_down_on()
                    || heart_resp.hovered()
                {
                    secondary_interacted = true;
                }

                let dl_status = frame_download_status(ui.ctx(), top.id);
                {
                    use crate::ui::state::TrackDownloadStatus as Dl;
                    let sz = vec2(30.0, 30.0);
                    let hover_bg = theme.surface_container_high;
                    match dl_status {
                        Dl::Queued | Dl::Downloading { .. } => {
                            let progress = match dl_status {
                                Dl::Downloading { progress } => progress,
                                _ => 0.0,
                            };
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(44.0, 20.0), Sense::click());
                            let rect = Rect::from_center_size(rect.center(), vec2(44.0, 20.0));
                            paint_progress_pill(
                                ui.painter(),
                                rect,
                                (progress * 100.0).round() as u32,
                                theme,
                            );
                            if resp.clicked() {
                                actions.cancel_download = Some(top.id);
                            }
                            if resp.hovered() || resp.is_pointer_button_down_on() {
                                secondary_interacted = true;
                            }
                            resp.on_hover_text(theme.tr(
                                "Đang tải... (bấm để hủy)",
                                "Downloading... (click to cancel)",
                            ));
                        }
                        Dl::Downloaded | Dl::NotDownloaded => {
                            let done = dl_status == Dl::Downloaded;
                            let resp = icons::icon_only_button(
                                ui,
                                sz,
                                CornerRadius::same(15),
                                Color32::TRANSPARENT,
                                hover_bg,
                                Some(if done {
                                    theme.tr(
                                        "Đã tải xuống (phát ngoại tuyến)",
                                        "Downloaded (offline playback)",
                                    )
                                } else {
                                    theme.tr("Tải xuống", "Download")
                                }),
                                |p, c, hovered| {
                                    if done {
                                        icons::paint_downloaded_badge_icon(p, c, 17.0, theme.primary);
                                    } else {
                                        let fg = if hovered {
                                            theme.on_surface
                                        } else {
                                            theme.on_surface_variant
                                        };
                                        icons::paint_download_icon(p, c, 17.0, fg);
                                    }
                                },
                            );
                            if resp.clicked() && !done {
                                actions.download_track = Some(top.clone());
                            }
                            if resp.hovered() || resp.is_pointer_button_down_on() {
                                secondary_interacted = true;
                            }
                        }
                    }
                }
                let (pn, enq, copy, _, menu_interacted, dl_act) =
                    render_track_context_menu_button_with_download(
                        ui,
                        theme,
                        Id::new(("search_top_menu", top.id)),
                        true,
                        vec2(30.0, 30.0),
                        18.0,
                        dl_status,
                    );
                if pn {
                    actions.play_next = Some(top.clone());
                }
                if enq {
                    actions.enqueue = Some(top.clone());
                }
                if copy {
                    actions.copy_url = Some(top.permalink_url.clone());
                }
                apply_download_menu_action(dl_act, top, actions);
                if menu_interacted {
                    secondary_interacted = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                    let resp = icons::pill_icon_button(
                        ui,
                        theme,
                        theme.tr("Phát", "Play"),
                        13.0,
                        cta_fill,
                        cta_hover,
                        cta_fg,
                        14.0,
                        |p, c, fg| icons::paint_play_icon(p, c, 14.0, fg),
                    );
                    if resp.clicked() {
                        secondary_interacted = true;
                        actions.set_queue_and_play =
                            match all_tracks.iter().position(|t| t.id == top.id) {
                                Some(pos) => Some((all_tracks.to_vec(), pos)),
                                None => Some((vec![top.clone()], 0)),
                            };
                    } else if resp.hovered() || resp.is_pointer_button_down_on() {
                        secondary_interacted = true;
                    }
                });
            });
        },
    );

    ui.set_opacity(prev_op);
    if !secondary_interacted && card_resp.clicked() {
        if let Some(pos) = all_tracks.iter().position(|t| t.id == top.id) {
            actions.set_queue_and_play = Some((all_tracks.to_vec(), pos));
        } else {
            actions.set_queue_and_play = Some((vec![top.clone()], 0));
        }
    }
    if let Some(drag) = row_drag {
        row_drag::carry(ui, drag, top_list_id, theme, artwork);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_featured_tracks_section(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    top_tracks: &[Track],
    all_tracks: &[Track],
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Bài hát nổi bật", "Featured tracks"))
            .font(theme.display(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    render_track_rows_slice_draggable(
        ui,
        theme,
        top_tracks,
        all_tracks,
        0,
        active_id,
        is_playing,
        liked_ids,
        artwork,
        "search_featured_tracks",
        row_drag,
        actions,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_search_tracks_with_plays(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    tracks: &[Track],
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
    let row_h = theme.classic.row_look.height;
    let stride = row_h + TRACK_ROW_GAP;
    let list_id = Id::new("bong_search_tracks_tab_drag");
    let (first, last) = visible_rows_range(tracks.len(), ui.cursor().min.y, stride, ui.clip_rect());

    if first > 0 {
        let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
    }

    const SEARCH_TRACK_CHUNK: usize = 6;
    for (idx, track) in tracks.iter().enumerate().take(last).skip(first) {
        let chunk_since = arrive::group(ui, ("search_tracks_tab_rows", idx / SEARCH_TRACK_CHUNK));
        arrive::item(ui, chunk_since, idx % SEARCH_TRACK_CHUNK, arrive::RISE, |ui| {
            let prev_op = ui.opacity();
            if let Some(drag) = row_drag.as_deref_mut() {
                row_drag::grip(ui, drag, list_id, idx, track, row_h);
            }
            let is_active = active_id == Some(track.id);
            let is_liked = liked_ids.contains(&track.id);
            let base_id = ui.make_persistent_id(("search_tab_track_row", idx, track.id));
            let menu_id = base_id.with("menu");
            let row_w = ui.available_width().max(180.0);
            let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
            let menu_open = crate::ui::classic::widgets::is_row_menu_open(ui.ctx(), menu_id);
            let dragging = is_pointer_dragging(ui);
            let pointer_in = !dragging && ui.rect_contains_pointer(row_rect);
            if pointer_in {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let look = theme.classic.row_look;
            let hover_t = row_hover_t(
                ui,
                base_id.with("hov"),
                pointer_in || menu_open,
                theme.scaled_anim_secs(0.10),
            );
            let rounding = CornerRadius::same(look.radius);
            let pill_rect = scaled_row_rect(row_rect, look.hover_scale, hover_t);
            if let Some(fill) = row_pill_fill_for_theme_with_look(theme, look, is_active, hover_t)
            {
                ui.painter()
                    .rect_filled(pill_rect, rounding, fill.gamma_multiply(ui.opacity()));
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
            let art_dim = 46.0_f32;
            let thumb_rounding = CornerRadius::same(theme.classic.thumb_radius);
            let art_rect = Rect::from_min_size(
                pos2(pill_rect.left() + pad_x, cy - art_dim * 0.5),
                vec2(art_dim, art_dim),
            );
            paint_artwork_thumb_at(
                ui,
                artwork,
                track.artwork_url.as_deref(),
                track.title.chars().next(),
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

            let plays = track_playback_count(track.id).filter(|&c| c > 0);
            let right_w = if plays.is_some() && row_w >= 460.0 {
                192.0
            } else {
                118.0
            };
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
                let cover_acc = track
                    .artwork_url
                    .as_deref()
                    .and_then(|u| artwork.accent_color(u));
                theme.active_row_title_color(cover_acc)
            } else {
                theme.on_surface
            };
            let mut title_job = egui::text::LayoutJob::simple_singleline(
                track.title.clone(),
                if is_active {
                    theme.bold(14.5)
                } else {
                    theme.semibold(14.5)
                },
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
            if !track.artist.trim().is_empty() {
                let artist_rect = Rect::from_min_size(pos2(text_x, cy + 2.0), vec2(text_w, 17.0));
                let mut artist_ui = ui.new_child(
                    UiBuilder::new()
                        .id_salt(base_id.with("artist_slot"))
                        .max_rect(artist_rect)
                        .layout(Layout::left_to_right(Align::Min)),
                );
                let artist_resp = clickable_artist_label(&mut artist_ui, theme, &track.artist, 13.0);
                secondary_interacted = artist_resp.clicked()
                    || artist_resp.hovered()
                    || artist_resp.is_pointer_button_down_on();
                if artist_resp.clicked() {
                    actions.open_artist_by_name =
                        Some((track.artist.clone(), track.permalink_url.clone()));
                }
            }

            let dl_status = frame_download_status(ui.ctx(), track.id);
            let mut outcome = crate::ui::classic::widgets::TrackRowOutcome::default();
            {
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                );
                let ui = &mut child;
                ui.spacing_mut().item_spacing.x = 6.0;
                let (pn, enq, copy, _, menu_int, dl_act) =
                    render_track_context_menu_button_with_download(
                        ui,
                        theme,
                        menu_id,
                        pointer_in,
                        vec2(28.0, 28.0),
                        18.0,
                        dl_status,
                    );
                outcome.play_next_clicked = pn;
                outcome.enqueue_clicked = enq;
                outcome.copy_url_clicked = copy;
                outcome.download_action = dl_act;
                if menu_int {
                    secondary_interacted = true;
                }
                if pointer_in || is_liked || menu_open {
                    let (heart_act, heart_resp) = icons::borderless_heart_button(
                        ui,
                        base_id.with("heart"),
                        is_liked,
                        vec2(28.0, 28.0),
                        18.0,
                        theme,
                    );
                    if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                        outcome.like_clicked = true;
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
                        RichText::new(format_duration_ms(track.duration_ms))
                            .font(theme.regular(12.0))
                            .color(theme.text_faint),
                    )
                    .selectable(false),
                );
                paint_download_status_badge(ui, dl_status, theme);
                if let Some(pc) = plays.filter(|_| row_w >= 460.0) {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{} {}",
                                format_compact_count(pc),
                                theme.tr("lượt", "plays")
                            ))
                            .font(theme.mono(11.5))
                            .color(theme.on_surface_variant),
                        )
                        .selectable(false),
                    );
                }
            }

            outcome.row_clicked = !secondary_interacted && row_resp.clicked();
            ui.set_opacity(prev_op);
            apply_track_row_outcome(outcome, track, tracks, idx, actions);
        });
    }

    if last < tracks.len() {
        let rem = tracks.len() - last;
        let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
    }
    if let Some(drag) = row_drag {
        row_drag::carry(ui, drag, list_id, theme, artwork);
    }
}

fn render_artists_shelf(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artists: &[ArtistSummary],
    artwork: &mut ArtworkCache,
    reset_scroll: bool,
    queue_drawer_open: bool,
    actions: &mut ViewsActions,
) {
    let m = square_card_metrics(ui.ctx(), theme);
    let card_w = m.card_w;
    let card_h = m.card_h;
    let since = arrive::group(ui, "search_artists_shelf_items");
    SmoothShelf::new("search_artists_shelf", theme)
        .card_stride(card_w + SQUARE_CARD_GAP)
        .reset(reset_scroll)
        .drag_scroll(!queue_drawer_open)
        .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
            for (idx, artist) in artists.iter().enumerate() {
                let expected = egui::Rect::from_min_size(ui.cursor().min, vec2(card_w, card_h));
                if !ui.is_rect_visible(expected) {
                    ui.allocate_space(vec2(card_w, card_h));
                    continue;
                }
                arrive::item(ui, since, idx, arrive::RISE, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, card_h),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.set_min_size(vec2(card_w, card_h));
                            ui.set_max_size(vec2(card_w, card_h));
                            let (card_rect, card_resp) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                            let dragging_any = is_pointer_dragging(ui);
                            let pointer_in = !dragging_any
                                && (card_resp.hovered() || ui.rect_contains_pointer(card_rect));
                            if pointer_in {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let h = anim_bool_timed(
                                ui.ctx(),
                                card_resp.id.with("hov"),
                                pointer_in,
                                theme.scaled_anim_secs(0.15),
                            );
                            let card_look = theme.classic.card_look;
                            let art_corner = CornerRadius::same(theme.classic.cover_radius.min(24));
                            let card_corner =
                                CornerRadius::same(concentric_outer(art_corner.nw, m.pad_x));
                            if theme.classic.card_fill > 0.0 {
                                let a = (theme.classic.card_fill + card_look.hover_bg_alpha * 0.5 * h)
                                    .clamp(0.0, 0.25);
                                ui.painter().rect_filled(
                                    card_rect,
                                    card_corner,
                                    unorm_ink(theme.is_light, a),
                                );
                            } else if h > 0.004 && card_look.hover_bg_alpha > 0.001 {
                                ui.painter().rect_filled(
                                    card_rect,
                                    card_corner,
                                    unorm_ink(theme.is_light, card_look.hover_bg_alpha * h),
                                );
                            }
                            if theme.classic.card_stroke > 0.0 {
                                ui.painter().rect_stroke(
                                    card_rect,
                                    card_corner,
                                    Stroke::new(
                                        1.0_f32,
                                        unorm_ink(theme.is_light, theme.classic.card_stroke),
                                    ),
                                    StrokeKind::Inside,
                                );
                            }

                            let inner = Rect::from_min_max(
                                pos2(card_rect.left() + m.pad_x, card_rect.top() + m.pad_top),
                                pos2(card_rect.right() - m.pad_x, card_rect.bottom() - m.pad_bottom),
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::top_down(Align::Center)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    paint_avatar(
                                        ui,
                                        artwork,
                                        artist.avatar_url.as_deref(),
                                        m.img_size,
                                        theme,
                                    );
                                    ui.add_space(m.title_gap);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&artist.username)
                                                .font(theme.semibold(SQUARE_CARD_TITLE_FONT_PX))
                                                .color(theme.on_surface),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.add_space(m.artist_gap);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} {}",
                                                format_compact_count(artist.followers_count),
                                                theme.tr("theo dõi", "followers")
                                            ))
                                            .font(theme.body_font(SQUARE_CARD_ARTIST_FONT_PX))
                                            .color(theme.card_subtitle_color()),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                },
                            );

                            if card_resp.clicked() {
                                actions.open_artist_detail = Some(artist.clone());
                            }
                        },
                    );
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use bong::models::{CrossfadeStyle, RepeatMode, UnifiedSearchResults};

    use super::*;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn search_top_result_has_zero_active_accent_border_and_explicit_font_weights() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let top = Track {
            id: 42,
            title: "Top Hit".into(),
            artist: "Top Artist".into(),
            duration_ms: 200_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/a/b".into(),
            transcodings: Vec::new(),
        };
        let search_state = SearchState {
            last_query: "hit".into(),
            active_tab: SearchTab::All,
            results: UnifiedSearchResults {
                top_track: Some(top.clone()),
                tracks: vec![top.clone()],
                artists: vec![ArtistSummary {
                    id: 1,
                    username: "Artist One".into(),
                    avatar_url: None,
                    followers_count: 1000,
                    track_count: 10,
                    permalink_url: "https://soundcloud.com/a".into(),
                }],
                playlists: vec![PlaylistSummary {
                    id: 2,
                    system_urn: None,
                    title: "Playlist One".into(),
                    creator: "Artist One".into(),
                    artwork_url: None,
                    permalink_url: "https://soundcloud.com/a/p".into(),
                    track_count: 5,
                    is_album: false,
                }],
            },
            tracks_next_href: None,
            playlists_next_href: None,
            artists_next_href: None,
            tracks_loaded: true,
            playlists_loaded: true,
            artists_loaded: true,
            tab_loading: None,
            loading_more_tab: None,
            request_gen: 1,
        };
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 200_000,
            active_track: Some(top),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let liked = HashSet::new();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1100.0, 800.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_search_view(
                        ui,
                        &theme,
                        &state,
                        &search_state,
                        false,
                        &liked,
                        &mut artwork,
                        "ok",
                        None,
                        false,
                        false,
                    );
                });
            },
        );
        let accent_stroke = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                r.stroke != Stroke::NONE && r.stroke.color == theme.primary.gamma_multiply(0.55)
            }
            _ => false,
        });
        assert!(!accent_stroke);
        let settled_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1100.0, 800.0))),
                time: Some(1.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_search_view(
                        ui,
                        &theme,
                        &state,
                        &search_state,
                        false,
                        &liked,
                        &mut artwork,
                        "ok",
                        None,
                        false,
                        false,
                    );
                });
            },
        );
        let top_dur_regular = settled_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "• 03:20" => t
                .galley
                .job
                .sections
                .iter()
                .all(|s| s.format.font_id == theme.regular(12.0)),
            _ => false,
        });
        assert!(top_dur_regular, "search top duration must use theme.regular(12.0)");
    }

    #[test]
    fn search_renders_all_4_tabs_across_all_5_presets_dark_and_light_at_1280_and_640() {
        use bong::sc_api::record_track_playback_count;
        use crate::ui::classic::pages::test_support::{
            run_all_presets_modes_widths, sample_audio_state, sample_track,
        };

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<_> = (1..=6_u64)
            .map(|i| {
                let t = sample_track(i, &format!("Search Track {i}"), "Sơn Tùng");
                bong::sc_api::record_track_vibe_snapshot(&t, None, None);
                record_track_playback_count(i, i * 15_000);
                t
            })
            .collect();
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();

        for tab in SearchTab::ALL {
            let search_state = SearchState {
                last_query: "sơn tùng".into(),
                active_tab: tab,
                results: UnifiedSearchResults {
                    top_track: Some(tracks[0].clone()),
                    tracks: tracks.clone(),
                    artists: vec![ArtistSummary {
                        id: 10,
                        username: "Sơn Tùng M-TP".into(),
                        avatar_url: None,
                        permalink_url: "https://soundcloud.com/st".into(),
                        followers_count: 1_500_000,
                        track_count: 30,
                    }],
                    playlists: vec![PlaylistSummary {
                        id: 20,
                        system_urn: None,
                        title: "Sky Tour".into(),
                        creator: "M-TP".into(),
                        artwork_url: None,
                        permalink_url: "https://soundcloud.com/st/sets/sky".into(),
                        track_count: 12,
                        is_album: true,
                    }],
                },
                tracks_next_href: Some("https://api-v2.soundcloud.com/search/tracks?offset=25".into()),
                playlists_next_href: Some("https://api-v2.soundcloud.com/search/playlists?offset=12".into()),
                artists_next_href: Some("https://api-v2.soundcloud.com/search/users?offset=12".into()),
                tracks_loaded: true,
                playlists_loaded: true,
                artists_loaded: true,
                tab_loading: None,
                loading_more_tab: None,
                request_gen: 1,
            };
            run_all_presets_modes_widths(|ctx, theme| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_search_view_with_drag(
                        ui,
                        theme,
                        &state,
                        &search_state,
                        false,
                        &liked,
                        &mut artwork,
                        "ok",
                        None,
                        false,
                        false,
                        None,
                        false,
                    );
                });
            });
        }
    }
}
