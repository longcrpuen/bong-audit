use std::collections::HashSet;

use bong::audio::{AudioState, ProcessMemoryMb};
use bong::models::{ArtistSummary, PlayHistoryEntry, PlaylistSummary, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke,
    UiBuilder, vec2,
};

use crate::ui::arrive;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::format_duration_ms;
use crate::ui::icons;
use crate::ui::player_bar::paint_slim_slider;
use crate::ui::theme::{BongTheme, display_font_id};
use crate::ui::{LibrarySubTab, SearchTab};

#[derive(Debug, Clone)]
pub enum SearchDetailView {
    Artist {
        artist: ArtistSummary,
        tracks: Vec<Track>,
        is_loading: bool,
    },
    Playlist {
        playlist: PlaylistSummary,
        tracks: Vec<Track>,
        is_loading: bool,
    },
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub active_tab: SearchTab,
    pub last_query: String,
    pub tracks: Vec<Track>,
    pub tracks_loaded_for: Option<String>,
    pub artists: Vec<ArtistSummary>,
    pub artists_loaded_for: Option<String>,
    pub playlists: Vec<PlaylistSummary>,
    pub playlists_loaded_for: Option<String>,
    pub detail: Option<SearchDetailView>,
    pub request_gen: u64,
}

impl SearchState {
    /// Starts a new search query (clearing stale entity results & detail drill-down)
    /// and returns the new `request_gen` for cancellation filtering.
    pub fn start_new_query(&mut self, query: &str) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.last_query = query.to_string();
        self.tracks.clear();
        self.tracks_loaded_for = None;
        self.artists.clear();
        self.artists_loaded_for = None;
        self.playlists.clear();
        self.playlists_loaded_for = None;
        self.detail = None;
        self.request_gen
    }

    /// Switches active search tab and returns `true` if a lazy fetch is needed for `last_query`.
    pub fn switch_tab(&mut self, tab: SearchTab) -> bool {
        self.active_tab = tab;
        self.detail = None;
        let q = self.last_query.trim();
        if q.is_empty() {
            return false;
        }
        match tab {
            SearchTab::Tracks => self.tracks_loaded_for.as_deref() != Some(q),
            SearchTab::Artists => self.artists_loaded_for.as_deref() != Some(q),
            SearchTab::Playlists => self.playlists_loaded_for.as_deref() != Some(q),
        }
    }

    /// Opens an inline Artist detail drill-down and returns the bumped `request_gen`.
    pub fn open_artist(&mut self, artist: ArtistSummary) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.detail = Some(SearchDetailView::Artist {
            artist,
            tracks: Vec::new(),
            is_loading: true,
        });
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

#[derive(Debug, Default)]
pub struct ViewsActions {
    pub set_queue_and_play: Option<(Vec<Track>, usize)>,
    pub enqueue: Option<Track>,
    pub toggle_like: Option<Track>,
    pub play_queue_index: Option<usize>,
    pub remove_queue_index: Option<usize>,
    pub clear_queue: bool,
    pub play_history_entry: Option<PlayHistoryEntry>,
    pub resume_playback: bool,
    pub refresh_history: bool,
    pub switch_library_subtab: Option<LibrarySubTab>,
    pub clear_error: bool,
    pub set_crossfade_ms: Option<u32>,
    pub set_volume: Option<f32>,
    pub set_auto_radio_enabled: Option<bool>,
    pub go_search: bool,
    pub switch_search_tab: Option<SearchTab>,
    pub open_artist_detail: Option<ArtistSummary>,
    pub open_playlist_detail: Option<PlaylistSummary>,
    pub close_search_detail: bool,
}

fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Global collapsible right Queue Drawer accessible across all navigation tabs.
pub fn render_queue_drawer(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    egui::SidePanel::right("bong_queue_drawer")
        .default_width(300.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(theme.surface_container_low)
                .stroke(Stroke::NONE)
                .inner_margin(Margin::same(14)),
        )
        .show(ctx, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Hàng đợi")
                            .font(display_font_id(17.0))
                            .color(theme.on_surface),
                    );
                    Frame::new()
                        .fill(theme.surface_container_high)
                        .corner_radius(CornerRadius::same(10))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(state.queue.len().to_string())
                                        .monospace()
                                        .size(11.0)
                                        .color(theme.on_surface_variant),
                                );
                            });
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let clear_btn = egui::Button::new(
                            RichText::new("Xóa").size(12.0).color(if state.queue.is_empty() {
                                theme.on_surface_variant
                            } else {
                                theme.on_surface
                            }),
                        )
                        .fill(theme.surface_container_high)
                        .corner_radius(CornerRadius::same(12));
                        if ui.add_enabled(!state.queue.is_empty(), clear_btn).clicked() {
                            actions.clear_queue = true;
                        }

                        let vibe_on = state.auto_radio_enabled;
                        let vibe_bg = if vibe_on {
                            theme.primary_container
                        } else {
                            theme.surface_container_high
                        };
                        let vibe_hover = if vibe_on {
                            theme.primary_container.linear_multiply(1.1)
                        } else {
                            theme.secondary_container
                        };
                        let vibe_fg = if vibe_on {
                            theme.on_primary_container
                        } else {
                            theme.on_surface_variant
                        };
                        if icons::pill_icon_button(
                            ui,
                            "Auto-Vibe",
                            11.5,
                            vibe_bg,
                            vibe_hover,
                            vibe_fg,
                            12.0,
                            |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 12.0, fg),
                        )
                        .on_hover_text("Tự động thêm nhạc cùng vibe khi sắp hết hàng đợi")
                        .clicked()
                        {
                            actions.set_auto_radio_enabled = Some(!vibe_on);
                        }
                    });
                });

                ui.add_space(8.0);

                if state.queue.is_empty() {
                    Frame::new()
                        .fill(theme.surface_container)
                        .corner_radius(CornerRadius::same(14))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("Hàng đợi đang trống.")
                                        .size(13.0)
                                        .color(theme.on_surface_variant),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("Nhấn vào bài hát để phát hoặc nhấn + để thêm.")
                                        .size(11.5)
                                        .color(theme.on_surface_variant),
                                );
                            });
                        });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("global_queue_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let row_w = ui.available_width();
                            for (idx, track) in state.queue.iter().enumerate() {
                                let is_cur = state.queue_index == Some(idx);
                                let (row_rect, row_resp) =
                                    ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
                                let pointer_in_row =
                                    row_resp.hovered() || ui.rect_contains_pointer(row_rect);
                                if pointer_in_row {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let fill = if is_cur {
                                    theme.primary_container
                                } else if pointer_in_row {
                                    theme.surface_container_high
                                } else {
                                    theme.surface_container
                                };
                                ui.painter()
                                    .rect_filled(row_rect, CornerRadius::same(12), fill);

                                let mut remove_clicked = false;
                                let inner_rect = row_rect.shrink2(vec2(8.0, 6.0));
                                ui.scope_builder(
                                    UiBuilder::new()
                                        .max_rect(inner_rect)
                                        .layout(Layout::left_to_right(Align::Center)),
                                    |ui| {
                                        paint_artwork_thumb(
                                            ui,
                                            artwork,
                                            track.artwork_url.as_deref(),
                                            track.title.chars().next(),
                                            vec2(40.0, 40.0),
                                            CornerRadius::same(8),
                                            theme,
                                        );

                                        let text_w = (inner_rect.width() - 40.0 - 90.0).max(60.0);
                                        ui.vertical(|ui| {
                                            ui.set_max_width(text_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.title)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(if is_cur {
                                                            theme.on_primary_container
                                                        } else {
                                                            theme.on_surface
                                                        }),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.artist)
                                                        .size(11.5)
                                                        .color(if is_cur {
                                                            theme.on_primary_container
                                                        } else {
                                                            theme.on_surface_variant
                                                        }),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        });

                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let rm_resp = icons::icon_only_button(
                                                    ui,
                                                    vec2(24.0, 24.0),
                                                    CornerRadius::same(12),
                                                    Color32::TRANSPARENT,
                                                    theme.error_container,
                                                    Some("Xóa khỏi hàng đợi"),
                                                    |p, c, hovered| {
                                                        let fg = if hovered {
                                                            theme.error
                                                        } else if is_cur {
                                                            theme.on_primary_container
                                                        } else {
                                                            theme.on_surface_variant
                                                        };
                                                        icons::paint_close_icon(p, c, 9.0, fg);
                                                    },
                                                );
                                                if rm_resp.clicked() {
                                                    remove_clicked = true;
                                                    actions.remove_queue_index = Some(idx);
                                                }
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format_duration_ms(
                                                            track.duration_ms,
                                                        ))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if is_cur {
                                                            theme.on_primary_container
                                                        } else {
                                                            theme.on_surface_variant
                                                        }),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    },
                                );

                                if !remove_clicked && row_resp.clicked() {
                                    actions.play_queue_index = Some(idx);
                                }
                                ui.add_space(4.0);
                            }
                        });
                }
            });
        });

    actions
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_tracks: &[Track],
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    artwork: &mut ArtworkCache,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    egui::ScrollArea::vertical()
        .id_salt("bong_home_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new("Trang chủ")
                    .font(display_font_id(24.0))
                    .color(theme.on_surface),
            );
            ui.add_space(8.0);

            let avail_w = ui.available_width();
            let bento_gap = 12.0_f32;
            let bento_h = 118.0_f32;
            let side_by_side = avail_w >= 480.0;
            let hero_w = if side_by_side {
                ((avail_w - bento_gap) * 0.62)
                    .floor()
                    .max(260.0)
                    .min((avail_w - bento_gap - 200.0).max(200.0))
            } else {
                avail_w
            };
            let stats_w = if side_by_side {
                (avail_w - bento_gap - hero_w).max(200.0)
            } else {
                avail_w
            };

            let mut render_hero_card = |ui: &mut egui::Ui, w: f32, actions: &mut ViewsActions| {
                ui.allocate_ui_with_layout(
                    vec2(w, bento_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_size(vec2(w, bento_h));
                        ui.set_max_size(vec2(w, bento_h));
                        let (card_rect, card_resp) =
                            ui.allocate_exact_size(vec2(w, bento_h), Sense::click());
                        let pointer_in_card =
                            card_resp.hovered() || ui.rect_contains_pointer(card_rect);
                        if pointer_in_card {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let card_bg = if pointer_in_card {
                            theme.surface_container_high
                        } else {
                            theme.surface_container
                        };
                        ui.painter()
                            .rect_filled(card_rect, CornerRadius::same(14), card_bg);

                        let mut btn_clicked = false;
                        let inner_rect = card_rect.shrink2(vec2(14.0, 14.0));
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(inner_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                            |ui| {
                                let hero_art_url = state
                                    .active_track
                                    .as_ref()
                                    .and_then(|t| t.artwork_url.as_deref())
                                    .or_else(|| history.first().and_then(|h| h.artwork_url.as_deref()))
                                    .or_else(|| {
                                        liked_tracks.first().and_then(|t| t.artwork_url.as_deref())
                                    });
                                let hero_char = state
                                    .active_track
                                    .as_ref()
                                    .and_then(|t| t.title.chars().next())
                                    .or_else(|| history.first().and_then(|h| h.title.chars().next()))
                                    .or_else(|| {
                                        liked_tracks.first().and_then(|t| t.title.chars().next())
                                    });

                                paint_artwork_thumb(
                                    ui,
                                    artwork,
                                    hero_art_url,
                                    hero_char,
                                    vec2(84.0, 84.0),
                                    CornerRadius::same(12),
                                    theme,
                                );

                                ui.add_space(12.0);
                                let col_w = (inner_rect.width() - 84.0 - 12.0).max(100.0);
                                ui.allocate_ui_with_layout(
                                    vec2(col_w, inner_rect.height()),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_min_width(col_w);
                                        ui.set_max_width(col_w);
                                        ui.label(
                                            RichText::new("TIẾP TỤC NGHE")
                                                .monospace()
                                                .size(10.5)
                                                .color(theme.primary),
                                        );
                                        ui.add_space(2.0);

                                        if let Some(ref active) = state.active_track {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&active.title)
                                                        .font(display_font_id(18.0))
                                                        .color(theme.on_surface),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} • {}",
                                                        active.artist,
                                                        format_duration_ms(active.duration_ms)
                                                    ))
                                                    .size(12.0)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add_space(4.0);
                                            let lbl = if state.is_playing {
                                                "Đang phát"
                                            } else {
                                                "Phát tiếp"
                                            };
                                            if icons::pill_icon_button(
                                                ui,
                                                lbl,
                                                12.5,
                                                theme.primary,
                                                theme.primary.linear_multiply(1.08),
                                                theme.on_primary,
                                                12.0,
                                                |p, c, fg| {
                                                    if state.is_playing {
                                                        icons::paint_pause_icon(p, c, 11.0, fg);
                                                    } else {
                                                        icons::paint_play_icon(p, c, 12.0, fg);
                                                    }
                                                },
                                            )
                                            .clicked()
                                            {
                                                btn_clicked = true;
                                                if !state.is_playing {
                                                    actions.resume_playback = true;
                                                }
                                            }
                                        } else if let Some(first_hist) = history.first() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&first_hist.title)
                                                        .font(display_font_id(18.0))
                                                        .color(theme.on_surface),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} • {}",
                                                        first_hist.artist,
                                                        format_duration_ms(first_hist.duration_ms)
                                                    ))
                                                    .size(12.0)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add_space(4.0);
                                            if icons::pill_icon_button(
                                                ui,
                                                "Phát tiếp",
                                                12.5,
                                                theme.primary,
                                                theme.primary.linear_multiply(1.08),
                                                theme.on_primary,
                                                12.0,
                                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                            )
                                            .clicked()
                                            {
                                                btn_clicked = true;
                                                actions.play_history_entry =
                                                    Some(first_hist.clone());
                                            }
                                        } else if let Some(first_liked) = liked_tracks.first() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&first_liked.title)
                                                        .font(display_font_id(18.0))
                                                        .color(theme.on_surface),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} • {}",
                                                        first_liked.artist,
                                                        format_duration_ms(first_liked.duration_ms)
                                                    ))
                                                    .size(12.0)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add_space(4.0);
                                            if icons::pill_icon_button(
                                                ui,
                                                "Phát tiếp",
                                                12.5,
                                                theme.primary,
                                                theme.primary.linear_multiply(1.08),
                                                theme.on_primary,
                                                12.0,
                                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                            )
                                            .clicked()
                                            {
                                                btn_clicked = true;
                                                actions.set_queue_and_play =
                                                    Some((liked_tracks.to_vec(), 0));
                                            }
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new("Chào mừng đến với Bông")
                                                        .font(display_font_id(18.0))
                                                        .color(theme.on_surface),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(
                                                        "Tìm kiếm bài hát hoặc dán link SoundCloud.",
                                                    )
                                                    .size(12.0)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                            ui.add_space(4.0);
                                            if icons::pill_icon_button(
                                                ui,
                                                "Mở Tìm kiếm (Ctrl+K)",
                                                12.5,
                                                theme.primary_container,
                                                theme.primary_container.linear_multiply(1.1),
                                                theme.on_primary_container,
                                                12.0,
                                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                            )
                                            .clicked()
                                            {
                                                btn_clicked = true;
                                                actions.go_search = true;
                                            }
                                        }
                                    },
                                );
                            },
                        );

                        if !btn_clicked && card_resp.clicked() {
                            if state.active_track.is_some() {
                                if !state.is_playing {
                                    actions.resume_playback = true;
                                }
                            } else if let Some(first_hist) = history.first() {
                                actions.play_history_entry = Some(first_hist.clone());
                            } else if !liked_tracks.is_empty() {
                                actions.set_queue_and_play = Some((liked_tracks.to_vec(), 0));
                            } else {
                                actions.go_search = true;
                            }
                        }
                    },
                );
            };

            let render_overview_card = |ui: &mut egui::Ui, w: f32| {
                ui.allocate_ui_with_layout(
                    vec2(w, bento_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_size(vec2(w, bento_h));
                        ui.set_max_size(vec2(w, bento_h));
                        let (card_rect, _) =
                            ui.allocate_exact_size(vec2(w, bento_h), Sense::hover());
                        ui.painter().rect_filled(
                            card_rect,
                            CornerRadius::same(14),
                            theme.surface_container,
                        );
                        let inner_rect = card_rect.shrink2(vec2(14.0, 14.0));
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(inner_rect)
                                .layout(Layout::top_down(Align::Min)),
                            |ui| {
                                ui.label(
                                    RichText::new("TỔNG QUAN")
                                        .monospace()
                                        .size(10.5)
                                        .color(theme.on_surface_variant),
                                );
                                ui.add_space(6.0);

                                let half_w = ((inner_rect.width() - 10.0) * 0.5).floor().max(64.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    ui.allocate_ui_with_layout(
                                        vec2(half_w, 32.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            metric_cell(
                                                ui,
                                                theme,
                                                "Đã thích",
                                                &liked_tracks.len().to_string(),
                                                theme.on_surface,
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        vec2(half_w, 32.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            metric_cell(
                                                ui,
                                                theme,
                                                "Lịch sử",
                                                &history.len().to_string(),
                                                theme.on_surface,
                                            );
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    ui.allocate_ui_with_layout(
                                        vec2(half_w, 32.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            metric_cell(
                                                ui,
                                                theme,
                                                "Auto-Mix",
                                                &format!("{} ms", state.crossfade_ms),
                                                theme.primary,
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        vec2(half_w, 32.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            metric_cell(
                                                ui,
                                                theme,
                                                "Auto-Vibe",
                                                if state.auto_radio_enabled {
                                                    "Bật"
                                                } else {
                                                    "Tắt"
                                                },
                                                if state.auto_radio_enabled {
                                                    theme.ready_badge
                                                } else {
                                                    theme.on_surface_variant
                                                },
                                            );
                                        },
                                    );
                                });
                            },
                        );
                    },
                );
            };

            let bento_since = arrive::group(ui, "home_bento");
            if side_by_side {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    arrive::item(ui, bento_since, 0, 16.0, |ui| {
                        render_hero_card(ui, hero_w, &mut actions);
                    });
                    ui.add_space(bento_gap);
                    arrive::item(ui, bento_since, 1, 16.0, |ui| {
                        render_overview_card(ui, stats_w);
                    });
                });
            } else {
                arrive::item(ui, bento_since, 0, 16.0, |ui| {
                    render_hero_card(ui, hero_w, &mut actions);
                });
                ui.add_space(10.0);
                arrive::item(ui, bento_since, 1, 16.0, |ui| {
                    render_overview_card(ui, stats_w);
                });
            }

            ui.add_space(16.0);
            ui.label(
                RichText::new("Nghe gần đây")
                    .font(display_font_id(18.0))
                    .color(theme.on_surface),
            );
            ui.add_space(6.0);

            if history.is_empty() {
                Frame::new()
                    .fill(theme.surface_container_low)
                    .corner_radius(CornerRadius::same(16))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Chưa có lịch sử phát gần đây.")
                                    .color(theme.on_surface_variant),
                            );
                        });
                    });
            } else {
                let gap = 10.0_f32;
                let cols = if avail_w >= 860.0 {
                    3
                } else if avail_w >= 540.0 {
                    2
                } else {
                    1
                };
                let card_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32)
                    .floor()
                    .max(200.0);
                let recent: Vec<&PlayHistoryEntry> = history.iter().take(9).collect();
                let recent_since = arrive::group(ui, "home_recent");

                for (row_idx, row) in recent.chunks(cols).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (col_idx, &entry) in row.iter().enumerate() {
                            let seq = row_idx * cols + col_idx;
                            arrive::item(ui, recent_since, seq, 16.0, |ui| {
                                ui.allocate_ui_with_layout(
                                    vec2(card_w, 72.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_min_width(card_w);
                                        ui.set_max_width(card_w);
                                        let is_active = state
                                            .active_track
                                            .as_ref()
                                            .is_some_and(|t| t.id == entry.track_id);
                                        let (card_rect, card_resp) = ui.allocate_exact_size(
                                            vec2(card_w, 72.0),
                                            Sense::click(),
                                        );
                                        let pointer_in = card_resp.hovered()
                                            || ui.rect_contains_pointer(card_rect);
                                        if pointer_in {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        let card_fill = if is_active {
                                            theme.secondary_container
                                        } else if pointer_in {
                                            theme.surface_container_high
                                        } else {
                                            theme.surface_container
                                        };
                                        ui.painter().rect_filled(
                                            card_rect,
                                            CornerRadius::same(14),
                                            card_fill,
                                        );

                                        let mut secondary_interacted = false;
                                        let inner = card_rect.shrink2(vec2(10.0, 10.0));
                                        ui.scope_builder(
                                            UiBuilder::new()
                                                .max_rect(inner)
                                                .layout(Layout::left_to_right(Align::Center)),
                                            |ui| {
                                                paint_artwork_thumb(
                                                    ui,
                                                    artwork,
                                                    entry.artwork_url.as_deref(),
                                                    entry.title.chars().next(),
                                                    vec2(48.0, 48.0),
                                                    CornerRadius::same(10),
                                                    theme,
                                                );

                                                let text_w =
                                                    (inner.width() - 48.0 - 74.0).max(56.0);
                                                ui.allocate_ui_with_layout(
                                                    vec2(text_w, inner.height()),
                                                    Layout::top_down(Align::Min),
                                                    |ui| {
                                                        ui.set_max_width(text_w);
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
                                                                RichText::new(format!(
                                                                    "{} • {}",
                                                                    entry.artist,
                                                                    format_duration_ms(
                                                                        entry.duration_ms
                                                                    )
                                                                ))
                                                                .size(11.5)
                                                                .color(theme.on_surface_variant),
                                                            )
                                                            .truncate()
                                                            .selectable(false),
                                                        );
                                                    },
                                                );

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let is_liked =
                                                            liked_ids.contains(&entry.track_id);
                                                        let like_out = icons::like_button(
                                                            ui,
                                                            ("home_recent_like", entry.track_id),
                                                            is_liked,
                                                            vec2(26.0, 26.0),
                                                            13.5,
                                                            theme.surface_container_low,
                                                            theme,
                                                        );
                                                        if like_out.toggled {
                                                            actions.toggle_like =
                                                                Some(entry.to_track());
                                                        }
                                                        if like_out.toggled
                                                            || like_out.response.clicked()
                                                            || like_out
                                                                .response
                                                                .is_pointer_button_down_on()
                                                            || like_out.response.hovered()
                                                        {
                                                            secondary_interacted = true;
                                                        }

                                                        let plus_resp = icons::icon_only_button(
                                                            ui,
                                                            vec2(26.0, 26.0),
                                                            CornerRadius::same(13),
                                                            Color32::TRANSPARENT,
                                                            theme.surface_container_low,
                                                            Some("Thêm vào hàng đợi"),
                                                            |p, c, hovered| {
                                                                let fg = if hovered {
                                                                    theme.primary
                                                                } else {
                                                                    theme.on_surface_variant
                                                                };
                                                                icons::paint_plus_icon(
                                                                    p, c, 12.0, fg,
                                                                );
                                                            },
                                                        );
                                                        if plus_resp.clicked() {
                                                            actions.enqueue =
                                                                Some(entry.to_track());
                                                        }
                                                        if plus_resp.clicked()
                                                            || plus_resp.is_pointer_button_down_on()
                                                            || plus_resp.hovered()
                                                        {
                                                            secondary_interacted = true;
                                                        }
                                                    },
                                                );
                                            },
                                        );

                                        if !secondary_interacted && card_resp.clicked() {
                                            actions.play_history_entry = Some(entry.clone());
                                        }
                                    },
                                );
                            });
                        }
                    });
                    ui.add_space(gap);
                }
            }
        });

    actions
}

