use std::collections::{HashMap, HashSet};

use bong::audio::AudioState;
use bong::models::{ArtistSummary, EXPLORE_VIBES, ExploreVibe, PlayHistoryEntry, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke,
    UiBuilder, pos2, vec2,
};

use crate::ui::NavDestination;
use crate::ui::arrive;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb, paint_avatar};
use crate::ui::icons;
use crate::ui::skeleton::{
    render_card_shelf, render_horizontal_shelf, render_shelf_header, render_shelf_steppers,
    render_skeleton_square_card_shelf, render_skeleton_track_grid, render_skeleton_track_rows,
    shelf_is_overflowing,
};
use crate::ui::preset::ChipStyle;
use crate::ui::theme::{BongTheme, bold, display_font_id, medium, semibold};
use crate::ui::track_row::{
    ViewsActions, apply_track_row_outcome, clickable_artist_label, empty_box, format_compact_count,
    render_compact_track_tile, render_error_banner, render_track_rows_slice,
};

pub const SQUARE_CARD_W: f32 = 156.0;
pub const SQUARE_CARD_H: f32 = 216.0;
pub const SQUARE_CARD_ART: f32 = 144.0;
pub const SQUARE_CARD_GAP: f32 = 12.0;

#[derive(Debug, Clone)]
pub struct ArtistPageState {
    pub previous_nav: NavDestination,
    pub artist: ArtistSummary,
    pub tracks: Vec<Track>,
    pub is_loading: bool,
    pub error_msg: Option<String>,
    pub request_gen: u64,
}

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
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Home.scroll_id_salt())
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }

    let scroll_out = scroll.show(ui, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
            RichText::new("Trang chủ")
                .font(bold(24.0))
                .color(theme.on_surface),
        );
        ui.add_space(12.0);

        let mut seen_ids = HashSet::new();
        let deduped_recent: Vec<&PlayHistoryEntry> = history
            .iter()
            .filter(|entry| seen_ids.insert(entry.track_id))
            .take(14)
            .collect();

        // Section 1: Nghe gần đây (whole-card clamped horizontal shelf + < > steppers)
        render_shelf_header(
            ui,
            theme,
            "Nghe gần đây",
            "home_recent_shelf",
            !deduped_recent.is_empty(),
        );
        ui.add_space(8.0);

        if recent_loading && deduped_recent.is_empty() {
            render_skeleton_square_card_shelf(
                ui,
                theme,
                SQUARE_CARD_W,
                SQUARE_CARD_H,
                SQUARE_CARD_ART,
                6,
            );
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
            render_card_shelf(
                ui,
                "home_recent_shelf",
                SQUARE_CARD_W,
                SQUARE_CARD_GAP,
                |ui| {
                    let recent_since = arrive::group(ui, "home_recent_shelf_items");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                        for (idx, entry) in deduped_recent.iter().enumerate() {
                            arrive::item(ui, recent_since, idx, arrive::RISE, |ui| {
                                let (clicked, artist_clicked) = render_square_track_card(
                                    ui,
                                    theme,
                                    artwork,
                                    ("home_recent_card", entry.track_id),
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
                },
            );
        }

        ui.add_space(20.0);

        // Section 2: Gợi ý theo vibe (borderless responsive grid + structured skeleton)
        ui.label(
            RichText::new("Gợi ý theo vibe")
                .font(semibold(18.0))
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
                        arrive::item(ui, recs_since, idx, arrive::RISE, |ui| {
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
                                state.is_playing,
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
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y)
}

/// Returns `(card_fill, title_color, artist_color)` for active playing/hovered square cards
/// with neutral translucent surfaces and >= 7:1 primary text contrast in both Dark & Light modes.
pub fn active_card_colors(theme: &BongTheme) -> (Color32, Color32, Color32) {
    let fill = if theme.is_light {
        Color32::from_black_alpha(15)
    } else {
        Color32::from_white_alpha(20)
    };
    (fill, theme.on_surface, theme.on_surface_variant)
}

/// Reusable square-cover card (`156x216`, `144x144` artwork, generous bottom text padding so
/// artist names never touch or clip the bottom card edge, clickable artist name, and active EQ).
/// Returns `(card_clicked, artist_clicked)`.
#[allow(clippy::too_many_arguments)]
pub fn render_square_track_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl std::hash::Hash,
    title: &str,
    artist: &str,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
) -> (bool, bool) {
    let base_id = ui.make_persistent_id(id_salt);
    let mut card_clicked = false;
    let mut artist_clicked = false;

    ui.allocate_ui_with_layout(
        vec2(SQUARE_CARD_W, SQUARE_CARD_H),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_size(vec2(SQUARE_CARD_W, SQUARE_CARD_H));
            ui.set_max_size(vec2(SQUARE_CARD_W, SQUARE_CARD_H));
            let (card_rect, card_resp) =
                ui.allocate_exact_size(vec2(SQUARE_CARD_W, SQUARE_CARD_H), Sense::click());
            let pointer_in = card_resp.hovered() || ui.rect_contains_pointer(card_rect);
            if pointer_in {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            let (active_fill, active_title_col, _) = active_card_colors(theme);
            let fill = if is_active || pointer_in {
                Some(active_fill)
            } else {
                None
            };
            if let Some(bg) = fill {
                ui.painter()
                    .rect_filled(card_rect, CornerRadius::same(theme.classic.card_radius), bg);
            }
            if is_active {
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(theme.classic.card_radius),
                    Stroke::new(1.0_f32, theme.primary.gamma_multiply(0.55)),
                    egui::StrokeKind::Inside,
                );
            }

            let mut artist_interacted = false;
            let inner = card_rect.shrink2(vec2(6.0, 6.0));
            let art_corner = CornerRadius::same(theme.classic.cover_radius.min(24));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let art_rect = paint_artwork_thumb(
                        ui,
                        artwork,
                        artwork_url,
                        title.chars().next(),
                        vec2(SQUARE_CARD_ART, SQUARE_CARD_ART),
                        art_corner,
                        theme,
                    );

                    if is_active {
                        ui.painter().rect_filled(
                            art_rect,
                            art_corner,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 120),
                        );
                        let eq_rect =
                            egui::Rect::from_center_size(art_rect.center(), vec2(32.0, 28.0));
                        icons::paint_equalizer_bars(ui, base_id.with("eq"), eq_rect, is_playing);
                    } else if pointer_in {
                        ui.painter().rect_filled(
                            art_rect,
                            art_corner,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 92),
                        );
                        // Spicy: bare centered Play glyph, no accent FAB.
                        let bare_play = theme.classic.id == crate::ui::preset::PresetId::Spicy;
                        let fab_center = if bare_play {
                            art_rect.center()
                        } else {
                            pos2(art_rect.right() - 22.0, art_rect.bottom() - 22.0)
                        };
                        if bare_play {
                            icons::paint_play_icon(ui.painter(), fab_center, 26.0, Color32::WHITE);
                        } else {
                            ui.painter().circle_filled(fab_center, 16.0, theme.primary);
                            icons::paint_play_icon(ui.painter(), fab_center, 14.0, theme.on_primary);
                        }
                    }

                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(medium(13.0))
                                .color(if is_active {
                                    active_title_col
                                } else {
                                    theme.on_surface
                                }),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    let artist_resp = clickable_artist_label(ui, theme, artist, 11.5);
                    if artist_resp.clicked() {
                        artist_clicked = true;
                        artist_interacted = true;
                    } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
                        artist_interacted = true;
                    }
                },
            );

            if !artist_interacted && card_resp.clicked() {
                card_clicked = true;
            }
        },
    );

    (card_clicked, artist_clicked)
}

