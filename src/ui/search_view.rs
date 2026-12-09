use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{ArtistSummary, PlaylistSummary, Track, UnifiedSearchResults};
use egui::{
    Align, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, RichText, Sense, Stroke,
    UiBuilder, pos2, vec2,
};

use crate::ui::NavDestination;
use crate::ui::arrive;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb, paint_avatar};
use crate::ui::format_duration_ms;
use crate::ui::icons::{self, HeartAction};
use crate::ui::skeleton::{
    render_card_shelf, render_shelf_header, render_skeleton_track_rows,
    render_skeleton_unified_search,
};
use crate::ui::theme::{BongTheme, bold, display_font_id};
use crate::ui::track_row::{
    ViewsActions, clickable_artist_label, empty_box, format_compact_count,
    paint_artwork_play_overlay, render_error_banner, render_track_context_menu_button,
    render_track_rows_slice,
};

#[derive(Debug, Clone)]
pub enum SearchDetailView {
    Playlist {
        playlist: PlaylistSummary,
        tracks: Vec<Track>,
        is_loading: bool,
    },
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub last_query: String,
    pub results: UnifiedSearchResults,
    pub detail: Option<SearchDetailView>,
    pub request_gen: u64,
}

impl SearchState {
    /// Starts a new search query (clearing stale unified results & detail drill-down)
    /// and returns the new `request_gen` for cancellation filtering.
    pub fn start_new_query(&mut self, query: &str) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.last_query = query.to_string();
        self.results = UnifiedSearchResults::default();
        self.detail = None;
        self.request_gen
    }

    /// Opens an inline Playlist/Album detail drill-down and returns the bumped `request_gen`.
    pub fn open_playlist(&mut self, playlist: PlaylistSummary) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.detail = Some(SearchDetailView::Playlist {
            playlist,
            tracks: Vec::new(),
            is_loading: true,
        });
        self.request_gen
    }

    /// Closes inline detail view and bumps `request_gen` so in-flight detail loads are ignored.
    pub fn close_detail(&mut self) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.detail = None;
        self.request_gen
    }
}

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
) -> (ViewsActions, f32) {
    let mut actions = ViewsActions::default();

    if let Some(ref detail) = search_state.detail {
        let scrolled = render_search_detail(
            ui,
            theme,
            state,
            detail,
            liked_ids,
            artwork,
            error_msg,
            has_dismissable_error,
            reset_scroll,
            &mut actions,
        );
        return (actions, scrolled);
    }

    let results = &search_state.results;
    let active_id = state.active_track.as_ref().map(|t| t.id);
    let is_all_empty = results.top_track.is_none()
        && results.tracks.is_empty()
        && results.artists.is_empty()
        && results.playlists.is_empty();

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Search.scroll_id_salt())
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
                    RichText::new("Tìm kiếm")
                        .font(bold(24.0))
                        .color(theme.on_surface),
                );
                if !(is_searching && is_all_empty) {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(status_msg)
                                .size(13.0)
                                .color(theme.on_surface_variant),
                        )
                        .truncate(),
                    );
                }
                if !results.tracks.is_empty() {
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
                            actions.set_queue_and_play = Some((results.tracks.clone(), 0));
                        }
                    });
                }
            });

            render_error_banner(ui, theme, error_msg, has_dismissable_error, &mut actions);
            ui.add_space(10.0);

            if is_all_empty {
                if is_searching {
                    render_skeleton_unified_search(ui, theme);
                } else {
                    empty_box(
                        ui,
                        theme,
                        "Nhập từ khóa hoặc dán link SoundCloud để tìm bài hát, nghệ sĩ và playlist.",
                    );
                }
                return;
            }

            let avail_w = ui.available_width();
            let top_tracks = &results.tracks[..results.tracks.len().min(4)];

            // Section 1: Kết quả hàng đầu + Bài hát nổi bật (Top 4)
            if results.top_track.is_some() || !top_tracks.is_empty() {
                let top_since = arrive::group(ui, "search_top_section");
                arrive::item(ui, top_since, 0, arrive::RISE, |ui| {
                    let split =
                        avail_w >= 680.0 && results.top_track.is_some() && !top_tracks.is_empty();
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
                                &mut actions,
                            );
                        }
                    }
                });
                ui.add_space(18.0);
            }

            // Section 2: Nghệ sĩ horizontal shelf (hidden scrollbar + < > steppers)
            if !results.artists.is_empty() {
                render_shelf_header(ui, theme, "Nghệ sĩ", "search_artists_shelf", true);
                ui.add_space(8.0);
                render_artists_shelf(ui, theme, &results.artists, artwork, &mut actions);
                ui.add_space(18.0);
            }

            // Section 3: Album & Playlist horizontal shelf (hidden scrollbar + < > steppers)
            if !results.playlists.is_empty() {
                render_shelf_header(
                    ui,
                    theme,
                    "Album & Playlist",
                    "search_playlists_shelf",
                    true,
                );
                ui.add_space(8.0);
                render_playlists_shelf(ui, theme, &results.playlists, artwork, &mut actions);
                ui.add_space(18.0);
            }

            // Section 4: Thêm bài hát (tracks[4..])
            if results.tracks.len() > 4 {
                ui.label(
                    RichText::new("Thêm bài hát")
                        .font(display_font_id(18.0))
                        .color(theme.on_surface),
                );
                ui.add_space(6.0);
                render_track_rows_slice(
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
                    &mut actions,
                );
            }
            let bottom_sp = theme.page_bottom_spacer();
            if bottom_sp > 0.0 {
                ui.add_space(bottom_sp);
            }
            });
        });

    (actions, scroll_out.state.offset.y)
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
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new("Kết quả hàng đầu")
            .font(display_font_id(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    let card_h = 224.0_f32;
    let (card_rect, card_resp) = ui.allocate_exact_size(vec2(width, card_h), Sense::click());
    let pointer_in = card_resp.hovered() || ui.rect_contains_pointer(card_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let bg = if is_active || pointer_in {
        if theme.is_light {
            egui::Color32::from_black_alpha(15)
        } else {
            egui::Color32::from_white_alpha(20)
        }
    } else {
        theme.panel_fill(theme.surface_container)
    };
    ui.painter()
        .rect_filled(card_rect, CornerRadius::same(18), bg);
    if is_active {
        ui.painter().rect_stroke(
            card_rect,
            CornerRadius::same(18),
            Stroke::new(1.0_f32, theme.primary.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
    }

    let mut secondary_interacted = false;

    let inner = card_rect.shrink2(vec2(18.0, 18.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_max_width(inner.width());
            let art_rect = paint_artwork_thumb(
                ui,
                artwork,
                top.artwork_url.as_deref(),
                top.title.chars().next(),
                vec2(88.0, 88.0),
                CornerRadius::same(14),
                theme,
            );
            if pointer_in || is_active {
                paint_artwork_play_overlay(
                    ui.painter(),
                    art_rect,
                    CornerRadius::same(14),
                    18.0,
                );
            }

            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(&top.title)
                        .font(display_font_id(18.0))
                        .color(theme.on_surface),
                )
                .truncate()
                .selectable(false),
            );
            ui.add_space(2.0);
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
                            .monospace()
                            .size(12.0)
                            .color(theme.on_surface_variant),
                    )
                    .selectable(false),
                );
            });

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

                let (pn, enq, copy, _, menu_interacted) = render_track_context_menu_button(
                    ui,
                    theme,
                    Id::new(("search_top_menu", top.id)),
                    true,
                    vec2(30.0, 30.0),
                    15.0,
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
                if menu_interacted {
                    secondary_interacted = true;
                }
            });
        },
    );

    if !secondary_interacted && card_resp.clicked() {
        if let Some(pos) = all_tracks.iter().position(|t| t.id == top.id) {
            actions.set_queue_and_play = Some((all_tracks.to_vec(), pos));
        } else {
            actions.set_queue_and_play = Some((vec![top.clone()], 0));
        }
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
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new("Bài hát nổi bật")
            .font(display_font_id(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    render_track_rows_slice(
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
        actions,
    );
}

fn render_artists_shelf(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artists: &[ArtistSummary],
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    let card_w = 124.0_f32;
    let card_h = 184.0_f32;
    let gap = 12.0_f32;
    render_card_shelf(ui, "search_artists_shelf", card_w, gap, |ui| {
        let since = arrive::group(ui, "search_artists_shelf_items");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, artist) in artists.iter().enumerate() {
                arrive::item(ui, since, idx, arrive::RISE, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, card_h),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.set_min_size(vec2(card_w, card_h));
                            ui.set_max_size(vec2(card_w, card_h));
                            let (card_rect, card_resp) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                            let pointer_in =
                                card_resp.hovered() || ui.rect_contains_pointer(card_rect);
                            if pointer_in {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                ui.painter().rect_filled(
                                    card_rect,
                                    CornerRadius::same(16),
                                    theme.surface_container,
                                );
                            }

                            let inner = card_rect.shrink2(vec2(10.0, 12.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::top_down(Align::Center)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    paint_avatar(
                                        ui,
                                        artwork,
                                        artist.avatar_url.as_deref(),
                                        96.0,
                                        theme,
                                    );
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&artist.username)
                                                .strong()
                                                .size(13.0)
                                                .color(theme.on_surface),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} theo dõi",
                                                format_compact_count(artist.followers_count)
                                            ))
                                            .size(11.0)
                                            .color(theme.on_surface_variant),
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

fn render_playlists_shelf(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    playlists: &[PlaylistSummary],
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    let card_w = 142.0_f32;
    let card_h = 212.0_f32;
    let gap = 12.0_f32;
    render_card_shelf(ui, "search_playlists_shelf", card_w, gap, |ui| {
        let since = arrive::group(ui, "search_playlists_shelf_items");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, pl) in playlists.iter().enumerate() {
                arrive::item(ui, since, idx, arrive::RISE, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, card_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_min_size(vec2(card_w, card_h));
                            ui.set_max_size(vec2(card_w, card_h));
                            let (card_rect, card_resp) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                            let pointer_in =
                                card_resp.hovered() || ui.rect_contains_pointer(card_rect);
                            if pointer_in {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                ui.painter().rect_filled(
                                    card_rect,
                                    CornerRadius::same(16),
                                    theme.surface_container,
                                );
                            }

                            let inner = card_rect.shrink2(vec2(7.0, 6.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::top_down(Align::Min)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    paint_artwork_thumb(
                                        ui,
                                        artwork,
                                        pl.artwork_url.as_deref(),
                                        pl.title.chars().next(),
                                        vec2(128.0, 128.0),
                                        CornerRadius::same(12),
                                        theme,
                                    );
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&pl.title)
                                                .strong()
                                                .size(13.0)
                                                .color(theme.on_surface),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let kind = if pl.is_album { "Album" } else { "Playlist" };
                                        Frame::new()
                                            .fill(theme.secondary_container)
                                            .corner_radius(CornerRadius::same(6))
                                            .stroke(Stroke::NONE)
                                            .inner_margin(Margin::symmetric(5, 1))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(kind)
                                                            .size(10.0)
                                                            .color(theme.on_secondary_container),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&pl.creator)
                                                    .size(11.0)
                                                    .color(theme.on_surface_variant),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    });
                                },
                            );

                            if card_resp.clicked() {
                                actions.open_playlist_detail = Some(pl.clone());
                            }
                        },
                    );
                });
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_search_detail(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    detail: &SearchDetailView,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    reset_scroll: bool,
    actions: &mut ViewsActions,
) -> f32 {
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("bong_playlist_detail_scroll")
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
                    if icons::pill_icon_button(
                        ui,
                        "Quay lại",
                        13.0,
                        theme.surface_container_high,
                        theme.secondary_container,
                        theme.on_surface,
                        13.0,
                        |p, c, fg| icons::paint_back_arrow_icon(p, c, 13.0, fg),
                    )
                    .clicked()
                    {
                        actions.close_search_detail = true;
                    }
                });

                render_error_banner(ui, theme, error_msg, has_dismissable_error, actions);
                ui.add_space(6.0);

                let hdr_since = arrive::group(ui, "search_detail_hdr");
                let (tracks, is_loading, group_key) = match detail {
                    SearchDetailView::Playlist {
                        playlist,
                        tracks,
                        is_loading,
                    } => {
                        arrive::item(ui, hdr_since, 0, arrive::RISE, |ui| {
                            Frame::new()
                                .fill(theme.panel_fill(theme.surface_container))
                                .corner_radius(CornerRadius::same(18))
                                .stroke(Stroke::NONE)
                                .inner_margin(Margin::same(18))
                                .show(ui, |ui| {
                                    let row_w = ui.available_width().max(200.0);
                                    let (row_rect, _) =
                                        ui.allocate_exact_size(vec2(row_w, 76.0), Sense::empty());
                                    let has_play_all = !tracks.is_empty();
                                    let right_reserve = if has_play_all { 132.0 } else { 0.0 };

                                    let art_slot =
                                        egui::Rect::from_min_size(row_rect.min, vec2(76.0, 76.0));
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .max_rect(art_slot)
                                            .layout(Layout::left_to_right(Align::Center)),
                                        |ui| {
                                            paint_artwork_thumb(
                                                ui,
                                                artwork,
                                                playlist.artwork_url.as_deref(),
                                                playlist.title.chars().next(),
                                                vec2(76.0, 76.0),
                                                CornerRadius::same(14),
                                                theme,
                                            );
                                        },
                                    );

                                    let text_left =
                                        (row_rect.left() + 76.0 + 14.0).min(row_rect.right());
                                    let text_right =
                                        (row_rect.right() - right_reserve).max(text_left + 80.0);
                                    let stack_h = 62.0_f32;
                                    let text_top = row_rect.center().y - stack_h * 0.5;
                                    let text_rect = egui::Rect::from_min_max(
                                        pos2(text_left, text_top),
                                        pos2(text_right, text_top + stack_h),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .max_rect(text_rect)
                                            .layout(Layout::top_down(Align::Min)),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.label(
                                                RichText::new(if playlist.is_album {
                                                    "ALBUM"
                                                } else {
                                                    "PLAYLIST"
                                                })
                                                .monospace()
                                                .size(10.5)
                                                .color(theme.primary),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&playlist.title)
                                                        .font(display_font_id(20.0))
                                                        .color(theme.on_surface),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} • {} bài hát",
                                                        playlist.creator, playlist.track_count
                                                    ))
                                                    .size(12.5)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    if has_play_all {
                                        ui.scope_builder(
                                            UiBuilder::new()
                                                .max_rect(row_rect)
                                                .layout(Layout::right_to_left(Align::Center)),
                                            |ui| {
                                                if icons::pill_icon_button(
                                                    ui,
                                                    "Phát tất cả",
                                                    13.0,
                                                    theme.primary,
                                                    theme.primary.linear_multiply(1.08),
                                                    theme.on_primary,
                                                    12.0,
                                                    |p, c, fg| {
                                                        icons::paint_play_icon(p, c, 12.0, fg)
                                                    },
                                                )
                                                .clicked()
                                                {
                                                    actions.set_queue_and_play =
                                                        Some((tracks.clone(), 0));
                                                }
                                            },
                                        );
                                    }
                                });
                        });
                        (
                            tracks.as_slice(),
                            *is_loading,
                            "bong_playlist_detail_rows",
                        )
                    }
                };

                ui.add_space(10.0);
                if is_loading {
                    render_skeleton_track_rows(ui, theme, 7);
                } else if tracks.is_empty() {
                    empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
                } else {
                    render_track_rows_slice(
                        ui,
                        theme,
                        tracks,
                        tracks,
                        0,
                        state.active_track.as_ref().map(|t| t.id),
                        state.is_playing,
                        liked_ids,
                        artwork,
                        group_key,
                        actions,
                    );
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    scroll_out.state.offset.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    fn sample_track(id: u64) -> Track {
        Track {
            id,
            title: format!("Search Track {id}"),
            artist: "Search Artist".into(),
            duration_ms: 195_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/s/{id}"),
            transcodings: Vec::new(),
        }
    }

    fn sample_artist() -> ArtistSummary {
        ArtistSummary {
            id: 77,
            username: "Artist 77".into(),
            avatar_url: None,
            permalink_url: "https://soundcloud.com/a77".into(),
            followers_count: 12_300,
            track_count: 42,
        }
    }

    fn sample_playlist() -> PlaylistSummary {
        PlaylistSummary {
            id: 88,
            title: "Playlist 88".into(),
            creator: "Curator".into(),
            artwork_url: None,
            permalink_url: "https://soundcloud.com/p88".into(),
            track_count: 15,
            is_album: true,
        }
    }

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

    #[test]
    fn search_state_lifecycle_bumps_generation_and_clears_stale_data() {
        let mut st = SearchState::default();
        let g1 = st.start_new_query("vinahouse");
        assert_eq!(g1, 1);
        assert_eq!(st.last_query, "vinahouse");
        st.results.tracks.push(sample_track(1));

        let g2 = st.open_playlist(sample_playlist());
        assert_eq!(g2, 2);
        assert!(matches!(st.detail, Some(SearchDetailView::Playlist { .. })));

        let g3 = st.close_detail();
        assert_eq!(g3, 3);
        assert!(st.detail.is_none());

        let g4 = st.start_new_query("lofi");
        assert_eq!(g4, 4);
        assert!(st.detail.is_none());
        assert!(st.results.tracks.is_empty());
    }

    #[test]
    fn unified_search_view_renders_all_sections_and_detail_without_panicking() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let state = sample_audio_state();
        let liked = HashSet::from([1_u64]);

        let mut search = SearchState {
            results: UnifiedSearchResults {
                top_track: Some(sample_track(1)),
                tracks: (1..=7).map(sample_track).collect(),
                artists: vec![sample_artist()],
                playlists: vec![sample_playlist()],
            },
            ..Default::default()
        };

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_search_view(
                    ui,
                    &theme,
                    &state,
                    &SearchState::default(),
                    true,
                    &liked,
                    &mut artwork,
                    "",
                    None,
                    false,
                    false,
                );
                let _ = render_search_view(
                    ui,
                    &theme,
                    &state,
                    &search,
                    false,
                    &liked,
                    &mut artwork,
                    "7 kết quả",
                    None,
                    false,
                    false,
                );
                search.open_playlist(sample_playlist());
                let _ = render_search_view(
                    ui,
                    &theme,
                    &state,
                    &search,
                    true,
                    &liked,
                    &mut artwork,
                    "",
                    None,
                    false,
                    true,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