fn metric_cell(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    label: &str,
    value: &str,
    val_color: Color32,
) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .size(11.0)
                .color(theme.on_surface_variant),
        );
        ui.label(
            RichText::new(value)
                .monospace()
                .strong()
                .size(14.0)
                .color(val_color),
        );
    });
}

#[allow(clippy::too_many_arguments)]
pub fn render_search_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    search_state: &SearchState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    status_msg: &str,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    if let Some(ref detail) = search_state.detail {
        render_search_detail(
            ui,
            theme,
            state,
            detail,
            liked_ids,
            artwork,
            error_msg,
            has_dismissable_error,
            &mut actions,
        );
        return actions;
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Tìm kiếm")
                .font(display_font_id(22.0))
                .color(theme.on_surface),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(status_msg)
                    .size(13.0)
                    .color(theme.on_surface_variant),
            )
            .truncate(),
        );
        if search_state.active_tab == SearchTab::Tracks && !search_state.tracks.is_empty() {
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
                    actions.set_queue_and_play = Some((search_state.tracks.clone(), 0));
                }
            });
        }
    });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        for (tab, label) in [
            (SearchTab::Tracks, "Bài hát"),
            (SearchTab::Artists, "Nghệ sĩ"),
            (SearchTab::Playlists, "Playlist & Album"),
        ] {
            let selected = search_state.active_tab == tab;
            let btn = egui::Button::new(RichText::new(label).size(13.0).color(if selected {
                theme.on_secondary_container
            } else {
                theme.on_surface_variant
            }))
            .fill(if selected {
                theme.secondary_container
            } else {
                theme.surface_container_low
            })
            .corner_radius(CornerRadius::same(16));
            if ui.add(btn).clicked() && !selected {
                actions.switch_search_tab = Some(tab);
            }
        }
    });

    render_error_banner(ui, theme, error_msg, has_dismissable_error, &mut actions);
    ui.add_space(8.0);

    match search_state.active_tab {
        SearchTab::Tracks => {
            render_track_list_inner(
                ui,
                theme,
                &search_state.tracks,
                state.active_track.as_ref().map(|t| t.id),
                liked_ids,
                artwork,
                "bong_search_tracks_scroll",
                &mut actions,
            );
        }
        SearchTab::Artists => {
            render_artist_grid(ui, theme, &search_state.artists, artwork, &mut actions);
        }
        SearchTab::Playlists => {
            render_playlist_grid(ui, theme, &search_state.playlists, artwork, &mut actions);
        }
    }

    actions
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
    actions: &mut ViewsActions,
) {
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
    let (tracks, is_loading, scroll_id) = match detail {
        SearchDetailView::Artist {
            artist,
            tracks,
            is_loading,
        } => {
            arrive::item(ui, hdr_since, 0, 16.0, |ui| {
                Frame::new()
                    .fill(theme.surface_container)
                    .corner_radius(CornerRadius::same(18))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_centered(|ui| {
                                paint_artwork_thumb(
                                    ui,
                                    artwork,
                                    artist.avatar_url.as_deref(),
                                    artist.username.chars().next(),
                                    vec2(76.0, 76.0),
                                    CornerRadius::same(38),
                                    theme,
                                );
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 160.0).max(140.0));
                                    ui.label(
                                        RichText::new("NGHỆ SĨ")
                                            .monospace()
                                            .size(10.5)
                                            .color(theme.primary),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&artist.username)
                                                .font(display_font_id(20.0))
                                                .color(theme.on_surface),
                                        )
                                        .truncate(),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} người theo dõi • {} bài hát",
                                            format_compact_count(artist.followers_count),
                                            artist.track_count
                                        ))
                                        .size(12.5)
                                        .color(theme.on_surface_variant),
                                    );
                                });
                                if !tracks.is_empty() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if icons::pill_icon_button(
                                            ui,
                                            "Phát tất cả",
                                            13.0,
                                            theme.primary,
                                            theme.primary.linear_multiply(1.08),
                                            theme.on_primary,
                                            12.0,
                                            |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                        )
                                        .clicked()
                                        {
                                            actions.set_queue_and_play = Some((tracks.clone(), 0));
                                        }
                                    });
                                }
                            });
                        });
                    });
            });
            (tracks.as_slice(), *is_loading, "bong_artist_detail_scroll")
        }
        SearchDetailView::Playlist {
            playlist,
            tracks,
            is_loading,
        } => {
            arrive::item(ui, hdr_since, 0, 16.0, |ui| {
                Frame::new()
                    .fill(theme.surface_container)
                    .corner_radius(CornerRadius::same(18))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_centered(|ui| {
                                paint_artwork_thumb(
                                    ui,
                                    artwork,
                                    playlist.artwork_url.as_deref(),
                                    playlist.title.chars().next(),
                                    vec2(76.0, 76.0),
                                    CornerRadius::same(14),
                                    theme,
                                );
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 160.0).max(140.0));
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
                                });
                                if !tracks.is_empty() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if icons::pill_icon_button(
                                            ui,
                                            "Phát tất cả",
                                            13.0,
                                            theme.primary,
                                            theme.primary.linear_multiply(1.08),
                                            theme.on_primary,
                                            12.0,
                                            |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                        )
                                        .clicked()
                                        {
                                            actions.set_queue_and_play = Some((tracks.clone(), 0));
                                        }
                                    });
                                }
                            });
                        });
                    });
            });
            (
                tracks.as_slice(),
                *is_loading,
                "bong_playlist_detail_scroll",
            )
        }
    };

    ui.add_space(8.0);
    if is_loading {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(18.0).color(theme.primary));
            ui.label(
                RichText::new("Đang tải danh sách bài hát...")
                    .size(13.0)
                    .color(theme.on_surface_variant),
            );
        });
    } else {
        render_track_list_inner(
            ui,
            theme,
            tracks,
            state.active_track.as_ref().map(|t| t.id),
            liked_ids,
            artwork,
            scroll_id,
            actions,
        );
    }
}