#[allow(clippy::too_many_arguments)]
pub fn render_explore_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    explore_state: &ExploreState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32) {
    let mut actions = ViewsActions::default();
    let selected_vibe = explore_state.selected_vibe();
    let tracks = explore_state.current_tracks();
    let is_loading = explore_state.loading_vibe == Some(selected_vibe.id);
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Explore.scroll_id_salt())
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }

    let scroll_out = scroll.show(ui, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let chips_shelf_id = "explore_vibe_chips_shelf";
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Khám phá")
                    .font(bold(24.0))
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
                    let (fill, fg, stroke) = match theme.classic.chip_style {
                        ChipStyle::Filled => (
                            if selected {
                                theme.primary_container
                            } else {
                                theme.panel_fill(theme.surface_container_high)
                            },
                            if selected {
                                theme.on_primary_container
                            } else {
                                theme.on_surface_variant
                            },
                            Stroke::NONE,
                        ),
                        ChipStyle::Ghost => (
                            if selected {
                                theme.on_surface.gamma_multiply(0.10)
                            } else {
                                Color32::TRANSPARENT
                            },
                            if selected {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            },
                            Stroke::new(
                                1.0_f32,
                                theme
                                    .on_surface
                                    .gamma_multiply(if selected { 0.35 } else { 0.14 }),
                            ),
                        ),
                    };
                    let btn = egui::Button::new(RichText::new(vibe.label).font(medium(13.0)).color(fg))
                        .fill(fill)
                        .stroke(stroke)
                        .min_size(vec2(0.0, theme.classic.chip_height))
                        .corner_radius(CornerRadius::same(theme.classic.chip_radius));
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
        ui.add_space(14.0);

        // Top highlight square-cover card shelf (`ytm-rs` tab hierarchy)
        let highlight_shelf_id = "explore_highlight_cards_shelf";
        render_shelf_header(
            ui,
            theme,
            selected_vibe.label,
            highlight_shelf_id,
            !tracks.is_empty(),
        );
        ui.add_space(8.0);

        if is_loading && tracks.is_empty() {
            render_skeleton_square_card_shelf(
                ui,
                theme,
                SQUARE_CARD_W,
                SQUARE_CARD_H,
                SQUARE_CARD_ART,
                6,
            );
            ui.add_space(18.0);
            render_skeleton_track_rows(ui, theme, 6);
        } else if tracks.is_empty() {
            empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
        } else {
            let highlights = &tracks[..tracks.len().min(10)];
            render_card_shelf(
                ui,
                highlight_shelf_id,
                SQUARE_CARD_W,
                SQUARE_CARD_GAP,
                |ui| {
                    let shelf_since = arrive::group(ui, ("explore_highlights", selected_vibe.id));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                        for (idx, track) in highlights.iter().enumerate() {
                            arrive::item(ui, shelf_since, idx, arrive::RISE, |ui| {
                                let (clicked, artist_clicked) = render_square_track_card(
                                    ui,
                                    theme,
                                    artwork,
                                    ("explore_hl_card", selected_vibe.id, track.id),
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
                                    actions.set_queue_and_play = Some((tracks.to_vec(), idx));
                                }
                            });
                        }
                    });
                },
            );

            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Danh sách bài hát")
                        .font(display_font_id(18.0))
                        .color(theme.on_surface),
                );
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
            });
            ui.add_space(6.0);

            let group_key = format!("bong_explore_{}", selected_vibe.id);
            render_track_rows_slice(
                ui,
                theme,
                tracks,
                tracks,
                0,
                active_id,
                state.is_playing,
                liked_ids,
                artwork,
                &group_key,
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

/// Dedicated Artist Page (`NavDestination::Artist`) opened when clicking any clickable artist name.
#[allow(clippy::too_many_arguments)]
pub fn render_artist_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    artist_page: &ArtistPageState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Artist.scroll_id_salt())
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
        let hdr_since = arrive::group(ui, ("artist_page_hdr", artist.id));
        arrive::item(ui, hdr_since, 0, arrive::RISE, |ui| {
            Frame::new()
                .fill(theme.panel_fill(theme.surface_container))
                .corner_radius(CornerRadius::same(18))
                .stroke(Stroke::NONE)
                .inner_margin(Margin::same(22))
                .show(ui, |ui| {
                    let row_w = ui.available_width().max(200.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 96.0), Sense::empty());
                    let has_play_all = !artist_page.tracks.is_empty();
                    let right_reserve = if has_play_all { 132.0 } else { 0.0 };

                    let avatar_slot = egui::Rect::from_min_size(row_rect.min, vec2(96.0, 96.0));
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(avatar_slot)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            paint_avatar(
                                ui,
                                artwork,
                                artist.avatar_url.as_deref(),
                                96.0,
                                theme,
                            );
                        },
                    );

                    let text_left = (row_rect.left() + 96.0 + 16.0).min(row_rect.right());
                    let text_right = (row_rect.right() - right_reserve).max(text_left + 80.0);
                    let stack_h = 66.0_f32;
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
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(
                                RichText::new("NGHỆ SĨ")
                                    .monospace()
                                    .size(10.5)
                                    .color(theme.primary),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&artist.username)
                                        .font(display_font_id(22.0))
                                        .color(theme.on_surface),
                                )
                                .truncate(),
                            );
                            let meta = if artist.followers_count > 0 || artist.track_count > 0 {
                                format!(
                                    "{} người theo dõi • {} bài hát",
                                    format_compact_count(artist.followers_count),
                                    artist.track_count.max(artist_page.tracks.len() as u64)
                                )
                            } else if artist_page.is_loading {
                                "Đang tải thông tin nghệ sĩ...".to_string()
                            } else {
                                format!("{} bài hát", artist_page.tracks.len())
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(meta)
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
                                    |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                                )
                                .clicked()
                                {
                                    actions.set_queue_and_play =
                                        Some((artist_page.tracks.clone(), 0));
                                }
                            },
                        );
                    }
                });
        });

        ui.add_space(16.0);
        ui.label(
            RichText::new("Bài hát")
                .font(display_font_id(18.0))
                .color(theme.on_surface),
        );
        ui.add_space(6.0);

        if artist_page.is_loading && artist_page.tracks.is_empty() {
            render_skeleton_track_rows(ui, theme, 8);
        } else if artist_page.tracks.is_empty() {
            empty_box(ui, theme, "Không tìm thấy bài hát công khai của nghệ sĩ này.");
        } else {
            let group_key = format!("artist_page_{}", artist.id);
            render_track_rows_slice(
                ui,
                theme,
                &artist_page.tracks,
                &artist_page.tracks,
                0,
                active_id,
                state.is_playing,
                liked_ids,
                artwork,
                &group_key,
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
                    true,
                    &mut artwork,
                );
                let _ = render_explore_view(
                    ui,
                    &theme,
                    &state,
                    &explore,
                    &liked,
                    false,
                    &mut artwork,
                );
                let artist_page = ArtistPageState {
                    previous_nav: NavDestination::Home,
                    artist: ArtistSummary {
                        id: 42,
                        username: "DJ Test".into(),
                        avatar_url: None,
                        permalink_url: "https://soundcloud.com/djtest".into(),
                        followers_count: 1500,
                        track_count: 3,
                    },
                    tracks: recs.clone(),
                    is_loading: false,
                    error_msg: None,
                    request_gen: 1,
                };
                let _ = render_artist_view(
                    ui,
                    &theme,
                    &state,
                    &artist_page,
                    &liked,
                    false,
                    &mut artwork,
                );
            });
        });
        assert!(!out.shapes.is_empty());

        // Verify Artist Page header card stays compact (~140px) inside an 800px-tall viewport.
        let artist_page = ArtistPageState {
            previous_nav: NavDestination::Home,
            artist: ArtistSummary {
                id: 77,
                username: "Compact Artist".into(),
                avatar_url: None,
                permalink_url: "https://soundcloud.com/compact".into(),
                followers_count: 4200,
                track_count: 3,
            },
            tracks: recs,
            is_loading: false,
            error_msg: None,
            request_gen: 2,
        };
        let artist_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_artist_view(
                            ui,
                            &theme,
                            &state,
                            &artist_page,
                            &liked,
                            false,
                            &mut artwork,
                        );
                    });
            },
        );
        let hdr_rect = artist_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(18) && r.rect.width() > 600.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("artist header rounded card must render");
        assert!(
            (136.0..=148.0).contains(&hdr_rect.height()),
            "artist header card must stay compact (136..=148px), got {}",
            hdr_rect.height()
        );
    }

    #[test]
    fn active_playing_card_maintains_at_least_7_to_1_title_contrast_in_dark_and_light() {
        use crate::ui::preset::{AppearanceConfig, PresetId, ThemeMode};
        let srgb_lum = |c: u8| {
            let v = f32::from(c) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let rel_lum = |col: Color32| {
            0.2126 * srgb_lum(col.r()) + 0.7152 * srgb_lum(col.g()) + 0.0722 * srgb_lum(col.b())
        };
        let blend_over = |fg: Color32, bg: Color32| {
            let a = f32::from(fg.a()) / 255.0;
            let inv = 1.0 - a;
            Color32::from_rgb(
                (f32::from(fg.r()) * a + f32::from(bg.r()) * inv).round() as u8,
                (f32::from(fg.g()) * a + f32::from(bg.g()) * inv).round() as u8,
                (f32::from(fg.b()) * a + f32::from(bg.b()) * inv).round() as u8,
            )
        };
        let contrast = |fg: Color32, bg: Color32| {
            let l1 = rel_lum(fg);
            let l2 = rel_lum(bg);
            (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
        };

        for preset_id in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let cfg = AppearanceConfig {
                    preset: preset_id,
                    theme_mode: mode,
                    ..Default::default()
                };
                let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
                let (card_fill, title_col, artist_col) = active_card_colors(&theme);
                let effective_bg = blend_over(card_fill, theme.surface);
                let title_c = contrast(title_col, effective_bg);
                let artist_c = contrast(artist_col, effective_bg);
                assert!(
                    title_c >= 7.0,
                    "{preset_id:?} {mode:?}: active card title contrast {title_c:.2} < 7.0"
                );
                assert!(
                    artist_c >= 4.5,
                    "{preset_id:?} {mode:?}: active card artist contrast {artist_c:.2} < 4.5"
                );
            }
        }
    }
}
