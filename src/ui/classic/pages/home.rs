use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::PlayHistoryEntry;
#[cfg(test)]
use bong::models::Track;
use egui::{Align, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Stroke, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::pages::render_playlist_card;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    HOME_GRID_COL_GAP, SHELF_HEADING_GAP, SQUARE_CARD_ART, SQUARE_CARD_GAP, TRACK_ROW_GAP,
    SmoothShelf, apply_track_row_outcome, empty_box, render_compact_track_tile,
    render_shelf_header, render_shelf_steppers, render_skeleton_square_card_shelf,
    render_skeleton_track_grid, render_square_track_card_ex, shelf_is_overflowing,
    show_vertical_scroll, square_card_size,
};
use crate::ui::color::unorm_ink;
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{HomeFeedState, NavDestination, ViewsActions};

#[cfg(test)]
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
) -> (ViewsActions, f32, Id) {
    let feed = HomeFeedState {
        quick_picks: home_recommendations.to_vec(),
        is_loading: home_recs_loading,
        ..Default::default()
    };
    render_home_view_with_drag(
        ui,
        theme,
        state,
        liked_ids,
        history,
        recent_loading,
        &feed,
        reset_scroll,
        artwork,
        None,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    recent_loading: bool,
    home_feed: &HomeFeedState,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Home.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(6.0);

                let mut seen_ids = HashSet::new();
                let deduped_recent: Vec<&PlayHistoryEntry> = history
                    .iter()
                    .filter(|entry| seen_ids.insert(entry.track_id))
                    .take(14)
                    .collect();

                // Section 1: Nghe gần đây + Làm mới
                ui.horizontal(|ui| {
                    ui.label(theme.heading_rich_text("Nghe gần đây"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (sec_fill, sec_hover, sec_fg) = theme.secondary_button();
                        let refresh_label = if home_feed.is_loading {
                            "Đang tải..."
                        } else {
                            "Làm mới"
                        };
                        if icons::pill_icon_button(
                            ui,
                            theme,
                            refresh_label,
                            12.0,
                            sec_fill,
                            sec_hover,
                            sec_fg,
                            13.0,
                            |p, c, fg| icons::paint_reload_icon(p, c, 13.0, fg),
                        )
                        .clicked()
                            && !home_feed.is_loading
                        {
                            actions.refresh_home_feed = true;
                        }
                        if !deduped_recent.is_empty()
                            && shelf_is_overflowing(ui.ctx(), "home_recent_shelf")
                        {
                            ui.add_space(6.0);
                            render_shelf_steppers(ui, theme, "home_recent_shelf");
                        }
                    });
                });
                ui.add_space(8.0);

                let card_sz = square_card_size(ui.ctx(), theme);
                if recent_loading && deduped_recent.is_empty() {
                    render_skeleton_square_card_shelf(
                        ui,
                        theme,
                        card_sz.x,
                        card_sz.y,
                        SQUARE_CARD_ART,
                        6,
                    );
                } else if deduped_recent.is_empty() {
                    let card_r = CornerRadius::same(theme.classic.card_radius.max(12));
                    Frame::new()
                        .fill(unorm_ink(theme.is_light, 0.05))
                        .corner_radius(card_r)
                        .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("Chưa có lịch sử nghe gần đây.")
                                        .font(theme.body_font(13.5))
                                        .color(theme.on_surface_variant),
                                );
                                ui.add_space(10.0);
                                if icons::pill_icon_button(
                                    ui,
                                    theme,
                                    "Khám phá tìm kiếm",
                                    13.0,
                                    theme.primary,
                                    theme.primary.linear_multiply(1.08),
                                    theme.on_primary,
                                    14.0,
                                    |p, c, fg| icons::paint_play_icon(p, c, 14.0, fg),
                                )
                                .clicked()
                                {
                                    actions.go_search = true;
                                }
                            });
                        });
                } else {
                    let recent_list_id = Id::new("bong_home_recent_drag");
                    SmoothShelf::new("home_recent_shelf", theme)
                        .card_stride(card_sz.x + SQUARE_CARD_GAP)
                        .reset(reset_scroll)
                        .drag_scroll(!queue_drawer_open)
                        .show(ui, |ui| {
                            let recent_since = arrive::group(ui, "home_recent_shelf_items");
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                for (idx, entry) in deduped_recent.iter().enumerate() {
                                    let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                                    if !ui.is_rect_visible(card_rect) {
                                        ui.allocate_space(card_sz);
                                        continue;
                                    }
                                    arrive::item(ui, recent_since, idx, arrive::RISE, |ui| {
                                        let prev_op = ui.opacity();
                                        if queue_drawer_open {
                                            if let Some(drag) = row_drag.as_deref_mut() {
                                                let entry_track = (*entry).to_track();
                                                row_drag::grip_rect(
                                                    ui,
                                                    drag,
                                                    recent_list_id,
                                                    idx,
                                                    &entry_track,
                                                    card_rect,
                                                );
                                            }
                                        }
                                        let card_out = render_square_track_card_ex(
                                            ui,
                                            theme,
                                            artwork,
                                            ("home_recent_card", entry.track_id),
                                            &entry.title,
                                            &entry.artist,
                                            entry.artwork_url.as_deref(),
                                            active_id == Some(entry.track_id),
                                            state.is_playing,
                                            true,
                                        );
                                        ui.set_opacity(prev_op);
                                        if card_out.play_next_clicked {
                                            actions.play_next = Some((*entry).to_track());
                                        }
                                        if card_out.enqueue_clicked {
                                            actions.enqueue = Some((*entry).to_track());
                                        }
                                        if card_out.copy_url_clicked {
                                            actions.copy_url = Some(entry.permalink_url.clone());
                                        }
                                        if card_out.artist_clicked {
                                            actions.open_artist_by_name = Some((
                                                entry.artist.clone(),
                                                entry.permalink_url.clone(),
                                            ));
                                        } else if card_out.clicked {
                                            actions.play_history_entry = Some((*entry).clone());
                                        }
                                    });
                                }
                            });
                        });
                    if let Some(drag) = row_drag.as_deref_mut() {
                        row_drag::carry(ui, drag, recent_list_id, theme, artwork);
                    }
                }

                ui.add_space(SHELF_HEADING_GAP);

                // Section 2: Gợi ý nhanh (Quick Picks)
                let quick_picks = &home_feed.quick_picks;
                ui.horizontal(|ui| {
                    ui.label(theme.heading_rich_text("Gợi ý nhanh"));
                    if !quick_picks.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                            if icons::pill_icon_button(
                                ui,
                                theme,
                                "Phát tất cả",
                                12.5,
                                cta_fill,
                                cta_hover,
                                cta_fg,
                                12.0,
                                |p, c, fg| icons::paint_play_icon(p, c, 12.0, fg),
                            )
                            .clicked()
                            {
                                actions.set_queue_and_play = Some((quick_picks.clone(), 0));
                            }
                        });
                    }
                });
                ui.add_space(8.0);

                if home_feed.is_loading && quick_picks.is_empty() {
                    render_skeleton_track_grid(ui, theme, 3);
                } else if quick_picks.is_empty() {
                    empty_box(
                        ui,
                        theme,
                        "Nghe một bài hát hoặc vào Khám phá để nhận gợi ý.",
                    );
                } else {
                    let avail_w = ui.available_width();
                    let gap = HOME_GRID_COL_GAP;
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
                    let recs_list_id = Id::new("bong_home_vibe_recs_drag");

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                        let row_h = theme.classic.row_look.height;
                        for (row_idx, row) in quick_picks.chunks(cols).enumerate() {
                            let row_rect = Rect::from_min_size(ui.cursor().min, vec2(avail_w, row_h));
                            if !ui.is_rect_visible(row_rect) {
                                ui.allocate_space(vec2(avail_w, row_h));
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for (col_idx, track) in row.iter().enumerate() {
                                    let idx = row_idx * cols + col_idx;
                                    arrive::item(ui, recs_since, idx, arrive::RISE, |ui| {
                                        let prev_op = ui.opacity();
                                        if let Some(drag) = row_drag.as_deref_mut() {
                                            let tile_rect = Rect::from_min_size(
                                                ui.cursor().min,
                                                vec2(tile_w, row_h),
                                            );
                                            row_drag::grip_rect(
                                                ui,
                                                drag,
                                                recs_list_id,
                                                idx,
                                                track,
                                                tile_rect,
                                            );
                                        }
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
                                        ui.set_opacity(prev_op);
                                        apply_track_row_outcome(
                                            outcome,
                                            track,
                                            quick_picks,
                                            idx,
                                            &mut actions,
                                        );
                                    });
                                }
                            });
                        }
                    });
                    if let Some(drag) = row_drag.as_deref_mut() {
                        row_drag::carry(ui, drag, recs_list_id, theme, artwork);
                    }
                }

                // Section 3: Tuyển chọn & Mix (Mixed Selections / Featured Playlists)
                let mut seen_pl_ids = HashSet::new();
                let mut featured_playlists = Vec::new();
                for sel in &home_feed.mixed_selections {
                    for pl in &sel.playlists {
                        if seen_pl_ids.insert(pl.id) {
                            featured_playlists.push(pl);
                        }
                    }
                }
                if home_feed.is_loading && featured_playlists.is_empty() {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(ui, theme, "Tuyển chọn & Mix", "home_mixed_shelf", false);
                    ui.add_space(8.0);
                    render_skeleton_square_card_shelf(
                        ui,
                        theme,
                        card_sz.x,
                        card_sz.y,
                        SQUARE_CARD_ART,
                        6,
                    );
                } else if !featured_playlists.is_empty() {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(ui, theme, "Tuyển chọn & Mix", "home_mixed_shelf", true);
                    ui.add_space(8.0);
                    SmoothShelf::new("home_mixed_shelf", theme)
                        .card_stride(142.0 + 12.0)
                        .reset(reset_scroll)
                        .show(ui, |ui| {
                            let mix_since = arrive::group(ui, "home_mixed_shelf_items");
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                for (idx, pl) in featured_playlists.iter().enumerate() {
                                    arrive::item(ui, mix_since, idx, arrive::RISE, |ui| {
                                        if render_playlist_card(
                                            ui,
                                            theme,
                                            artwork,
                                            ("home_mixed_pl", pl.id),
                                            pl,
                                        ) {
                                            actions.open_playlist_detail = Some((*pl).clone());
                                        }
                                    });
                                }
                            });
                        });
                }

                // Section 4: Từ nghệ sĩ bạn hay nghe (More from Artists You Listen To)
                let artist_picks = &home_feed.artist_picks;
                if home_feed.is_loading && artist_picks.is_empty() {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(
                        ui,
                        theme,
                        "Từ nghệ sĩ bạn hay nghe",
                        "home_artist_picks_shelf",
                        false,
                    );
                    ui.add_space(8.0);
                    render_skeleton_square_card_shelf(
                        ui,
                        theme,
                        card_sz.x,
                        card_sz.y,
                        SQUARE_CARD_ART,
                        6,
                    );
                } else if !artist_picks.is_empty() {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(
                        ui,
                        theme,
                        "Từ nghệ sĩ bạn hay nghe",
                        "home_artist_picks_shelf",
                        true,
                    );
                    if !home_feed.artist_pick_names.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(home_feed.artist_pick_names.join(" • "))
                                    .font(theme.body_font(12.5))
                                    .color(theme.on_surface_variant),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    }
                    ui.add_space(8.0);
                    let artist_list_id = Id::new("bong_home_artist_picks_drag");
                    SmoothShelf::new("home_artist_picks_shelf", theme)
                        .card_stride(card_sz.x + SQUARE_CARD_GAP)
                        .reset(reset_scroll)
                        .drag_scroll(!queue_drawer_open)
                        .show(ui, |ui| {
                            let ap_since = arrive::group(ui, "home_artist_picks_items");
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                                for (idx, track) in artist_picks.iter().enumerate() {
                                    let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                                    if !ui.is_rect_visible(card_rect) {
                                        ui.allocate_space(card_sz);
                                        continue;
                                    }
                                    arrive::item(ui, ap_since, idx, arrive::RISE, |ui| {
                                        let prev_op = ui.opacity();
                                        if queue_drawer_open {
                                            if let Some(drag) = row_drag.as_deref_mut() {
                                                row_drag::grip_rect(
                                                    ui,
                                                    drag,
                                                    artist_list_id,
                                                    idx,
                                                    track,
                                                    card_rect,
                                                );
                                            }
                                        }
                                        let card_out = render_square_track_card_ex(
                                            ui,
                                            theme,
                                            artwork,
                                            ("home_artist_pick_card", track.id),
                                            &track.title,
                                            &track.artist,
                                            track.artwork_url.as_deref(),
                                            active_id == Some(track.id),
                                            state.is_playing,
                                            true,
                                        );
                                        ui.set_opacity(prev_op);
                                        if card_out.play_next_clicked {
                                            actions.play_next = Some(track.clone());
                                        }
                                        if card_out.enqueue_clicked {
                                            actions.enqueue = Some(track.clone());
                                        }
                                        if card_out.copy_url_clicked {
                                            actions.copy_url = Some(track.permalink_url.clone());
                                        }
                                        if card_out.artist_clicked {
                                            actions.open_artist_by_name = Some((
                                                track.artist.clone(),
                                                track.permalink_url.clone(),
                                            ));
                                        } else if card_out.clicked {
                                            actions.set_queue_and_play =
                                                Some((artist_picks.clone(), idx));
                                        }
                                    });
                                }
                            });
                        });
                    if let Some(drag) = row_drag {
                        row_drag::carry(ui, drag, artist_list_id, theme, artwork);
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
    use bong::models::{CrossfadeStyle, RepeatMode};
    use egui::{Color32, Pos2, Rect, vec2};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId};
    use crate::ui::color::unorm_white;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn home_vibe_grid_has_20px_col_gap_6px_row_gap_and_borderless_hover() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let recs: Vec<Track> = (0..6_u64)
            .map(|i| Track {
                id: 200 + i,
                title: format!("Rec {i}"),
                artist: format!("Artist {i}"),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/rec-{i}"),
                transcodings: Vec::new(),
            })
            .collect();
        let state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(recs[0].clone()),
            loading_track: None,
            queue: recs.clone().into(),
            queue_index: Some(0),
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
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let liked = HashSet::new();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0));

        let mut settle_out = egui::FullOutput::default();
        for t in [0.0_f64, 1.5] {
            settle_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = render_home_view(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &[],
                                false,
                                &recs,
                                false,
                                false,
                                &mut artwork,
                            );
                        });
                },
            );
        }

        let text_pos = |out: &egui::FullOutput, label: &str| -> Pos2 {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos),
                    _ => None,
                })
                .expect(label)
        };
        let p0 = text_pos(&settle_out, "Rec 0");
        let p1 = text_pos(&settle_out, "Rec 1");
        let p3 = text_pos(&settle_out, "Rec 3");

        let margin_h = f32::from(theme.content_margin().left + theme.content_margin().right);
        let avail_w = 1100.0 - margin_h;
        let expected_tile_w = ((avail_w - 20.0 * 2.0) / 3.0).floor();
        assert!(
            ((p1.x - p0.x) - (expected_tile_w + 20.0)).abs() < 2.0,
            "expected 20px col gap (dx={}), got {}",
            expected_tile_w + 20.0,
            p1.x - p0.x
        );
        assert!(
            ((p3.y - p0.y) - (64.0 + 6.0)).abs() < 0.5,
            "expected 6px vertical row gap (stride 70), got {}",
            p3.y - p0.y
        );

        let mut hov_out = egui::FullOutput::default();
        for t in [1.75_f64, 2.0] {
            hov_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![egui::Event::PointerMoved(p1)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = render_home_view(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &[],
                                false,
                                &recs,
                                false,
                                false,
                                &mut artwork,
                            );
                        });
                },
            );
        }
        assert!(
            !hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    r.stroke != Stroke::NONE && r.rect.height() >= 50.0 && r.rect.height() <= 72.0
                }
                _ => false,
            }),
            "hovered Home grid row must have zero border stroke"
        );
        assert!(
            hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    r.stroke == Stroke::NONE
                        && (r.rect.height() - 66.0).abs() < 1.0
                        && r.fill == unorm_white(theme.classic.row_look.hover_alpha)
                }
                _ => false,
            }),
            "hovered Home grid row must render borderless translucent rect_filled"
        );
        assert!(
            hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    (r.rect.width() - 4.0).abs() < 0.1
                        && (r.rect.height() - 64.0).abs() < 0.5
                        && r.fill == Color32::WHITE
                }
                _ => false,
            }),
            "active Home grid row must keep 4px white left bar"
        );
    }

    #[test]
    fn home_renders_all_sections_across_all_5_presets_dark_and_light_at_1280_and_640() {
        use bong::models::{MixedSelection, PlaylistSummary};
        use crate::ui::classic::pages::test_support::{
            run_all_presets_modes_widths, sample_audio_state, sample_track,
        };

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<Track> = (1..=6_u64)
            .map(|i| sample_track(i, &format!("Bài hát {i}"), &format!("Nghệ sĩ {i}")))
            .collect();
        let history = vec![PlayHistoryEntry {
            id: 1,
            track_id: 1,
            title: "Gần đây 1".into(),
            artist: "Nghệ sĩ 1".into(),
            duration_ms: 180_000,
            permalink_url: "https://soundcloud.com/a/1".into(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 1_700_000_000,
        }];
        let feed = HomeFeedState {
            quick_picks: tracks.clone(),
            mixed_selections: vec![MixedSelection {
                id: "mix1".into(),
                title: "Tuyển chọn".into(),
                description: None,
                playlists: vec![PlaylistSummary {
                    id: 90,
                    title: "Lofi Đêm Khuya".into(),
                    creator: "Bông".into(),
                    artwork_url: None,
                    permalink_url: "https://soundcloud.com/bong/sets/lofi".into(),
                    track_count: 15,
                    is_album: false,
                }],
            }],
            artist_picks: tracks.clone(),
            artist_pick_names: vec!["Nghệ sĩ 1".into()],
            ..Default::default()
        };
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();

        run_all_presets_modes_widths(|ctx, theme| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_home_view_with_drag(
                    ui,
                    theme,
                    &state,
                    &liked,
                    &history,
                    false,
                    &feed,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });
    }
}