fn render_artist_grid(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artists: &[ArtistSummary],
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    if artists.is_empty() {
        empty_box(ui, theme, "Chưa có nghệ sĩ nào để hiển thị.");
        return;
    }

    let avail_w = ui.available_width();
    let gap = 12.0_f32;
    let cols = ((avail_w + gap) / 210.0).floor().clamp(2.0, 4.0) as usize;
    let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(175.0);

    egui::ScrollArea::vertical()
        .id_salt("bong_search_artists_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let since = arrive::group(ui, "search_artists");
            for (row_idx, row) in artists.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (col_idx, artist) in row.iter().enumerate() {
                        let seq = row_idx * cols + col_idx;
                        arrive::item(ui, since, seq, 16.0, |ui| {
                            ui.allocate_ui_with_layout(
                                vec2(card_w, 84.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_min_width(card_w);
                                    ui.set_max_width(card_w);
                                    let (card_rect, card_resp) =
                                        ui.allocate_exact_size(vec2(card_w, 84.0), Sense::click());
                                    let pointer_in =
                                        card_resp.hovered() || ui.rect_contains_pointer(card_rect);
                                    if pointer_in {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    let fill = if pointer_in {
                                        theme.surface_container_high
                                    } else {
                                        theme.surface_container
                                    };
                                    ui.painter().rect_filled(
                                        card_rect,
                                        CornerRadius::same(16),
                                        fill,
                                    );

                                    let inner = card_rect.shrink2(vec2(12.0, 12.0));
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .max_rect(inner)
                                            .layout(Layout::left_to_right(Align::Center)),
                                        |ui| {
                                            paint_artwork_thumb(
                                                ui,
                                                artwork,
                                                artist.avatar_url.as_deref(),
                                                artist.username.chars().next(),
                                                vec2(56.0, 56.0),
                                                CornerRadius::same(28),
                                                theme,
                                            );
                                            ui.vertical(|ui| {
                                                ui.set_max_width(
                                                    (inner.width() - 66.0).max(80.0),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&artist.username)
                                                            .strong()
                                                            .size(13.5)
                                                            .color(theme.on_surface),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{} theo dõi • {} bài",
                                                            format_compact_count(
                                                                artist.followers_count
                                                            ),
                                                            artist.track_count
                                                        ))
                                                        .size(11.5)
                                                        .color(theme.on_surface_variant),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            });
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
                ui.add_space(gap);
            }
        });
}

fn render_playlist_grid(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    playlists: &[PlaylistSummary],
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    if playlists.is_empty() {
        empty_box(ui, theme, "Chưa có playlist hoặc album nào để hiển thị.");
        return;
    }

    let avail_w = ui.available_width();
    let gap = 12.0_f32;
    let cols = ((avail_w + gap) / 230.0).floor().clamp(2.0, 4.0) as usize;
    let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(185.0);

    egui::ScrollArea::vertical()
        .id_salt("bong_search_playlists_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let since = arrive::group(ui, "search_playlists");
            for (row_idx, row) in playlists.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (col_idx, pl) in row.iter().enumerate() {
                        let seq = row_idx * cols + col_idx;
                        arrive::item(ui, since, seq, 16.0, |ui| {
                            ui.allocate_ui_with_layout(
                                vec2(card_w, 88.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_min_width(card_w);
                                    ui.set_max_width(card_w);
                                    let (card_rect, card_resp) =
                                        ui.allocate_exact_size(vec2(card_w, 88.0), Sense::click());
                                    let pointer_in =
                                        card_resp.hovered() || ui.rect_contains_pointer(card_rect);
                                    if pointer_in {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    let fill = if pointer_in {
                                        theme.surface_container_high
                                    } else {
                                        theme.surface_container
                                    };
                                    ui.painter().rect_filled(
                                        card_rect,
                                        CornerRadius::same(16),
                                        fill,
                                    );

                                    let inner = card_rect.shrink2(vec2(12.0, 12.0));
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .max_rect(inner)
                                            .layout(Layout::left_to_right(Align::Center)),
                                        |ui| {
                                            paint_artwork_thumb(
                                                ui,
                                                artwork,
                                                pl.artwork_url.as_deref(),
                                                pl.title.chars().next(),
                                                vec2(56.0, 56.0),
                                                CornerRadius::same(12),
                                                theme,
                                            );
                                            ui.vertical(|ui| {
                                                ui.set_max_width(
                                                    (inner.width() - 66.0).max(80.0),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&pl.title)
                                                            .strong()
                                                            .size(13.5)
                                                            .color(theme.on_surface),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&pl.creator)
                                                            .size(11.5)
                                                            .color(theme.on_surface_variant),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                                ui.horizontal(|ui| {
                                                    let kind = if pl.is_album {
                                                        "Album"
                                                    } else {
                                                        "Playlist"
                                                    };
                                                    Frame::new()
                                                        .fill(theme.secondary_container)
                                                        .corner_radius(CornerRadius::same(8))
                                                        .stroke(Stroke::NONE)
                                                        .inner_margin(Margin::symmetric(6, 1))
                                                        .show(ui, |ui| {
                                                            ui.vertical(|ui| {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(kind)
                                                                            .size(10.5)
                                                                            .color(
                                                                                theme
                                                                                    .on_secondary_container,
                                                                            ),
                                                                    )
                                                                    .selectable(false),
                                                                );
                                                            });
                                                        });
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "{} bài",
                                                                pl.track_count
                                                            ))
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(theme.on_surface_variant),
                                                        )
                                                        .selectable(false),
                                                    );
                                                });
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
                ui.add_space(gap);
            }
        });
}

fn render_error_banner(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    actions: &mut ViewsActions,
) {
    if let Some(err) = error_msg {
        ui.add_space(6.0);
        Frame::new()
            .fill(theme.error_container)
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Lỗi: {err}")).color(theme.error));
                        if has_dismissable_error && ui.small_button("Đóng").clicked() {
                            actions.clear_error = true;
                        }
                    });
                });
            });
    }
}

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
            render_track_list_inner(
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
                                let row_outcome = render_clickable_track_row(
                                    ui,
                                    theme,
                                    artwork,
                                    ("lib_history_like", entry.track_id),
                                    &entry.title,
                                    &entry.artist,
                                    entry.duration_ms,
                                    entry.artwork_url.as_deref(),
                                    is_active,
                                    is_liked,
                                );
                                if row_outcome.enqueue_clicked {
                                    actions.enqueue = Some(entry.to_track());
                                }
                                if row_outcome.like_clicked {
                                    actions.toggle_like = Some(entry.to_track());
                                }
                                if row_outcome.row_clicked {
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

pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    egui::ScrollArea::vertical()
        .id_salt("bong_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new("Cài đặt")
                    .font(display_font_id(24.0))
                    .color(theme.on_surface),
            );
            ui.add_space(8.0);
            let settings_since = arrive::group(ui, "settings_cards");

            // Card 1: Audio & Auto-Mix
            arrive::item(ui, settings_since, 0, 16.0, |ui| {
                settings_card(ui, theme, "Âm thanh & Asymmetric DJ Auto-Mix", |ui| {
                    ui.horizontal(|ui| {
                        let mut xfade_f = state.crossfade_ms.min(8_000) as f32;
                        ui.allocate_ui_with_layout(
                            vec2(152.0, 22.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label("Auto-Mix mặc định:");
                            },
                        );
                        if paint_slim_slider(
                            ui,
                            egui::Id::new("bong_settings_xfade_slider"),
                            &mut xfade_f,
                            0.0..=8000.0,
                            180.0,
                            theme,
                        )
                        .changed()
                        {
                            actions.set_crossfade_ms = Some(xfade_f.round() as u32);
                        }
                        ui.label(
                            RichText::new(format!("{} ms", xfade_f.round() as u32))
                                .monospace()
                                .color(theme.primary),
                        );
                    });
                    ui.horizontal(|ui| {
                        let mut vol = (state.volume * 100.0).round();
                        ui.allocate_ui_with_layout(
                            vec2(152.0, 22.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label("Âm lượng tổng:");
                            },
                        );
                        if paint_slim_slider(
                            ui,
                            egui::Id::new("bong_settings_vol_slider"),
                            &mut vol,
                            0.0..=100.0,
                            180.0,
                            theme,
                        )
                        .changed()
                        {
                            actions.set_volume = Some((vol / 100.0).clamp(0.0, 1.0));
                        }
                        ui.label(RichText::new(format!("{vol:.0}%")).monospace());
                    });
                    ui.horizontal(|ui| {
                        ui.label("Auto-Vibe (tự nối bài liên quan):");
                        let vibe_on = state.auto_radio_enabled;
                        let vibe_bg = if vibe_on {
                            theme.primary_container
                        } else {
                            theme.surface_container_high
                        };
                        let vibe_hover = if vibe_on {
                            theme.primary_container.linear_multiply(1.1)
                        } else {
                            theme.secondary_container
                        };
                        let vibe_fg = if vibe_on {
                            theme.on_primary_container
                        } else {
                            theme.on_surface_variant
                        };
                        if icons::pill_icon_button(
                            ui,
                            if vibe_on { "Đang bật" } else { "Đang tắt" },
                            12.0,
                            vibe_bg,
                            vibe_hover,
                            vibe_fg,
                            12.0,
                            |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 12.0, fg),
                        )
                        .clicked()
                        {
                            actions.set_auto_radio_enabled = Some(!vibe_on);
                        }
                    });
                    ui.label(
                        RichText::new(
                            "• Chồng âm >= 1200 ms: Hold-Out / Early-In 3 pha (LR4 230 Hz Bass-Swap + LP 18kHz->550Hz).\n\
                             • Chuyển bài thủ công dùng thanh Auto-Mix (tối đa 2000 ms); tua lùi crossfade 75 ms không ngắt tiếng.",
                        )
                        .size(12.5)
                        .color(theme.on_surface_variant),
                    );
                });
            });

            ui.add_space(10.0);

            // Card 2: RAM & GPU Telemetry
            arrive::item(ui, settings_since, 1, 16.0, |ui| {
                settings_card(ui, theme, "Hiệu năng & GPU (Direct3D 11)", |ui| {
                    ui.label(
                        RichText::new(format!("GPU Adapter (Minimum Power): {gpu_adapter_name}"))
                            .monospace()
                            .size(12.5)
                            .color(theme.on_surface),
                    );
                    ui.label(
                        RichText::new(format!(
                            "RAM PrivateWS: {:.1} MB  |  WS: {:.1} MB  |  Commit: {:.1} MB",
                            ram.private_working_set_mb, ram.working_set_mb, ram.private_commit_mb
                        ))
                        .monospace()
                        .size(12.5)
                        .color(theme.primary),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Engine Gen: {}  |  Voices: {}  |  Next Ready: {}",
                            state.generation_id,
                            state.active_voices,
                            if state.next_ready { "Có" } else { "Không" }
                        ))
                        .monospace()
                        .size(12.0)
                        .color(theme.on_surface_variant),
                    );
                });
            });

            ui.add_space(10.0);

            // Card 3: Theme Preset (Wave 3 placeholder)
            arrive::item(ui, settings_since, 2, 16.0, |ui| {
                settings_card(ui, theme, "Giao diện M3E Expressive", |ui| {
                    ui.horizontal(|ui| {
                        let (sw_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                        ui.painter()
                            .circle_filled(sw_rect.center(), 9.0, theme.primary);
                        ui.label(
                            RichText::new(theme.preset_label())
                                .strong()
                                .color(theme.on_surface),
                        );
                    });
                    ui.label(
                        RichText::new(
                            "Wave 3 sẽ mở khóa thêm preset M3E Tonal và Linux Rice (hình nền tùy biến + HCT auto-accent).",
                        )
                        .size(12.5)
                        .color(theme.on_surface_variant),
                    );
                });
            });
        });

    actions
}

