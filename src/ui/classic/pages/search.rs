use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{ArtistSummary, PlaylistSummary, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText, Sense,
    Stroke, StrokeKind, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::preset::CardPlayStyle;
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT};
use crate::ui::classic::widgets::{
    SmoothShelf, clickable_artist_label, concentric_outer, empty_box, format_compact_count,
    paint_artwork_thumb, paint_artwork_thumb_at, paint_avatar, render_error_banner,
    render_shelf_header, render_skeleton_track_rows, render_skeleton_unified_search,
    render_track_context_menu_button, render_track_rows_slice_draggable, show_vertical_scroll,
};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink};
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{NavDestination, SearchDetailView, SearchState, ViewsActions, format_duration_ms};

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
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();

    if let Some(ref detail) = search_state.detail {
        let (scrolled, scroll_id) = render_search_detail(
            ui,
            theme,
            state,
            detail,
            liked_ids,
            artwork,
            error_msg,
            has_dismissable_error,
            reset_scroll,
            row_drag,
            &mut actions,
        );
        return (actions, scrolled, scroll_id);
    }

    let results = &search_state.results;
    let active_id = state.active_track.as_ref().map(|t| t.id);
    let is_all_empty = results.top_track.is_none()
        && results.tracks.is_empty()
        && results.artists.is_empty()
        && results.playlists.is_empty();

    let salt = NavDestination::Search.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Tìm kiếm")
                            .font(theme.display(24.0))
                            .color(theme.on_surface),
                    );
                    if !(is_searching && is_all_empty) {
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
                                "Phát tất cả",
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
                    render_shelf_header(ui, theme, "Nghệ sĩ", "search_artists_shelf", true);
                    ui.add_space(8.0);
                    render_artists_shelf(
                        ui,
                        theme,
                        &results.artists,
                        artwork,
                        reset_scroll,
                        &mut actions,
                    );
                    ui.add_space(18.0);
                }

                if !results.playlists.is_empty() {
                    render_shelf_header(
                        ui,
                        theme,
                        "Album & Playlist",
                        "search_playlists_shelf",
                        true,
                    );
                    ui.add_space(8.0);
                    render_playlists_shelf(
                        ui,
                        theme,
                        &results.playlists,
                        artwork,
                        reset_scroll,
                        &mut actions,
                    );
                    ui.add_space(18.0);
                }

                if results.tracks.len() > 4 {
                    ui.label(
                        RichText::new("Thêm bài hát")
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
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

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
        RichText::new("Kết quả hàng đầu")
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
            let overlay_t = if is_active { 1.0 } else { h };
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
                    18.0,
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
        RichText::new("Bài hát nổi bật")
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

fn render_artists_shelf(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artists: &[ArtistSummary],
    artwork: &mut ArtworkCache,
    reset_scroll: bool,
    actions: &mut ViewsActions,
) {
    let card_w = 124.0_f32;
    let card_h = 184.0_f32;
    let gap = 12.0_f32;
    SmoothShelf::new("search_artists_shelf", theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .show(ui, |ui| {
        let since = arrive::group(ui, "search_artists_shelf_items");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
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
                            let pointer_in =
                                card_resp.hovered() || ui.rect_contains_pointer(card_rect);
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
                            if h > 0.004 && card_look.hover_bg_alpha > 0.001 {
                                ui.painter().rect_filled(
                                    card_rect,
                                    CornerRadius::same(16),
                                    unorm_ink(theme.is_light, card_look.hover_bg_alpha * h),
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
                                                .font(theme.semibold(13.0))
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
                                            .font(theme.body_font(11.0))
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
    reset_scroll: bool,
    actions: &mut ViewsActions,
) {
    let card_w = 142.0_f32;
    let card_h = 212.0_f32;
    let gap = 12.0_f32;
    SmoothShelf::new("search_playlists_shelf", theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .show(ui, |ui| {
        let since = arrive::group(ui, "search_playlists_shelf_items");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, pl) in playlists.iter().enumerate() {
                let expected = egui::Rect::from_min_size(ui.cursor().min, vec2(card_w, card_h));
                if !ui.is_rect_visible(expected) {
                    ui.allocate_space(vec2(card_w, card_h));
                    continue;
                }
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
                            }
                            let h = anim_bool_timed(
                                ui.ctx(),
                                card_resp.id.with("hov"),
                                pointer_in,
                                theme.scaled_anim_secs(0.15),
                            );
                            let card_look = theme.classic.card_look;
                            let art_corner = CornerRadius::same(theme.classic.cover_radius.min(16));
                            if h > 0.004 && card_look.hover_bg_alpha > 0.001 {
                                ui.painter().rect_filled(
                                    card_rect,
                                    CornerRadius::same(concentric_outer(art_corner.nw, 6.0)),
                                    unorm_ink(theme.is_light, card_look.hover_bg_alpha * h),
                                );
                            }

                            let inner = card_rect.shrink2(vec2(7.0, 6.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::top_down(Align::Min)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    let (art_slot, _) = ui.allocate_exact_size(vec2(128.0, 128.0), Sense::empty());
                                    let scale_grow = (card_look.hover_scale - 1.0).max(0.0) * h;
                                    let art_rect = if scale_grow > 0.0005 {
                                        art_slot.expand(art_slot.width() * scale_grow * 0.5)
                                    } else {
                                        art_slot
                                    };
                                    if card_look.shadow_rest || h > 0.004 {
                                        if let Some([dy, blur, alpha]) = card_look.hover_shadow {
                                            let k = if card_look.shadow_rest { 1.0 } else { h };
                                            ui.painter().add(
                                                egui::epaint::Shadow {
                                                    offset: [0, (dy * k).round() as i8],
                                                    blur: (blur * k).round().min(255.0) as u8,
                                                    spread: 0,
                                                    color: unorm_black(alpha * k),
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
                                        pl.artwork_url.as_deref(),
                                        pl.title.chars().next(),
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
                                    if h > 0.004 {
                                        ui.painter().rect_filled(
                                            art_rect,
                                            art_corner,
                                            unorm_black(card_look.image_dim * h),
                                        );
                                    }
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&pl.title)
                                                .font(theme.semibold(13.0))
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
                                                            .font(theme.ui_font(10.0))
                                                            .color(theme.on_secondary_container),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&pl.creator)
                                                    .font(theme.body_font(11.0))
                                                    .color(theme.card_subtitle_color()),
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
    row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) -> (f32, Id) {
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
                        "Quay lại",
                        13.0,
                        sec_fill,
                        sec_hover,
                        sec_fg,
                        14.0,
                        |p, c, fg| icons::paint_back_arrow_icon(p, c, 14.0, fg),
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
                                        Rect::from_min_size(row_rect.min, vec2(76.0, 76.0));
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
                                    let text_rect = Rect::from_min_max(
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
                                                .font(theme.mono(10.5))
                                                .color(theme.primary),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&playlist.title)
                                                        .font(theme.display(20.0))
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
                                                    .font(theme.body_font(12.5))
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
                                                let (cta_fill, cta_hover, cta_fg) =
                                                    theme.primary_cta();
                                                if icons::pill_icon_button(
                                                    ui,
                                                    theme,
                                                    "Phát tất cả",
                                                    13.0,
                                                    cta_fill,
                                                    cta_hover,
                                                    cta_fg,
                                                    14.0,
                                                    |p, c, fg| {
                                                        icons::paint_play_icon(p, c, 14.0, fg)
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
                    render_track_rows_slice_draggable(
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
                        row_drag,
                        actions,
                    );
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (scroll_out.state.offset.y, scroll_out.id)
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
                    title: "Playlist One".into(),
                    creator: "Artist One".into(),
                    artwork_url: None,
                    permalink_url: "https://soundcloud.com/a/p".into(),
                    track_count: 5,
                    is_album: false,
                }],
            },
            detail: None,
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
}