fn settings_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    Frame::new()
        .fill(theme.surface_container)
        .corner_radius(CornerRadius::same(18))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(title)
                        .font(display_font_id(16.0))
                        .color(theme.on_surface),
                );
                ui.add_space(6.0);
                add_contents(ui);
            });
        });
}

fn empty_box(ui: &mut egui::Ui, theme: &BongTheme, msg: &str) {
    Frame::new()
        .fill(theme.surface_container_low)
        .corner_radius(CornerRadius::same(16))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(msg).color(theme.on_surface_variant));
            });
        });
}

struct TrackRowOutcome {
    row_clicked: bool,
    enqueue_clicked: bool,
    like_clicked: bool,
}

#[allow(clippy::too_many_arguments)]
fn render_clickable_track_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl std::hash::Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_liked: bool,
) -> TrackRowOutcome {
    let row_w = ui.available_width();
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, 52.0), Sense::click());
    let pointer_in = row_resp.hovered() || ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let bg = if is_active {
        Some(Color32::from_rgba_unmultiplied(
            theme.primary_container.r(),
            theme.primary_container.g(),
            theme.primary_container.b(),
            145,
        ))
    } else if pointer_in {
        Some(theme.surface_container)
    } else {
        None
    };
    if let Some(fill) = bg {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(10), fill);
    }

    let mut enqueue_clicked = false;
    let mut like_clicked = false;
    let mut secondary_interacted = false;
    let inner = row_rect.shrink2(vec2(10.0, 5.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            paint_artwork_thumb(
                ui,
                artwork,
                artwork_url,
                title.chars().next(),
                vec2(40.0, 40.0),
                CornerRadius::same(8),
                theme,
            );

            let right_controls_w = 142.0;
            let text_w = (inner.width() - 40.0 - right_controls_w - 16.0).max(80.0);
            ui.vertical(|ui| {
                ui.set_max_width(text_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .strong()
                            .size(13.5)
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
                        RichText::new(artist)
                            .size(12.0)
                            .color(theme.on_surface_variant),
                    )
                    .truncate()
                    .selectable(false),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let like_out = icons::like_button(
                    ui,
                    id_salt,
                    is_liked,
                    vec2(28.0, 28.0),
                    15.0,
                    theme.surface_container_high,
                    theme,
                );
                if like_out.toggled {
                    like_clicked = true;
                }
                if like_out.toggled
                    || like_out.response.clicked()
                    || like_out.response.is_pointer_button_down_on()
                    || like_out.response.hovered()
                {
                    secondary_interacted = true;
                }

                let plus_resp = icons::icon_only_button(
                    ui,
                    vec2(28.0, 28.0),
                    CornerRadius::same(14),
                    Color32::TRANSPARENT,
                    theme.surface_container_high,
                    Some("Thêm vào hàng đợi"),
                    |p, c, hovered| {
                        let fg = if hovered {
                            theme.primary
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_plus_icon(p, c, 13.0, fg);
                    },
                );
                if plus_resp.clicked() {
                    enqueue_clicked = true;
                }
                if plus_resp.clicked()
                    || plus_resp.is_pointer_button_down_on()
                    || plus_resp.hovered()
                {
                    secondary_interacted = true;
                }

                ui.add(
                    egui::Label::new(
                        RichText::new(format_duration_ms(duration_ms))
                            .monospace()
                            .size(12.0)
                            .color(theme.on_surface_variant),
                    )
                    .selectable(false),
                );
            });
        },
    );

    TrackRowOutcome {
        row_clicked: !secondary_interacted && row_resp.clicked(),
        enqueue_clicked,
        like_clicked,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_track_list_inner(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    tracks: &[Track],
    active_id: Option<u64>,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    scroll_id: &str,
    actions: &mut ViewsActions,
) {
    if tracks.is_empty() {
        empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let list_since = arrive::group(ui, ("track_list", scroll_id));
            for (idx, track) in tracks.iter().enumerate() {
                arrive::item(ui, list_since, idx, 12.0, |ui| {
                    let is_active = active_id == Some(track.id);
                    let is_liked = liked_ids.contains(&track.id);
                    let outcome = render_clickable_track_row(
                        ui,
                        theme,
                        artwork,
                        ("track_list_like", scroll_id, track.id),
                        &track.title,
                        &track.artist,
                        track.duration_ms,
                        track.artwork_url.as_deref(),
                        is_active,
                        is_liked,
                    );
                    if outcome.enqueue_clicked {
                        actions.enqueue = Some(track.clone());
                    }
                    if outcome.like_clicked {
                        actions.toggle_like = Some(track.clone());
                    }
                    if outcome.row_clicked {
                        actions.set_queue_and_play = Some((tracks.to_vec(), idx));
                    }
                });
            }
        });
}
